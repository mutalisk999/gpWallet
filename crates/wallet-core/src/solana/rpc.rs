//! Solana JSON-RPC client: balances, mint metadata, fees, blockhash, broadcast
//! and signature status. Bound to one cluster (mainnet-beta / devnet) and one
//! endpoint; the endpoint is verified through `getGenesisHash`.

use std::time::{Duration, Instant};

use base64::Engine as _;
use futures::stream::{self, StreamExt};
use serde_json::{json, Value};

use crate::error::{Result, WalletError};
use crate::evm::chainlist::ProbedRpc;
use crate::evm::rpc::parse_rpc_url;
use crate::i18n::{t, tf};
use crate::solana::amount::sanitize_symbol;
use crate::solana::network::SolNetwork;
use crate::solana::pubkey::{metadata_address, pubkey_to_string, Pubkey};
use crate::solana::tokens::{ensure_supported_mint_program, MAX_TOKEN_DECIMALS};
use crate::solana::tx::{priority_fee_lamports, BASE_FEE_LAMPORTS, DEFAULT_CU_LIMIT};

const RPC_TIMEOUT: Duration = Duration::from_secs(25);
const PROBE_TIMEOUT: Duration = Duration::from_secs(4);
const PROBE_CONCURRENCY: usize = 6;

/// Priority-fee prices (micro-lamports per CU) used when the RPC exposes no
/// recent prioritization fees: no priority / typical / aggressive.
const DEFAULT_PRIORITY_PRICES: [u64; 3] = [0, 10_000, 100_000];

/// One fee tier: priority price plus the maximum total fee for a transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SolFeeQuote {
    pub price_micro_lamports_per_cu: u64,
    pub max_fee_lamports: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SolFeeTiers {
    pub slow: SolFeeQuote,
    pub standard: SolFeeQuote,
    pub fast: SolFeeQuote,
}

/// Base signature fee plus the priority fee for `cu_limit` at `price`.
pub fn fee_quote(price_micro_lamports_per_cu: u64, cu_limit: u32) -> SolFeeQuote {
    SolFeeQuote {
        price_micro_lamports_per_cu,
        max_fee_lamports: BASE_FEE_LAMPORTS
            .saturating_add(priority_fee_lamports(price_micro_lamports_per_cu, cu_limit)),
    }
}

/// Build the three ordered fee tiers from low / typical / high prices.
pub fn fee_tiers_from_prices(prices: [u64; 3], cu_limit: u32) -> SolFeeTiers {
    let [low, mid, high] = prices;
    let mid = mid.max(low);
    let high = high.max(mid);
    SolFeeTiers {
        slow: fee_quote(low, cu_limit),
        standard: fee_quote(mid, cu_limit),
        fast: fee_quote(high, cu_limit),
    }
}

#[derive(Clone, Debug)]
pub struct SolMintInfo {
    pub decimals: u8,
    /// Base58 program id that owns the mint (SPL Token or Token-2022).
    pub token_program: String,
    pub symbol: Option<String>,
}

/// On-chain status of a broadcast transaction.
#[derive(Clone, Debug)]
pub struct SolTxStatus {
    pub confirmations: Option<u64>,
    pub finalized: bool,
    pub error: Option<String>,
}

fn map_rpc_error(raw: &str) -> WalletError {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("insufficient funds") || lower.contains("insufficient lamports") {
        WalletError::InsufficientFunds(t("原生币余额不足以支付金额和手续费").into())
    } else if lower.contains("blockhash not found") {
        WalletError::BroadcastBlockhashExpired
    } else if lower.contains("already been processed") || lower.contains("already processed") {
        WalletError::Broadcast(t("该交易已在网络中").into())
    } else if lower.contains("transaction simulation failed") {
        let truncated: String = raw.chars().take(240).collect();
        WalletError::Broadcast(tf("交易模拟失败：{}", &[&truncated]))
    } else if lower.contains("timeout") || lower.contains("timed out") {
        WalletError::Network(t("RPC 请求超时，请稍后重试").into())
    } else {
        let truncated: String = raw.chars().take(260).collect();
        WalletError::Network(tf("Solana RPC 错误：{}", &[&truncated]))
    }
}

/// Solana JSON-RPC facade bound to one cluster and one endpoint.
#[derive(Clone)]
pub struct SolRpc {
    network: SolNetwork,
    url: String,
    http: reqwest::Client,
}

impl SolRpc {
    pub fn new(network: SolNetwork, url: &str, http: reqwest::Client) -> Result<Self> {
        let trimmed = url.trim();
        parse_rpc_url(trimmed)?;
        Ok(Self {
            network,
            url: trimmed.to_string(),
            http,
        })
    }

    pub fn network(&self) -> SolNetwork {
        self.network
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value> {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let fut = self.http.post(&self.url).json(&body).send();
        let resp = tokio::time::timeout(RPC_TIMEOUT, fut)
            .await
            .map_err(|_| WalletError::Network(t("RPC 请求超时，请稍后重试").into()))?
            .map_err(|e| WalletError::Network(e.without_url().to_string()))?;
        let value: Value = resp.json().await.map_err(|e| {
            WalletError::InvalidData(tf("Solana RPC 返回无法解析：{}", &[&e.to_string()]))
        })?;
        if let Some(error) = value.get("error") {
            let msg = error
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or(t("未知错误"));
            return Err(map_rpc_error(msg));
        }
        Ok(value.get("result").cloned().unwrap_or(Value::Null))
    }

    /// Verify that the endpoint serves the expected cluster.
    pub async fn verify_genesis_hash(&self) -> Result<()> {
        let value = self.request("getGenesisHash", json!([])).await?;
        let hash = value.as_str().ok_or_else(|| {
            WalletError::InvalidData(t("Solana RPC 返回的 genesis hash 无效").into())
        })?;
        if hash != self.network.genesis_hash() {
            return Err(WalletError::Network(tf(
                "Solana RPC 节点 genesis hash 不匹配（期望 {}，实际 {}）",
                &[self.network.genesis_hash(), hash],
            )));
        }
        Ok(())
    }

    /// Lamport balance of an account.
    pub async fn balance(&self, address: &Pubkey) -> Result<u64> {
        let value = self
            .request("getBalance", json!([pubkey_to_string(address)]))
            .await?;
        value
            .get("value")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| WalletError::InvalidData(t("Solana 余额响应无效").into()))
    }

    /// True when the account exists on-chain.
    pub async fn account_exists(&self, address: &Pubkey) -> Result<bool> {
        let value = self
            .request(
                "getAccountInfo",
                json!([pubkey_to_string(address), {"encoding": "base64"}]),
            )
            .await?;
        Ok(value.get("value").map(|v| !v.is_null()).unwrap_or(false))
    }

    /// Read mint decimals, owning token program and (when present) the Metaplex
    /// metadata symbol.
    pub async fn fetch_mint_info(&self, mint: &Pubkey) -> Result<SolMintInfo> {
        let value = self
            .request(
                "getAccountInfo",
                json!([pubkey_to_string(mint), {"encoding": "base64"}]),
            )
            .await?;
        let Some(info) = value.get("value").filter(|v| !v.is_null()) else {
            return Err(WalletError::InvalidData(t("代币铸造地址不存在").into()));
        };
        let owner = info
            .get("owner")
            .and_then(|o| o.as_str())
            .ok_or_else(|| WalletError::InvalidData(t("代币铸造地址不存在").into()))?;
        // Only classic SPL Token mints are accepted: Token-2022 extensions can
        // change the amount the recipient receives, which the wallet cannot
        // preview, so such mints are rejected instead of silently mis-sending.
        ensure_supported_mint_program(owner)?;
        let encoded = info
            .get("data")
            .and_then(|d| d.get(0))
            .and_then(|d| d.as_str())
            .ok_or_else(|| WalletError::InvalidData(t("铸造账户数据过短").into()))?;
        let data = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|_| WalletError::InvalidData(t("铸造账户数据过短").into()))?;
        // Base mint layout: COption<Pubkey> (36) | supply (8) | decimals (1) ...
        if data.len() < 45 {
            return Err(WalletError::InvalidData(t("铸造账户数据过短").into()));
        }
        let decimals = data[44];
        if decimals > MAX_TOKEN_DECIMALS {
            return Err(WalletError::InvalidData(
                t("代币 decimals 超出支持范围（0–18）").into(),
            ));
        }
        let symbol = self.fetch_metaplex_symbol(mint).await;
        Ok(SolMintInfo {
            decimals,
            token_program: owner.to_string(),
            symbol,
        })
    }

    /// Read the symbol from the Metaplex metadata account; `None` when the mint
    /// has no metadata or it cannot be parsed.
    async fn fetch_metaplex_symbol(&self, mint: &Pubkey) -> Option<String> {
        let metadata = metadata_address(mint);
        let value = self
            .request(
                "getAccountInfo",
                json!([pubkey_to_string(&metadata), {"encoding": "base64"}]),
            )
            .await
            .ok()?;
        let info = value.get("value").filter(|v| !v.is_null())?;
        let encoded = info.get("data")?.get(0)?.as_str()?;
        let data = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .ok()?;
        parse_metadata_symbol(&data)
    }

    /// Amount held by a token account; a missing account counts as zero.
    pub async fn token_balance(&self, ata: &Pubkey) -> Result<u64> {
        match self
            .request("getTokenAccountBalance", json!([pubkey_to_string(ata)]))
            .await
        {
            Ok(value) => {
                let amount = value
                    .get("value")
                    .and_then(|v| v.get("amount"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("0");
                amount
                    .parse::<u64>()
                    .map_err(|_| WalletError::InvalidData(t("代币余额响应无效").into()))
            }
            Err(e) => {
                let text = e.to_string().to_ascii_lowercase();
                if text.contains("could not find account") {
                    Ok(0)
                } else {
                    Err(e)
                }
            }
        }
    }

    /// Latest blockhash (32 raw bytes) at `confirmed` commitment.
    pub async fn latest_blockhash(&self) -> Result<[u8; 32]> {
        let value = self
            .request("getLatestBlockhash", json!([{"commitment": "confirmed"}]))
            .await?;
        let hash = value
            .get("value")
            .and_then(|v| v.get("blockhash"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| WalletError::InvalidData(t("无法获取最近的区块哈希").into()))?;
        let bytes = bs58::decode(hash)
            .into_vec()
            .map_err(|_| WalletError::InvalidData(t("区块哈希格式无效").into()))?;
        bytes
            .try_into()
            .map_err(|_| WalletError::InvalidData(t("区块哈希格式无效").into()))
    }

    /// Broadcast a wire-format transaction and return its base58 signature.
    pub async fn send_transaction(&self, raw: &[u8]) -> Result<String> {
        let encoded = base64::engine::general_purpose::STANDARD.encode(raw);
        let value = self
            .request(
                "sendTransaction",
                json!([encoded, {"encoding": "base64", "preflightCommitment": "confirmed"}]),
            )
            .await?;
        value
            .as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| WalletError::Broadcast(t("广播返回了意外的响应：签名缺失").into()))
    }

    /// Status of `signature`; `None` when the cluster does not know it yet.
    /// `searchTransactionHistory` covers signatures older than the recent
    /// status cache, which matters for records refreshed after a restart.
    pub async fn signature_status(&self, signature: &str) -> Result<Option<SolTxStatus>> {
        let value = self
            .request(
                "getSignatureStatuses",
                json!([[signature], {"searchTransactionHistory": true}]),
            )
            .await?;
        let Some(entry) = value
            .get("value")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .filter(|e| !e.is_null())
        else {
            return Ok(None);
        };
        let confirmations = entry.get("confirmations").and_then(|c| c.as_u64());
        let commitment = entry
            .get("confirmationStatus")
            .and_then(|s| s.as_str())
            .unwrap_or("");
        let finalized = matches!(commitment, "finalized" | "maximized");
        let error = entry
            .get("err")
            .filter(|e| !e.is_null())
            .map(|e| e.to_string());
        Ok(Some(SolTxStatus {
            confirmations,
            finalized,
            error,
        }))
    }

    /// Fee actually charged for a confirmed transaction (lamports), read from
    /// `getTransaction`'s `meta.fee`. `None` while the transaction is not yet
    /// available.
    pub async fn transaction_fee(&self, signature: &str) -> Result<Option<u64>> {
        let value = self
            .request(
                "getTransaction",
                json!([
                    signature,
                    {"encoding": "json", "maxSupportedTransactionVersion": 0}
                ]),
            )
            .await?;
        if value.is_null() {
            return Ok(None);
        }
        Ok(value
            .get("meta")
            .and_then(|m| m.get("fee"))
            .and_then(|f| f.as_u64()))
    }

    /// Low / typical / high priority-fee prices from recent blocks.
    async fn recent_priority_prices(&self, writable: &[Pubkey]) -> Result<[u64; 3]> {
        let accounts: Vec<String> = writable.iter().map(pubkey_to_string).collect();
        let value = self
            .request("getRecentPrioritizationFees", json!([accounts]))
            .await?;
        let mut fees: Vec<u64> = value
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|e| e.get("prioritizationFee").and_then(|f| f.as_u64()))
                    .collect()
            })
            .unwrap_or_default();
        if fees.is_empty() {
            return Ok(DEFAULT_PRIORITY_PRICES);
        }
        fees.sort_unstable();
        let slow = percentile(&fees, 0.25);
        let standard = percentile(&fees, 0.5).max(slow);
        let fast = percentile(&fees, 0.9).max(standard);
        Ok([slow, standard, fast])
    }

    /// Three fee tiers for the default compute-unit limit. Falls back to
    /// conservative defaults when the node rejects `getRecentPrioritizationFees`.
    pub async fn fee_tiers(&self, writable: &[Pubkey]) -> SolFeeTiers {
        let prices = self
            .recent_priority_prices(writable)
            .await
            .unwrap_or(DEFAULT_PRIORITY_PRICES);
        fee_tiers_from_prices(prices, DEFAULT_CU_LIMIT)
    }
}

fn percentile(sorted: &[u64], fraction: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let index = ((sorted.len() - 1) as f64 * fraction).round() as usize;
    sorted[index.min(sorted.len() - 1)]
}

/// Parse the symbol out of a Metaplex MetadataV1 account (Borsh layout).
fn parse_metadata_symbol(data: &[u8]) -> Option<String> {
    if data.len() < 69 || data[0] != 4 {
        return None;
    }
    let mut offset = 1 + 32 + 32;
    let name_len = u32::from_le_bytes(data.get(offset..offset + 4)?.try_into().ok()?) as usize;
    offset = offset.checked_add(4)?.checked_add(name_len)?;
    let symbol_len = u32::from_le_bytes(data.get(offset..offset + 4)?.try_into().ok()?) as usize;
    offset = offset.checked_add(4)?;
    if symbol_len == 0 || symbol_len > 32 {
        return None;
    }
    let bytes = data.get(offset..offset + symbol_len)?;
    let text = std::str::from_utf8(bytes).ok()?;
    sanitize_symbol(text.trim_end_matches('\0'))
}

/// Probe one endpoint with `getGenesisHash`; returns latency in ms on match.
pub async fn probe_sol_rpc(http: &reqwest::Client, url: &str, network: SolNetwork) -> Option<u64> {
    let parsed = parse_rpc_url(url).ok()?;
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "getGenesisHash", "params": []});
    let started = Instant::now();
    let resp = http
        .post(parsed)
        .timeout(PROBE_TIMEOUT)
        .json(&body)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let value: Value = resp.json().await.ok()?;
    let hash = value.get("result")?.as_str()?;
    (hash == network.genesis_hash()).then(|| started.elapsed().as_millis() as u64)
}

/// Probe candidates concurrently (bounded) and rank reachable ones by latency.
pub async fn rank_sol_rpcs(
    http: &reqwest::Client,
    candidates: &[String],
    network: SolNetwork,
) -> Vec<ProbedRpc> {
    let mut results: Vec<ProbedRpc> = stream::iter(candidates.iter().cloned())
        .map(|url| async move {
            let latency = probe_sol_rpc(http, &url, network).await;
            latency.map(|latency_ms| ProbedRpc { url, latency_ms })
        })
        .buffer_unordered(PROBE_CONCURRENCY)
        .filter_map(|r| async move { r })
        .collect()
        .await;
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

    #[test]
    fn fee_quotes_add_base_fee_and_priority() {
        let q = fee_quote(0, 200_000);
        assert_eq!(q.max_fee_lamports, 5_000);
        let q = fee_quote(1_000, 200_000);
        assert_eq!(q.max_fee_lamports, 5_000 + 200);
        let tiers = fee_tiers_from_prices([0, 1_000, 10_000], 200_000);
        assert!(tiers.slow.max_fee_lamports <= tiers.standard.max_fee_lamports);
        assert!(tiers.standard.max_fee_lamports <= tiers.fast.max_fee_lamports);
        // Out-of-order inputs are clamped so the tiers stay ordered.
        let tiers = fee_tiers_from_prices([9_000, 1_000, 100], 200_000);
        assert!(tiers.slow.max_fee_lamports <= tiers.standard.max_fee_lamports);
        assert!(tiers.standard.max_fee_lamports <= tiers.fast.max_fee_lamports);
    }

    #[test]
    fn percentiles_pick_expected_indexes() {
        let values = [1u64, 2, 3, 4, 5];
        assert_eq!(percentile(&values, 0.25), 2);
        assert_eq!(percentile(&values, 0.5), 3);
        assert_eq!(percentile(&values, 0.9), 5);
        assert_eq!(percentile(&[], 0.5), 0);
        assert_eq!(percentile(&[7], 0.9), 7);
    }

    /// An expired blockhash is the only broadcast failure that invalidates the
    /// signed bytes, so the mapping from the RPC message must stay exact.
    #[test]
    fn expired_blockhash_maps_to_dedicated_error() {
        let err = map_rpc_error("Blockhash not found");
        assert!(err.is_expired_blockhash(), "{err}");
        assert!(matches!(err, WalletError::BroadcastBlockhashExpired));
        // Other transport-level failures stay retryable broadcasts/network errors.
        assert!(!map_rpc_error("already been processed").is_expired_blockhash());
        assert!(matches!(
            map_rpc_error("node is behind"),
            WalletError::Network(_)
        ));
    }

    /// Classic SPL mints are accepted (decimals parsed from byte 44), while
    /// Token-2022 mints are rejected before any amount can be sent.
    #[tokio::test]
    async fn fetch_mint_info_accepts_classic_and_rejects_token_2022() {
        use crate::solana::pubkey::{TOKEN_2022_PROGRAM, TOKEN_PROGRAM};
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let mint = [3u8; 32];
        let mut account = vec![0u8; 82];
        account[44] = 6;
        let encoded = base64::engine::general_purpose::STANDARD.encode(&account);

        let classic = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": {"value": {"owner": TOKEN_PROGRAM, "data": [encoded, "base64"]}}
            })))
            .mount(&classic)
            .await;
        let rpc = SolRpc::new(SolNetwork::Devnet, &classic.uri(), reqwest::Client::new()).unwrap();
        let info = rpc.fetch_mint_info(&mint).await.unwrap();
        assert_eq!(info.decimals, 6);
        assert_eq!(info.token_program, TOKEN_PROGRAM);
        // The same mock answers the metadata lookup with the mint account,
        // whose first byte is not MetadataV1, so no symbol is reported.
        assert_eq!(info.symbol, None);

        let token_2022 = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": {"value": {"owner": TOKEN_2022_PROGRAM, "data": [encoded, "base64"]}}
            })))
            .mount(&token_2022)
            .await;
        let rpc = SolRpc::new(
            SolNetwork::Devnet,
            &token_2022.uri(),
            reqwest::Client::new(),
        )
        .unwrap();
        let err = rpc.fetch_mint_info(&mint).await.unwrap_err();
        assert!(err.to_string().contains("Token-2022"), "{err}");
    }

    #[test]
    fn parses_metaplex_metadata_symbol() {
        let mut data = vec![4u8];
        data.extend_from_slice(&[9u8; 32]); // update authority
        data.extend_from_slice(&[8u8; 32]); // mint
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(b"Test");
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(b"USDC");
        assert_eq!(parse_metadata_symbol(&data).as_deref(), Some("USDC"));
        // Wrong key byte (not MetadataV1).
        data[0] = 5;
        assert_eq!(parse_metadata_symbol(&data), None);
        // Truncated data must not panic.
        assert_eq!(parse_metadata_symbol(&data[..40]), None);
    }
}
