use std::fmt::Display;
use std::time::Duration;

use alloy::eips::BlockNumberOrTag;
use alloy::network::Ethereum;
use alloy::primitives::{Address, Bytes, B256, U256};
use alloy::providers::{Provider, RootProvider};
use alloy::rpc::types::{FeeHistory, TransactionRequest};
use alloy::transports::http::reqwest::Url;

use crate::error::{Result, WalletError};
use crate::evm::chains::EvmChain;
use crate::evm::tokens::{
    decimals_calldata, decode_u256, encode_balance_of, parse_erc20_decimals, parse_erc20_symbol,
    symbol_calldata,
};
use crate::evm::tx::{compute_eip1559_fees, FeeQuote};
use crate::i18n::{t, tf};

const RPC_TIMEOUT: Duration = Duration::from_secs(25);

#[derive(Clone, Debug)]
pub struct TokenMetadata {
    pub symbol: Option<String>,
    pub decimals: u8,
}

/// Three fee tiers (unit price per gas) derived from on-chain data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeeTiers {
    pub slow: FeeQuote,
    pub standard: FeeQuote,
    pub fast: FeeQuote,
}

/// Build three EIP-1559 quotes from a base fee and low / mid / high priority fees.
pub fn eip1559_fee_tiers(
    base_fee: u128,
    priority_low: u128,
    priority_mid: u128,
    priority_high: u128,
) -> FeeTiers {
    let low = priority_low.min(priority_mid);
    let high = priority_high.max(priority_mid);
    let quote = |priority: u128| {
        let (max_fee_per_gas, max_priority_fee_per_gas) = compute_eip1559_fees(base_fee, priority);
        FeeQuote::Eip1559 {
            max_fee_per_gas,
            max_priority_fee_per_gas: max_priority_fee_per_gas.min(max_fee_per_gas),
        }
    };
    FeeTiers {
        slow: quote(low),
        standard: quote(priority_mid),
        fast: quote(high),
    }
}

/// Build three legacy gas-price quotes around the node's current `eth_gasPrice`.
pub fn legacy_fee_tiers(gas_price: u128) -> FeeTiers {
    // Slow uses the node's suggested price (never below what the node accepts);
    // standard and fast add a 10% / 25% bump for faster inclusion.
    let standard = gas_price.max(gas_price.saturating_add(gas_price / 10));
    let fast = standard.max(gas_price.saturating_add(gas_price / 4));
    FeeTiers {
        slow: FeeQuote::Legacy { gas_price },
        standard: FeeQuote::Legacy {
            gas_price: standard,
        },
        fast: FeeQuote::Legacy { gas_price: fast },
    }
}

fn average_reward(history: &FeeHistory, index: usize) -> Option<u128> {
    let rows = history.reward.as_ref()?;
    let mut sum = 0u128;
    let mut count = 0u128;
    for row in rows {
        if let Some(value) = row.get(index) {
            if *value > 0 {
                sum = sum.saturating_add(*value);
                count += 1;
            }
        }
    }
    (count > 0).then(|| sum / count)
}

#[derive(Clone, Debug)]
pub struct ReceiptInfo {
    pub success: bool,
    pub block_number: Option<u64>,
    pub gas_used: u64,
    pub effective_gas_price: Option<u128>,
}

fn map_rpc_error(e: impl Display) -> WalletError {
    let raw = e.to_string();
    let lower = raw.to_ascii_lowercase();
    if lower.contains("insufficient funds") {
        WalletError::InsufficientFunds(t("原生币余额不足以支付金额和手续费").into())
    } else if lower.contains("nonce too low") {
        WalletError::Broadcast(t("交易 nonce 过低，请刷新余额后重试").into())
    } else if lower.contains("already known") {
        WalletError::Broadcast(t("该交易已在网络中").into())
    } else if lower.contains("replacement transaction underpriced") {
        WalletError::Broadcast(t("存在同 nonce 的待处理交易，暂时无法替换").into())
    } else if lower.contains("execution reverted") {
        WalletError::Broadcast(t("交易执行被回滚（可能是代币余额不足或合约限制）").into())
    } else if lower.contains("timeout") || lower.contains("timed out") {
        WalletError::Network(t("RPC 请求超时，请稍后重试").into())
    } else {
        let truncated: String = raw.chars().take(260).collect();
        WalletError::Network(tf("RPC 错误：{}", &[&truncated]))
    }
}

async fn wait<F: std::future::IntoFuture>(fut: F) -> Result<F::Output> {
    tokio::time::timeout(RPC_TIMEOUT, fut.into_future())
        .await
        .map_err(|_| WalletError::Network(t("RPC 请求超时，请稍后重试").into()))
}

/// EVM JSON-RPC facade bound to one chain and one RPC endpoint.
#[derive(Clone)]
pub struct EvmRpc {
    chain: EvmChain,
    url: String,
    provider: RootProvider<Ethereum>,
}

/// Parse and validate an RPC URL.
///
/// Only `https://` URLs are accepted, with a single exception for local
/// development nodes: plain `http://` is allowed only when the parsed host is
/// exactly `localhost` or `127.0.0.1` (not a prefix match such as
/// `localhost.evil.com`, and never a deceptive `user@host` form).
pub fn parse_rpc_url(url: &str) -> Result<Url> {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed.len() > 300
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(WalletError::InvalidData(t("RPC 地址无效").into()));
    }
    let parsed = Url::parse(trimmed)
        .map_err(|e| WalletError::InvalidData(tf("RPC 地址无效：{}", &[&e.to_string()])))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(WalletError::InvalidData(
            t("RPC 地址不能包含用户名或密码").into(),
        ));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| WalletError::InvalidData(t("RPC 地址缺少主机名").into()))?;
    let allowed = match parsed.scheme() {
        "https" => true,
        "http" => matches!(host, "localhost" | "127.0.0.1"),
        _ => false,
    };
    if !allowed {
        return Err(WalletError::InvalidData(
            t("RPC 地址必须以 https:// 开头（本地测试仅允许 http://localhost 或 http://127.0.0.1）")
                .into(),
        ));
    }
    Ok(parsed)
}

impl EvmRpc {
    pub fn new(chain: EvmChain, url: &str) -> Result<Self> {
        let trimmed = url.trim();
        let parsed = parse_rpc_url(trimmed)?;
        Ok(Self {
            chain,
            url: trimmed.to_string(),
            provider: RootProvider::<Ethereum>::new_http(parsed),
        })
    }

    pub fn chain(&self) -> EvmChain {
        self.chain
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// Verify that the endpoint actually serves the expected chain.
    pub async fn verify_chain_id(&self) -> Result<()> {
        let id = wait(self.provider.get_chain_id())
            .await?
            .map_err(map_rpc_error)?;
        if id != self.chain.chain_id() {
            return Err(WalletError::Network(tf(
                "RPC 节点 chainId 不匹配（期望 {}，实际 {}）",
                &[&self.chain.chain_id().to_string(), &id.to_string()],
            )));
        }
        Ok(())
    }

    pub async fn native_balance(&self, address: Address) -> Result<U256> {
        wait(self.provider.get_balance(address))
            .await?
            .map_err(map_rpc_error)
    }

    pub async fn eth_call(&self, to: Address, data: Vec<u8>) -> Result<Bytes> {
        let input: alloy::rpc::types::TransactionInput = Bytes::from(data).into();
        let tx = TransactionRequest::default().to(to).input(input);
        wait(self.provider.call(tx)).await?.map_err(map_rpc_error)
    }

    pub async fn erc20_balance(&self, token: Address, owner: Address) -> Result<U256> {
        let data = self.eth_call(token, encode_balance_of(owner)).await?;
        decode_u256(&data)
    }

    /// Read `symbol()` (optional, may be non-standard) and `decimals()` (required).
    pub async fn fetch_token_metadata(&self, token: Address) -> Result<TokenMetadata> {
        let decimals_data = self
            .eth_call(token, decimals_calldata())
            .await
            .map_err(|e| {
                WalletError::InvalidData(tf(
                    "无法读取代币 decimals()，请确认这是标准 ERC-20 合约：{}",
                    &[&e.to_string()],
                ))
            })?;
        let decimals = parse_erc20_decimals(&decimals_data).ok_or_else(|| {
            WalletError::InvalidData(t("代币 decimals() 返回值无效（仅支持 0–36）").into())
        })?;
        let symbol = match self.eth_call(token, symbol_calldata()).await {
            Ok(data) => parse_erc20_symbol(&data),
            Err(_) => None,
        };
        Ok(TokenMetadata { symbol, decimals })
    }

    pub async fn nonce_pending(&self, address: Address) -> Result<u64> {
        wait(self.provider.get_transaction_count(address).pending())
            .await?
            .map_err(map_rpc_error)
    }

    pub async fn estimate_gas(
        &self,
        from: Address,
        to: Address,
        value: U256,
        data: Vec<u8>,
    ) -> Result<u64> {
        let input: alloy::rpc::types::TransactionInput = Bytes::from(data).into();
        let tx = TransactionRequest::default()
            .from(from)
            .to(to)
            .value(value)
            .input(input);
        wait(self.provider.estimate_gas(tx)).await?.map_err(|e| {
            let msg = e.to_string().to_ascii_lowercase();
            if msg.contains("insufficient funds") {
                WalletError::InsufficientFunds(t("原生币余额不足以支付金额和手续费").into())
            } else if msg.contains("execution reverted") {
                WalletError::Other(
                    t("交易预估失败：合约执行被回滚（请检查代币余额与收款地址）").into(),
                )
            } else {
                map_rpc_error(e)
            }
        })
    }

    /// Estimate fees, preferring EIP-1559 and falling back to legacy `gasPrice`.
    pub async fn fee_quote(&self) -> Result<FeeQuote> {
        let block = wait(self.provider.get_block_by_number(BlockNumberOrTag::Latest))
            .await?
            .map_err(map_rpc_error)?;
        let base_fee = block
            .as_ref()
            .and_then(|b| b.header.base_fee_per_gas)
            .unwrap_or(0);

        if base_fee > 0 {
            if let Ok(Ok(est)) = wait(self.provider.estimate_eip1559_fees()).await {
                let (max_fee, priority) =
                    compute_eip1559_fees(base_fee as u128, est.max_priority_fee_per_gas);
                let max_fee = max_fee.max(est.max_fee_per_gas);
                if max_fee > 0 {
                    return Ok(FeeQuote::Eip1559 {
                        max_fee_per_gas: max_fee,
                        max_priority_fee_per_gas: priority.min(max_fee),
                    });
                }
            }
        }

        // Legacy fallback (e.g. BSC with no/zero base fee or no priority-fee endpoint).
        let gas_price = wait(self.provider.get_gas_price())
            .await?
            .map_err(map_rpc_error)?;
        if gas_price == 0 {
            return Err(WalletError::Unavailable(
                t("RPC 返回的 gasPrice 为 0，请更换节点").into(),
            ));
        }
        Ok(FeeQuote::Legacy { gas_price })
    }

    /// Fee unit prices for three tiers (slow / standard / fast).
    ///
    /// EIP-1559 chains (base fee > 0): priority fees come from `eth_feeHistory`
    /// reward percentiles (10 / 50 / 90) averaged over recent blocks, falling
    /// back to `eth_maxPriorityFeePerGas`; `maxFeePerGas = 2 × baseFee + priority`.
    /// Legacy chains (e.g. BSC): three gas prices around `eth_gasPrice`.
    pub async fn fee_tiers(&self) -> Result<FeeTiers> {
        let block = wait(self.provider.get_block_by_number(BlockNumberOrTag::Latest))
            .await?
            .map_err(map_rpc_error)?;
        let base_fee = block
            .as_ref()
            .and_then(|b| b.header.base_fee_per_gas)
            .unwrap_or(0);

        if base_fee > 0 {
            let history = match wait(self.provider.get_fee_history(
                5,
                BlockNumberOrTag::Latest,
                &[10.0, 50.0, 90.0],
            ))
            .await
            {
                Ok(Ok(h)) => Some(h),
                _ => None,
            };
            let low = history.as_ref().and_then(|h| average_reward(h, 0));
            let mid = history.as_ref().and_then(|h| average_reward(h, 1));
            let high = history.as_ref().and_then(|h| average_reward(h, 2));
            let est_priority = match wait(self.provider.estimate_eip1559_fees()).await {
                Ok(Ok(est)) => Some(est.max_priority_fee_per_gas),
                _ => None,
            };
            // 1 gwei fallback keeps all three tiers usable if the node exposes
            // neither reward percentiles nor a priority-fee estimate.
            let mid = mid.or(est_priority).unwrap_or(1_000_000_000);
            let low = low.unwrap_or(mid / 2);
            let high = high.unwrap_or(mid.saturating_mul(2));
            return Ok(eip1559_fee_tiers(base_fee as u128, low, mid, high));
        }

        let gas_price = wait(self.provider.get_gas_price())
            .await?
            .map_err(map_rpc_error)?;
        if gas_price == 0 {
            return Err(WalletError::Unavailable(
                t("RPC 返回的 gasPrice 为 0，请更换节点").into(),
            ));
        }
        Ok(legacy_fee_tiers(gas_price))
    }

    pub async fn send_raw_transaction(&self, raw: &[u8]) -> Result<String> {
        let pending = wait(self.provider.send_raw_transaction(raw))
            .await?
            .map_err(|e| match map_rpc_error(e) {
                WalletError::InsufficientFunds(m) => WalletError::InsufficientFunds(m),
                WalletError::Broadcast(m) => WalletError::Broadcast(m),
                WalletError::Network(m) => WalletError::Network(m),
                other => WalletError::Broadcast(other.to_string()),
            })?;
        Ok(format!("0x{}", hex::encode(pending.tx_hash().as_slice())))
    }

    /// Returns true when the node already knows this transaction (mempool or mined).
    /// Used to disambiguate broadcast failures such as timeouts after the node
    /// accepted the raw transaction.
    pub async fn transaction_exists(&self, txid: &str) -> bool {
        let Ok(hash) = txid.parse::<B256>() else {
            return false;
        };
        matches!(
            wait(self.provider.get_transaction_by_hash(hash)).await,
            Ok(Ok(Some(_)))
        )
    }

    pub async fn receipt(&self, txid: &str) -> Result<Option<ReceiptInfo>> {
        let hash: B256 = txid
            .parse()
            .map_err(|_| WalletError::InvalidData(t("交易 ID 格式无效").into()))?;
        let receipt = wait(self.provider.get_transaction_receipt(hash))
            .await?
            .map_err(map_rpc_error)?;
        Ok(receipt.map(|r| ReceiptInfo {
            success: r.status(),
            block_number: r.block_number,
            gas_used: r.gas_used,
            effective_gas_price: Some(r.effective_gas_price),
        }))
    }

    pub async fn block_number(&self) -> Result<u64> {
        wait(self.provider.get_block_number())
            .await?
            .map_err(map_rpc_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpc_url_validation_uses_parsed_host() {
        assert!(parse_rpc_url("https://eth.example.com/v1").is_ok());
        assert!(parse_rpc_url("https://rpc.example.com:8545").is_ok());
        assert!(parse_rpc_url("http://localhost:8545").is_ok());
        assert!(parse_rpc_url("http://127.0.0.1:8545/path").is_ok());

        // Prefix / userinfo tricks must be rejected.
        assert!(parse_rpc_url("http://localhost.evil.example").is_err());
        assert!(parse_rpc_url("http://127.0.0.1.evil.example").is_err());
        assert!(parse_rpc_url("http://localhost:80@evil.example").is_err());
        assert!(parse_rpc_url("http://127.0.0.1@evil.example").is_err());
        assert!(parse_rpc_url("http://evil.example").is_err());
        assert!(parse_rpc_url("https://user:pass@rpc.example.com").is_err());
        assert!(parse_rpc_url("wss://rpc.example.com").is_err());
        assert!(parse_rpc_url("https://").is_err());
        assert!(parse_rpc_url("").is_err());
        assert!(parse_rpc_url("https://rpc.example.com/a b").is_err());

        // EvmRpc::new enforces the same rules.
        let chain = EvmChain::EthSepolia;
        assert!(EvmRpc::new(chain, "http://localhost.evil.example").is_err());
        assert!(EvmRpc::new(chain, "https://user@rpc.example.com").is_err());
        assert!(EvmRpc::new(chain, "https://rpc.example.com").is_ok());
        assert!(EvmRpc::new(chain, "http://127.0.0.1:8545").is_ok());
    }

    #[test]
    fn eip1559_fee_tiers_are_monotonic() {
        let t = eip1559_fee_tiers(10_000_000_000, 500_000_000, 1_000_000_000, 2_000_000_000);
        let rate = |q: FeeQuote| q.max_fee_per_gas();
        assert_eq!(rate(t.slow), 20_000_000_000 + 500_000_000);
        assert_eq!(rate(t.standard), 20_000_000_000 + 1_000_000_000);
        assert_eq!(rate(t.fast), 20_000_000_000 + 2_000_000_000);
        assert!(rate(t.slow) <= rate(t.standard));
        assert!(rate(t.standard) <= rate(t.fast));
        match t.standard {
            FeeQuote::Eip1559 {
                max_fee_per_gas,
                max_priority_fee_per_gas,
            } => {
                assert!(max_priority_fee_per_gas <= max_fee_per_gas);
            }
            _ => panic!("expected EIP-1559 quote"),
        }
        // Out-of-order priorities are clamped to keep the tiers ordered.
        let clamped = eip1559_fee_tiers(1_000, 9_000, 5_000, 100);
        assert!(rate(clamped.slow) <= rate(clamped.standard));
        assert!(rate(clamped.standard) <= rate(clamped.fast));
    }

    #[test]
    fn legacy_fee_tiers_are_monotonic_and_nonzero() {
        let t = legacy_fee_tiers(1_000_000_000);
        assert_eq!(
            t.slow,
            FeeQuote::Legacy {
                gas_price: 1_000_000_000
            }
        );
        assert_eq!(
            t.standard,
            FeeQuote::Legacy {
                gas_price: 1_100_000_000
            }
        );
        assert_eq!(
            t.fast,
            FeeQuote::Legacy {
                gas_price: 1_250_000_000
            }
        );
        for g in [1u128, 3, 9, 10, 100] {
            let t = legacy_fee_tiers(g);
            let p = |q: FeeQuote| q.max_fee_per_gas();
            assert!(p(t.slow) <= p(t.standard));
            assert!(p(t.standard) <= p(t.fast));
        }
    }
}
