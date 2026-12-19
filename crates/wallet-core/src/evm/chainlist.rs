use std::collections::HashMap;
use std::time::{Duration, Instant};

use futures::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};

use crate::error::{Result, WalletError};
use crate::i18n::tf;

pub const CHAINLIST_URL: &str = "https://chainlist.org/rpcs.json";
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const PROBE_CONCURRENCY: usize = 8;
/// Upper bound of candidates kept per chain from chainlist (avoids huge cached lists).
const MAX_CANDIDATES_PER_CHAIN: usize = 30;

#[derive(Deserialize)]
struct RawChain {
    #[serde(rename = "chainId")]
    chain_id: u64,
    name: String,
    #[serde(default)]
    rpc: Vec<RawRpc>,
    #[serde(default)]
    faucets: Vec<String>,
}

#[derive(Deserialize)]
struct RawRpc {
    url: String,
    #[serde(default)]
    #[allow(dead_code)]
    tracking: Option<String>,
}

/// Chainlist data filtered to the chains we care about.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChainlistData {
    /// chainId -> candidate RPC URLs (HTTPS, no API-key placeholders, deduplicated).
    pub rpcs: HashMap<u64, Vec<String>>,
    /// chainId -> faucet URLs.
    pub faucets: HashMap<u64, Vec<String>>,
    /// chainId -> chain name from chainlist.
    pub names: HashMap<u64, String>,
}

/// Returns true for HTTPS URLs that are usable without a user-supplied API key.
/// Parses the URL so userinfo (`user:pass@host`), missing hosts and other
/// non-HTTP schemes are rejected rather than matched by string prefix.
pub fn is_usable_rpc_url(url: &str) -> bool {
    let u = url.trim();
    if u.is_empty() || u.len() > 300 || u.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let lower = u.to_ascii_lowercase();
    if lower.contains("${")
        || lower.contains("{api")
        || lower.contains("your-api-key")
        || lower.contains("apikey=")
    {
        return false;
    }
    let Ok(parsed) = reqwest::Url::parse(u) else {
        return false;
    };
    parsed.scheme() == "https"
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed
            .host_str()
            .map(|host| !host.is_empty())
            .unwrap_or(false)
}

/// Parse a raw chainlist `rpcs.json` payload, keeping only the requested chains.
pub fn parse_chainlist(json: &str, wanted_chain_ids: &[u64]) -> Result<ChainlistData> {
    let raw: Vec<RawChain> = serde_json::from_str(json).map_err(|e| {
        WalletError::InvalidData(tf("chainlist 数据解析失败：{}", &[&e.to_string()]))
    })?;
    let mut out = ChainlistData::default();
    for chain in raw {
        if !wanted_chain_ids.contains(&chain.chain_id) {
            continue;
        }
        let mut urls: Vec<String> = Vec::new();
        for rpc in chain.rpc {
            let url = rpc.url.trim().trim_end_matches('/').to_string();
            if is_usable_rpc_url(&url) && !urls.contains(&url) {
                urls.push(url);
            }
            if urls.len() >= MAX_CANDIDATES_PER_CHAIN {
                break;
            }
        }
        let faucets: Vec<String> = chain
            .faucets
            .into_iter()
            .map(|f| f.trim().to_string())
            .filter(|f| f.starts_with("https://"))
            .collect();
        out.rpcs.insert(chain.chain_id, urls);
        out.faucets.insert(chain.chain_id, faucets);
        out.names.insert(chain.chain_id, chain.name);
    }
    Ok(out)
}

/// Download and parse chainlist rpcs.json.
pub async fn fetch_chainlist(
    http: &reqwest::Client,
    wanted_chain_ids: &[u64],
) -> Result<ChainlistData> {
    let resp = http
        .get(CHAINLIST_URL)
        .timeout(Duration::from_secs(30))
        .send()
        .await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(WalletError::Network(tf(
            "chainlist.org 返回 HTTP {}",
            &[&status.as_u16().to_string()],
        )));
    }
    let text = resp.text().await?;
    parse_chainlist(&text, wanted_chain_ids)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProbedRpc {
    pub url: String,
    pub latency_ms: u64,
}

/// Whether an RPC URL may be probed: HTTPS, or plain HTTP only on the exact
/// loopback hosts `localhost` / `127.0.0.1` (parsed, never prefix-matched).
fn probe_url_allowed(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    match parsed.scheme() {
        "https" => is_usable_rpc_url(url),
        "http" => matches!(host, "localhost" | "127.0.0.1"),
        _ => false,
    }
}

/// Send `eth_chainId` to a single RPC. Returns latency in ms when the chainId matches.
pub async fn probe_rpc(http: &reqwest::Client, url: &str, expected_chain_id: u64) -> Option<u64> {
    if !probe_url_allowed(url) {
        return None;
    }
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "eth_chainId",
        "params": []
    });
    let started = Instant::now();
    let resp = http
        .post(url)
        .timeout(PROBE_TIMEOUT)
        .json(&body)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let value: serde_json::Value = resp.json().await.ok()?;
    let hex = value.get("result")?.as_str()?;
    let id = u64::from_str_radix(hex.strip_prefix("0x").unwrap_or(hex), 16).ok()?;
    if id != expected_chain_id {
        return None;
    }
    Some(started.elapsed().as_millis() as u64)
}

/// Probe candidates concurrently (bounded), returning reachable ones sorted by latency.
pub async fn rank_rpcs(
    http: &reqwest::Client,
    candidates: &[String],
    expected_chain_id: u64,
) -> Vec<ProbedRpc> {
    let results: Vec<ProbedRpc> = stream::iter(candidates.iter().cloned())
        .map(|url| async move {
            let latency = probe_rpc(http, &url, expected_chain_id).await;
            latency.map(|latency_ms| ProbedRpc { url, latency_ms })
        })
        .buffer_unordered(PROBE_CONCURRENCY)
        .filter_map(|r| async move { r })
        .collect()
        .await;
    let mut results = results;
    results.sort_by(|a, b| {
        a.latency_ms
            .cmp(&b.latency_ms)
            .then_with(|| a.url.cmp(&b.url))
    });
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const FIXTURE: &str = r#"[
      {"name":"Ethereum Mainnet","chainId":1,"rpc":[
        {"url":"https://eth.example.com","tracking":"none"},
        {"url":"https://eth.example.com/","tracking":"none"},
        {"url":"https://mainnet.infura.io/v3/${INFURA_API_KEY}","tracking":"none"},
        {"url":"http://insecure.example.com","tracking":"none"},
        {"url":"https://eth2.example.com","tracking":"limited"}
      ],"faucets":[]},
      {"name":"Sepolia","chainId":11155111,"rpc":[{"url":"https://sepolia.example.com"}],"faucets":["https://faucet.example.com"]},
      {"name":"Unrelated","chainId":999,"rpc":[{"url":"https://other.example.com"}]}
    ]"#;

    #[test]
    fn parser_filters_chain_ids_placeholders_and_duplicates() {
        let data = parse_chainlist(FIXTURE, &[1, 11155111]).unwrap();
        assert_eq!(
            data.rpcs[&1],
            vec!["https://eth.example.com", "https://eth2.example.com"]
        );
        assert_eq!(data.rpcs[&11155111], vec!["https://sepolia.example.com"]);
        assert!(!data.rpcs.contains_key(&999));
        assert_eq!(data.faucets[&11155111], vec!["https://faucet.example.com"]);
        assert_eq!(data.names[&1], "Ethereum Mainnet");
    }

    #[test]
    fn usable_url_rules() {
        assert!(is_usable_rpc_url("https://a.example.com"));
        assert!(!is_usable_rpc_url("http://a.example.com"));
        assert!(!is_usable_rpc_url("https://a.example.com/${KEY}"));
        assert!(!is_usable_rpc_url("https://a.example.com/ apikey=x"));
        assert!(!is_usable_rpc_url("https://"));
        assert!(!is_usable_rpc_url("https://user:pass@a.example.com"));
        assert!(!is_usable_rpc_url("https://user@a.example.com"));
        assert!(!is_usable_rpc_url("ftp://a.example.com"));
        assert!(!is_usable_rpc_url(""));
    }

    #[tokio::test]
    async fn probe_checks_chain_id_and_ranks_by_latency() {
        let ok = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"jsonrpc":"2.0","id":1,"result":"0x1"})),
            )
            .mount(&ok)
            .await;
        let wrong = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"jsonrpc":"2.0","id":1,"result":"0x38"})),
            )
            .mount(&wrong)
            .await;

        let http = reqwest::Client::new();
        assert!(probe_rpc(&http, &ok.uri(), 1).await.is_some());
        assert!(probe_rpc(&http, &wrong.uri(), 1).await.is_none());

        // Prefix / userinfo tricks around localhost must be rejected before any request.
        assert!(probe_rpc(&http, "http://localhost.invalid", 1)
            .await
            .is_none());
        assert!(probe_rpc(&http, "http://127.0.0.1.invalid", 1)
            .await
            .is_none());
        assert!(probe_rpc(&http, "http://localhost:80@127.0.0.1.invalid", 1)
            .await
            .is_none());

        // Local mock servers use http://127.0.0.1, which probe_rpc allows explicitly.
        let candidates = vec![ok.uri(), wrong.uri(), "https://127.0.0.1:1".to_string()];
        let ranked = rank_rpcs(&http, &candidates, 1).await;
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].url, ok.uri());
    }

    #[tokio::test]
    async fn fetch_chainlist_parses_response() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string(FIXTURE))
            .mount(&server)
            .await;
        let url = format!("{}/rpcs.json", server.uri());
        let http = reqwest::Client::new();
        let resp = http.get(url).send().await.unwrap();
        let data = parse_chainlist(&resp.text().await.unwrap(), &[1]).unwrap();
        assert_eq!(data.rpcs[&1].len(), 2);
    }
}
