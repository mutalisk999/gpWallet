use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::Deserialize;

use crate::btc::address::BtcNetwork;
use crate::error::{Result, WalletError};
use crate::i18n::{t, tf};

#[derive(Clone, Debug, Default, Deserialize)]
pub struct UtxoStatus {
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    pub block_height: Option<u32>,
    #[serde(default)]
    pub block_time: Option<u64>,
}

/// One UTXO as returned by mempool.space `/address/{addr}/utxo`.
#[derive(Clone, Debug, Deserialize)]
pub struct MempoolUtxo {
    pub txid: String,
    pub vout: u32,
    pub value: u64,
    #[serde(default)]
    pub status: UtxoStatus,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RecommendedFees {
    #[serde(rename = "fastestFee")]
    pub fastest_fee: u64,
    #[serde(rename = "halfHourFee")]
    pub half_hour_fee: u64,
    #[serde(rename = "hourFee")]
    pub hour_fee: u64,
    #[serde(rename = "economyFee")]
    pub economy_fee: u64,
    #[serde(rename = "minimumFee")]
    pub minimum_fee: u64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct TxStatus {
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    pub block_height: Option<u32>,
    #[serde(default)]
    pub block_time: Option<u64>,
}

fn valid_txid(txid: &str) -> bool {
    txid.len() == 64 && txid.bytes().all(|b| b.is_ascii_hexdigit())
}

fn valid_address_path(address: &str) -> bool {
    !address.is_empty()
        && address.len() <= 100
        && address.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Thin REST client for mempool.space (mainnet or testnet4).
#[derive(Clone)]
pub struct MempoolClient {
    http: reqwest::Client,
    base: String,
}

impl MempoolClient {
    pub fn new(base: impl Into<String>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(8))
            .user_agent("gpWallet/0.1")
            .build()
            .map_err(|e| WalletError::other(tf("初始化网络客户端失败：{}", &[&e.to_string()])))?;
        Ok(Self::with_client(base, http))
    }

    /// Build a client that reuses a shared `reqwest::Client` (connection pool
    /// and TLS configuration), instead of constructing one per request.
    pub fn with_client(base: impl Into<String>, http: reqwest::Client) -> Self {
        Self {
            http,
            base: base.into().trim_end_matches('/').to_string(),
        }
    }

    #[allow(dead_code)]
    pub fn for_network(network: BtcNetwork) -> Result<Self> {
        Self::new(network.api_base())
    }

    async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("{}{}", self.base, path);
        let resp = self.http.get(&url).send().await?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(WalletError::Network(tf(
                "mempool.space 返回 HTTP {}：{}",
                &[&status.as_u16().to_string(), &truncate(&text, 160)],
            )));
        }
        serde_json::from_str::<T>(&text).map_err(|e| {
            WalletError::InvalidData(tf("mempool.space 响应无法解析：{}", &[&e.to_string()]))
        })
    }

    pub async fn address_utxos(&self, address: &str) -> Result<Vec<MempoolUtxo>> {
        if !valid_address_path(address) {
            return Err(WalletError::InvalidAddress(t("地址格式无效").into()));
        }
        self.get_json(&format!("/address/{address}/utxo")).await
    }

    pub async fn recommended_fees(&self) -> Result<RecommendedFees> {
        self.get_json("/v1/fees/recommended").await
    }

    pub async fn tx_hex(&self, txid: &str) -> Result<String> {
        if !valid_txid(txid) {
            return Err(WalletError::InvalidData(t("交易 ID 格式无效").into()));
        }
        let url = format!("{}/tx/{txid}/hex", self.base);
        let resp = self.http.get(&url).send().await?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(WalletError::Network(tf(
                "获取前序交易失败（HTTP {}）：{}",
                &[&status.as_u16().to_string(), &truncate(&text, 160)],
            )));
        }
        let hex = text.trim().to_string();
        if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(WalletError::InvalidData(t("前序交易数据格式无效").into()));
        }
        Ok(hex)
    }

    /// Fetch tx status; returns `Ok(None)` when mempool.space reports 404
    /// (the transaction is neither in the mempool nor mined).
    pub async fn tx_status_opt(&self, txid: &str) -> Result<Option<TxStatus>> {
        if !valid_txid(txid) {
            return Err(WalletError::InvalidData(t("交易 ID 格式无效").into()));
        }
        let url = format!("{}/tx/{txid}/status", self.base);
        let resp = self.http.get(&url).send().await?;
        let status = resp.status();
        let text = resp.text().await?;
        if status.as_u16() == 404 {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(WalletError::Network(tf(
                "mempool.space 返回 HTTP {}：{}",
                &[&status.as_u16().to_string(), &truncate(&text, 160)],
            )));
        }
        serde_json::from_str::<TxStatus>(&text)
            .map(Some)
            .map_err(|e| {
                WalletError::InvalidData(tf("mempool.space 响应无法解析：{}", &[&e.to_string()]))
            })
    }

    pub async fn tx_status(&self, txid: &str) -> Result<TxStatus> {
        self.tx_status_opt(txid).await?.ok_or_else(|| {
            WalletError::Network(t("mempool.space 返回 HTTP 404：交易不存在").into())
        })
    }

    /// Current chain tip height (used to compute confirmations).
    pub async fn tip_height(&self) -> Result<u32> {
        let url = format!("{}/blocks/tip/height", self.base);
        let resp = self.http.get(&url).send().await?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(WalletError::Network(tf(
                "获取区块高度失败（HTTP {}）",
                &[&status.as_u16().to_string()],
            )));
        }
        text.trim()
            .parse::<u32>()
            .map_err(|_| WalletError::InvalidData(t("区块高度响应无效").into()))
    }

    /// Broadcast a signed raw transaction (hex). Returns the txid reported by mempool.space.
    pub async fn broadcast(&self, raw_hex: &str) -> Result<String> {
        let url = format!("{}/tx", self.base);
        let resp = self
            .http
            .post(&url)
            .header(reqwest::header::CONTENT_TYPE, "text/plain")
            .body(raw_hex.to_string())
            .send()
            .await?;
        let status = resp.status();
        let text = resp.text().await?;
        let trimmed = text.trim();
        if !status.is_success() {
            return Err(WalletError::Broadcast(tf(
                "mempool.space 拒绝交易：{}",
                &[&truncate(trimmed, 240)],
            )));
        }
        if !valid_txid(trimmed) {
            return Err(WalletError::Broadcast(tf(
                "广播返回了意外的响应：{}",
                &[&truncate(trimmed, 160)],
            )));
        }
        Ok(trimmed.to_string())
    }
}

fn truncate(s: &str, max: usize) -> String {
    let t = s.trim();
    if t.chars().count() <= max {
        t.to_string()
    } else {
        let mut out: String = t.chars().take(max).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_string, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn client(server: &MockServer) -> MempoolClient {
        MempoolClient::new(server.uri()).unwrap()
    }

    #[tokio::test]
    async fn utxos_and_fees_parse() {
        let server = MockServer::start().await;
        let addr = "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu";
        Mock::given(method("GET"))
            .and(path(format!("/address/{addr}/utxo")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"txid": "a".repeat(64), "vout": 0, "value": 100000, "status": {"confirmed": true, "block_height": 100}},
                {"txid": "b".repeat(64), "vout": 1, "value": 5000, "status": {"confirmed": false}}
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/fees/recommended"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "fastestFee": 20, "halfHourFee": 15, "hourFee": 10, "economyFee": 5, "minimumFee": 1
            })))
            .mount(&server)
            .await;

        let c = client(&server);
        let utxos = c.address_utxos(addr).await.unwrap();
        assert_eq!(utxos.len(), 2);
        assert!(utxos[0].status.confirmed);
        assert_eq!(utxos[0].value, 100000);
        let fees = c.recommended_fees().await.unwrap();
        assert_eq!(fees.fastest_fee, 20);
        assert_eq!(fees.minimum_fee, 1);
    }

    #[tokio::test]
    async fn broadcast_posts_plain_text_and_returns_txid() {
        let server = MockServer::start().await;
        let txid = "c".repeat(64);
        Mock::given(method("POST"))
            .and(path("/tx"))
            .and(header("content-type", "text/plain"))
            .and(body_string("deadbeef"))
            .respond_with(ResponseTemplate::new(200).set_body_string(&txid))
            .mount(&server)
            .await;
        let c = client(&server);
        assert_eq!(c.broadcast("deadbeef").await.unwrap(), txid);
    }

    #[tokio::test]
    async fn broadcast_error_is_readable() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/tx"))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_string("sendrawtransaction RPC error: min relay fee not met"),
            )
            .mount(&server)
            .await;
        let c = client(&server);
        let err = c.broadcast("deadbeef").await.unwrap_err();
        assert!(matches!(err, WalletError::Broadcast(_)));
        assert!(err.to_string().contains("min relay fee"));
    }

    #[tokio::test]
    async fn tx_status_and_hex() {
        let server = MockServer::start().await;
        let txid = "d".repeat(64);
        Mock::given(method("GET"))
            .and(path(format!("/tx/{txid}/status")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"confirmed": true, "block_height": 42})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/tx/{txid}/hex")))
            .respond_with(ResponseTemplate::new(200).set_body_string("02000000"))
            .mount(&server)
            .await;
        let c = client(&server);
        let st = c.tx_status(&txid).await.unwrap();
        assert!(st.confirmed);
        assert_eq!(st.block_height, Some(42));
        assert_eq!(c.tx_hex(&txid).await.unwrap(), "02000000");
        assert!(c.tx_status("../../etc").await.is_err());
    }

    #[tokio::test]
    async fn tx_status_opt_returns_none_on_404() {
        let server = MockServer::start().await;
        let txid = "e".repeat(64);
        Mock::given(method("GET"))
            .and(path(format!("/tx/{txid}/status")))
            .respond_with(ResponseTemplate::new(404).set_body_string("Transaction not found"))
            .mount(&server)
            .await;
        let c = client(&server);
        assert!(c.tx_status_opt(&txid).await.unwrap().is_none());
        assert!(c.tx_status(&txid).await.is_err());
    }
}
