use std::str::FromStr;

use alloy::primitives::{Address, U256};

use crate::config::{ChainlistCache, MAX_CUSTOM_TOKENS_PER_CHAIN};
use crate::error::{Result, WalletError};
use crate::evm::chainlist::{self, ProbedRpc};
use crate::evm::rpc::{EvmRpc, FeeTiers};
use crate::evm::tokens::{
    encode_transfer, format_units, parse_contract_address, parse_units, sanitize_token_text,
    tokens_for_chain, TokenInfo,
};
use crate::evm::tx::{gas_with_buffer, sign_transaction, FeeQuote};
use crate::evm::EvmChain;
use crate::history::{evm_net_key, ChainKind, SendRecord, TxStatus};
use crate::i18n::{t, tf};
use crate::service::{Task, WalletService};

const CHAINLIST_TTL_SECS: u64 = 24 * 3600;
const MAX_CHAINLIST_PROBES: usize = 10;
/// Upper bound on concurrent token `balanceOf` calls per asset refresh, so a
/// long custom-token list cannot flood a public RPC in one burst.
const MAX_ASSET_REFRESH_CONCURRENCY: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetKind {
    Native,
    Erc20 { address: String },
}

#[derive(Clone, Debug)]
pub struct AssetBalanceDto {
    pub asset: AssetKind,
    pub symbol: String,
    pub decimals: u8,
    pub balance_raw: String,
    pub balance: String,
    pub builtin: bool,
    pub error: Option<String>,
}

/// Selectable EVM fee tier (unit price per gas).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvmFeeTier {
    Slow,
    Standard,
    Fast,
}

impl EvmFeeTier {
    pub fn label(self) -> &'static str {
        match self {
            Self::Slow => "慢",
            Self::Standard => "标准",
            Self::Fast => "快",
        }
    }
}

#[derive(Clone, Debug)]
pub struct EvmFeeTierDto {
    pub tier: EvmFeeTier,
    pub label: String,
    pub fee_mode: String,
    pub max_fee_per_gas_wei: String,
    pub max_priority_fee_per_gas_wei: String,
}

#[derive(Clone, Debug)]
pub struct EvmFeesDto {
    pub chain: EvmChain,
    /// Always ordered: slow, standard, fast.
    pub tiers: Vec<EvmFeeTierDto>,
}

fn fee_tier_dto(tier: EvmFeeTier, fee: &FeeQuote) -> EvmFeeTierDto {
    let priority = match fee {
        FeeQuote::Eip1559 {
            max_priority_fee_per_gas,
            ..
        } => *max_priority_fee_per_gas,
        FeeQuote::Legacy { .. } => 0,
    };
    EvmFeeTierDto {
        tier,
        label: tier.label().to_string(),
        fee_mode: fee_mode_label(fee).to_string(),
        max_fee_per_gas_wei: fee.max_fee_per_gas().to_string(),
        max_priority_fee_per_gas_wei: priority.to_string(),
    }
}

fn select_fee_tier(tiers: &FeeTiers, tier: EvmFeeTier) -> FeeQuote {
    match tier {
        EvmFeeTier::Slow => tiers.slow,
        EvmFeeTier::Standard => tiers.standard,
        EvmFeeTier::Fast => tiers.fast,
    }
}

#[derive(Clone, Debug)]
pub struct EvmAssetsDto {
    pub chain: EvmChain,
    pub address: String,
    pub rpc_url: String,
    pub assets: Vec<AssetBalanceDto>,
    pub faucets: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct RpcInfoDto {
    pub chain: EvmChain,
    pub current_url: Option<String>,
    pub custom_override: Option<String>,
    pub candidates: Vec<String>,
    pub faucets: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct EvmDraft {
    pub chain: EvmChain,
    pub asset: AssetKind,
    pub symbol: String,
    pub decimals: u8,
    pub to: String,
    pub amount_raw: String,
    pub amount: String,
    pub gas_limit: u64,
    pub fee_mode: String,
    pub max_fee_per_gas_wei: String,
    pub max_total_fee_wei: String,
    pub rpc_url: String,
    pub(crate) recipient: Address,
    pub(crate) token_address: Option<Address>,
    pub(crate) amount_units: U256,
    pub(crate) fee: FeeQuote,
    pub(crate) max_total_fee: U256,
}

#[derive(Clone, Debug)]
pub struct EvmSendResult {
    pub txid: String,
    pub explorer_url: String,
    pub nonce: u64,
    pub gas_limit: u64,
    pub max_fee_wei: String,
}

/// A fully signed EVM transaction ready to broadcast.
///
/// Retaining the signed payload lets the caller retry a failed broadcast with
/// the exact same nonce/txid, so a retry can never produce a second transfer.
#[derive(Clone, Debug)]
pub struct EvmPrepared {
    pub chain: EvmChain,
    pub txid: String,
    pub raw: Vec<u8>,
    pub nonce: u64,
    pub gas_limit: u64,
    pub max_total_fee_wei: String,
    pub rpc_url: String,
    pub symbol: String,
    pub decimals: u8,
    pub amount_raw: String,
    pub to: String,
}

fn fee_mode_label(fee: &FeeQuote) -> &'static str {
    match fee {
        FeeQuote::Eip1559 { .. } => "EIP-1559",
        FeeQuote::Legacy { .. } => "Legacy",
    }
}

impl WalletService {
    fn chainlist_is_stale(&self) -> bool {
        let s = self.inner.settings.lock();
        match &s.chainlist_cache {
            Some(c) => crate::storage::now_unix().saturating_sub(c.fetched_at) > CHAINLIST_TTL_SECS,
            None => true,
        }
    }

    async fn refresh_chainlist_cache(&self) -> Result<()> {
        let data = chainlist::fetch_chainlist(&self.inner.http, &EvmChain::all_chain_ids()).await?;
        {
            let mut s = self.inner.settings.lock();
            s.chainlist_cache = Some(ChainlistCache {
                fetched_at: crate::storage::now_unix(),
                data,
            });
        }
        self.persist_settings_serialized().await
    }

    async fn ensure_chainlist(&self) {
        if self.chainlist_is_stale() {
            // Best-effort: failures fall back to cached data / hardcoded RPCs.
            if let Err(e) = self.refresh_chainlist_cache().await {
                eprintln!("{}", tf("刷新 chainlist 缓存失败：{}", &[&e.to_string()]));
            }
        }
    }

    /// Probe a bounded candidate list for a chain and rank reachable endpoints by latency.
    async fn rank_candidates(&self, chain: EvmChain) -> Result<Vec<ProbedRpc>> {
        self.ensure_chainlist().await;
        let candidates: Vec<String> = {
            let s = self.inner.settings.lock();
            let cl: Vec<String> = s
                .chainlist_cache
                .as_ref()
                .and_then(|c| c.data.rpcs.get(&chain.chain_id()))
                .cloned()
                .unwrap_or_default();
            let mut list: Vec<String> = Vec::new();
            for u in cl.iter().take(MAX_CHAINLIST_PROBES) {
                if !list.contains(u) {
                    list.push(u.clone());
                }
            }
            for u in chain.fallback_rpcs() {
                if list.len() >= MAX_CHAINLIST_PROBES + 2 {
                    break;
                }
                if !list.contains(&u.to_string()) {
                    list.push(u.to_string());
                }
            }
            list
        };
        Ok(chainlist::rank_rpcs(&self.inner.http, &candidates, chain.chain_id()).await)
    }

    /// Resolve a working, chain-verified RPC endpoint for `chain`, probing on demand.
    pub(crate) async fn resolve_evm_rpc(&self, chain: EvmChain) -> Result<EvmRpc> {
        let custom = self.inner.settings.lock().custom_rpc.get(&chain).cloned();
        if let Some(url) = custom {
            let rpc = EvmRpc::new(chain, &url)?;
            rpc.verify_chain_id().await.map_err(|e| {
                WalletError::Network(tf(
                    "自定义 RPC 不可用：{}。请在设置中更换或恢复自动选择",
                    &[&e.to_string()],
                ))
            })?;
            return Ok(rpc);
        }

        let selected = self.inner.settings.lock().selected_rpc.get(&chain).cloned();
        if let Some(url) = selected {
            if let Ok(rpc) = EvmRpc::new(chain, &url) {
                if rpc.verify_chain_id().await.is_ok() {
                    return Ok(rpc);
                }
            }
        }

        let ranked = self.rank_candidates(chain).await?;
        let best = ranked.into_iter().next().ok_or_else(|| {
            WalletError::Unavailable(tf(
                "{}：没有可用的 RPC 节点，请检查网络或在设置中手动填写 RPC",
                &[t(chain.short_label())],
            ))
        })?;
        {
            let mut s = self.inner.settings.lock();
            s.selected_rpc.insert(chain, best.url.clone());
        }
        self.persist_settings_logged().await;
        let rpc = EvmRpc::new(chain, &best.url)?;
        rpc.verify_chain_id().await?;
        Ok(rpc)
    }

    /// Faucet links for `chain` (cheap settings snapshot for rendering).
    pub fn evm_faucets(&self, chain: EvmChain) -> Vec<String> {
        self.inner.settings.lock().faucets_for(chain)
    }

    /// Sync snapshot of RPC selection for the settings / EVM panels.
    pub fn evm_rpc_info(&self, chain: EvmChain) -> RpcInfoDto {
        let s = self.inner.settings.lock();
        RpcInfoDto {
            chain,
            current_url: s.rpc_for(chain),
            custom_override: s.custom_rpc.get(&chain).cloned(),
            candidates: s.rpc_candidates(chain),
            faucets: s.faucets_for(chain),
        }
    }

    /// Force-refresh chainlist.org, re-probe, and select the fastest endpoint.
    pub fn evm_reprobe(&self, chain: EvmChain) -> Task<Vec<ProbedRpc>> {
        let svc = self.clone();
        self.spawn_task(async move {
            svc.refresh_chainlist_cache().await?;
            let ranked = svc.rank_candidates(chain).await?;
            if ranked.is_empty() {
                return Err(WalletError::Unavailable(tf(
                    "{}：所有候选 RPC 均不可用",
                    &[t(chain.short_label())],
                )));
            }
            {
                let mut s = svc.inner.settings.lock();
                s.selected_rpc.insert(chain, ranked[0].url.clone());
            }
            svc.persist_settings_logged().await;
            Ok(ranked)
        })
    }

    /// Verify and save a user-specified RPC URL for `chain`.
    pub fn evm_set_custom_rpc(&self, chain: EvmChain, url: String) -> Task<()> {
        let svc = self.clone();
        self.spawn_task(async move {
            let trimmed = url.trim().to_string();
            let rpc = EvmRpc::new(chain, &trimmed)?;
            rpc.verify_chain_id().await?;
            {
                let mut s = svc.inner.settings.lock();
                s.custom_rpc.insert(chain, trimmed);
            }
            svc.persist_settings_serialized().await
        })
    }

    pub fn evm_clear_custom_rpc(&self, chain: EvmChain) {
        {
            let mut s = self.inner.settings.lock();
            s.custom_rpc.remove(&chain);
        }
        self.schedule_persist_settings();
    }

    /// Refresh native + token balances for the wallet's EVM address on `chain`.
    pub fn evm_refresh_assets(&self, chain: EvmChain) -> Task<EvmAssetsDto> {
        let svc = self.clone();
        self.spawn_task(async move {
            let (_, address_str) = svc.evm_secret_snapshot()?;
            let owner = Address::from_str(&address_str)
                .map_err(|_| WalletError::InvalidData(t("EVM 地址无效").into()))?;
            let rpc = svc.resolve_evm_rpc(chain).await?;
            let tokens = {
                let custom = svc.inner.settings.lock().custom_tokens.clone();
                tokens_for_chain(chain, &custom)
            };

            // Query the native balance and all token balances concurrently, with
            // token calls bounded in chunks so a long token list cannot flood the RPC.
            let fetch_tokens = async {
                let mut results = Vec::with_capacity(tokens.len());
                for chunk in tokens.chunks(MAX_ASSET_REFRESH_CONCURRENCY) {
                    let chunk_results = futures::future::join_all(chunk.iter().map(|t| {
                        let rpc = rpc.clone();
                        let token = t.clone();
                        async move {
                            let addr = token.address_parsed()?;
                            rpc.erc20_balance(addr, owner).await
                        }
                    }));
                    results.extend(chunk_results.await);
                }
                results
            };
            let (native_res, results) = futures::join!(rpc.native_balance(owner), fetch_tokens);
            let native = native_res?;

            let mut assets = vec![AssetBalanceDto {
                asset: AssetKind::Native,
                symbol: chain.native_symbol().to_string(),
                decimals: chain.native_decimals(),
                balance_raw: native.to_string(),
                balance: format_units(native, chain.native_decimals()),
                builtin: true,
                error: None,
            }];

            for (token, res) in tokens.iter().zip(results) {
                match res {
                    Ok(bal) => assets.push(AssetBalanceDto {
                        asset: AssetKind::Erc20 {
                            address: token.address.clone(),
                        },
                        symbol: token.symbol.clone(),
                        decimals: token.decimals,
                        balance_raw: bal.to_string(),
                        balance: format_units(bal, token.decimals),
                        builtin: token.builtin,
                        error: None,
                    }),
                    Err(e) => assets.push(AssetBalanceDto {
                        asset: AssetKind::Erc20 {
                            address: token.address.clone(),
                        },
                        symbol: token.symbol.clone(),
                        decimals: token.decimals,
                        balance_raw: "0".into(),
                        balance: "--".into(),
                        builtin: token.builtin,
                        error: Some(e.to_string()),
                    }),
                }
            }

            let faucets = svc.evm_faucets(chain);
            Ok(EvmAssetsDto {
                chain,
                address: address_str,
                rpc_url: rpc.url().to_string(),
                assets,
                faucets,
            })
        })
    }

    /// Read `decimals()` / `symbol()` from a contract and add it as a custom ERC-20.
    /// If `symbol()` is non-standard, `symbol_override` is used when provided.
    pub fn evm_add_custom_token(
        &self,
        chain: EvmChain,
        address: String,
        symbol_override: Option<String>,
    ) -> Task<TokenInfo> {
        let svc = self.clone();
        self.spawn_task(async move {
            let checksummed = parse_contract_address(&address)?;
            {
                let s = svc.inner.settings.lock();
                let custom = s.custom_tokens.clone();
                let exists = tokens_for_chain(chain, &custom)
                    .iter()
                    .any(|t| t.address.eq_ignore_ascii_case(&checksummed));
                if exists {
                    return Err(WalletError::InvalidData(
                        t("该代币已在当前网络列表中").into(),
                    ));
                }
                if s.custom_token_count(chain) >= MAX_CUSTOM_TOKENS_PER_CHAIN {
                    return Err(WalletError::InvalidData(tf(
                        "自定义代币数量已达上限（每个网络最多 {} 个）",
                        &[&MAX_CUSTOM_TOKENS_PER_CHAIN.to_string()],
                    )));
                }
            }
            let token_addr = Address::from_str(&checksummed)
                .map_err(|_| WalletError::InvalidAddress(t("合约地址无效").into()))?;
            let rpc = svc.resolve_evm_rpc(chain).await?;
            let meta = rpc.fetch_token_metadata(token_addr).await?;
            let symbol = match meta.symbol {
                Some(s) => s,
                None => symbol_override
                    .as_deref()
                    .and_then(|s| sanitize_token_text(s, 16))
                    .ok_or_else(|| {
                        WalletError::InvalidData(
                            t("无法读取代币 symbol()，请手动填写代币符号后重试").into(),
                        )
                    })?,
            };
            let info = TokenInfo {
                chain,
                address: checksummed,
                symbol,
                decimals: meta.decimals,
                builtin: false,
            };
            {
                let mut s = svc.inner.settings.lock();
                if s.custom_token_count(chain) >= MAX_CUSTOM_TOKENS_PER_CHAIN {
                    return Err(WalletError::InvalidData(tf(
                        "自定义代币数量已达上限（每个网络最多 {} 个）",
                        &[&MAX_CUSTOM_TOKENS_PER_CHAIN.to_string()],
                    )));
                }
                if !s.add_custom_token(info.clone()) {
                    return Err(WalletError::InvalidData(
                        t("该代币已在当前网络列表中").into(),
                    ));
                }
            }
            svc.persist_settings_serialized().await?;
            Ok(info)
        })
    }

    pub fn evm_remove_custom_token(&self, chain: EvmChain, address: &str) -> bool {
        let removed = {
            let mut s = self.inner.settings.lock();
            s.remove_custom_token(chain, address)
        };
        if removed {
            self.schedule_persist_settings();
        }
        removed
    }

    fn resolve_asset(
        &self,
        chain: EvmChain,
        asset: &AssetKind,
    ) -> Result<(String, u8, Option<Address>)> {
        match asset {
            AssetKind::Native => Ok((
                chain.native_symbol().to_string(),
                chain.native_decimals(),
                None,
            )),
            AssetKind::Erc20 { address } => {
                let addr = Address::from_str(address.trim())
                    .map_err(|_| WalletError::InvalidAddress(t("代币合约地址无效").into()))?;
                let custom = self.inner.settings.lock().custom_tokens.clone();
                let tokens = tokens_for_chain(chain, &custom);
                let token = tokens
                    .iter()
                    .find(|t| t.address.eq_ignore_ascii_case(&addr.to_checksum(None)))
                    .ok_or_else(|| {
                        WalletError::InvalidData(t("未知代币，请先刷新代币列表").into())
                    })?;
                Ok((token.symbol.clone(), token.decimals, Some(addr)))
            }
        }
    }

    /// Three fee tiers (unit price per gas) for `chain`, derived from its RPC:
    /// `eth_feeHistory` reward percentiles on EIP-1559 chains, or `eth_gasPrice`
    /// based tiers on legacy chains such as BSC.
    pub fn evm_fees(&self, chain: EvmChain) -> Task<EvmFeesDto> {
        let svc = self.clone();
        self.spawn_task(async move {
            let rpc = svc.resolve_evm_rpc(chain).await?;
            let tiers = rpc.fee_tiers().await?;
            Ok(EvmFeesDto {
                chain,
                tiers: vec![
                    fee_tier_dto(EvmFeeTier::Slow, &tiers.slow),
                    fee_tier_dto(EvmFeeTier::Standard, &tiers.standard),
                    fee_tier_dto(EvmFeeTier::Fast, &tiers.fast),
                ],
            })
        })
    }

    /// Validate recipient, amount, balances, gas and fees; returns everything needed
    /// for the confirmation dialog.
    pub fn evm_preview_send(
        &self,
        chain: EvmChain,
        asset: AssetKind,
        to: String,
        amount_input: String,
        fee_tier: EvmFeeTier,
    ) -> Task<EvmDraft> {
        let svc = self.clone();
        self.spawn_task(async move {
            let (_, address_str) = svc.evm_secret_snapshot()?;
            let from = Address::from_str(&address_str)
                .map_err(|_| WalletError::InvalidData(t("EVM 地址无效").into()))?;
            let recipient = Address::from_str(to.trim())
                .map_err(|_| WalletError::InvalidAddress(t("收款地址格式无效").into()))?;
            if recipient == Address::ZERO {
                return Err(WalletError::InvalidAddress(t("不能向零地址转账").into()));
            }
            let (symbol, decimals, token_addr) = svc.resolve_asset(chain, &asset)?;
            let amount_units = parse_units(&amount_input, decimals)?;
            if amount_units == U256::ZERO {
                return Err(WalletError::InvalidAmount(t("金额必须大于 0").into()));
            }

            let rpc = svc.resolve_evm_rpc(chain).await?;
            let native_balance = rpc.native_balance(from).await?;

            let (tx_to, value, data) = if let Some(token) = token_addr {
                let token_balance = rpc.erc20_balance(token, from).await?;
                if token_balance < amount_units {
                    return Err(WalletError::InsufficientFunds(tf(
                        "{} 余额不足（可用 {}）",
                        &[&symbol, &format_units(token_balance, decimals)],
                    )));
                }
                (token, U256::ZERO, encode_transfer(recipient, amount_units))
            } else {
                (recipient, amount_units, Vec::new())
            };

            let estimate = rpc.estimate_gas(from, tx_to, value, data).await?;
            let gas_limit = gas_with_buffer(estimate);
            let tiers = rpc.fee_tiers().await?;
            let fee = select_fee_tier(&tiers, fee_tier);
            let max_total_fee = fee.max_total_fee(gas_limit);
            let need_native = value.saturating_add(max_total_fee);
            if native_balance < need_native {
                return Err(WalletError::InsufficientFunds(tf(
                    "{} 余额不足以支付金额和手续费上限（需要约 {} {}，可用 {} {}）",
                    &[
                        chain.native_symbol(),
                        &format_units(need_native, chain.native_decimals()),
                        chain.native_symbol(),
                        &format_units(native_balance, chain.native_decimals()),
                        chain.native_symbol(),
                    ],
                )));
            }

            Ok(EvmDraft {
                chain,
                asset,
                symbol,
                decimals,
                to: recipient.to_checksum(None),
                amount_raw: amount_units.to_string(),
                amount: format_units(amount_units, decimals),
                gas_limit,
                fee_mode: fee_mode_label(&fee).to_string(),
                max_fee_per_gas_wei: fee.max_fee_per_gas().to_string(),
                max_total_fee_wei: max_total_fee.to_string(),
                rpc_url: rpc.url().to_string(),
                recipient,
                token_address: token_addr,
                amount_units,
                fee,
                max_total_fee,
            })
        })
    }

    /// Compute the maximum sendable amount for the "Max" button.
    /// Native coin reserves gas at the current fee caps; ERC-20 returns the token balance.
    pub fn evm_max_amount(
        &self,
        chain: EvmChain,
        asset: AssetKind,
        fee_tier: EvmFeeTier,
    ) -> Task<String> {
        let svc = self.clone();
        self.spawn_task(async move {
            let (_, address_str) = svc.evm_secret_snapshot()?;
            let owner = Address::from_str(&address_str)
                .map_err(|_| WalletError::InvalidData(t("EVM 地址无效").into()))?;
            let (_, decimals, token_addr) = svc.resolve_asset(chain, &asset)?;
            let rpc = svc.resolve_evm_rpc(chain).await?;
            if let Some(token) = token_addr {
                let bal = rpc.erc20_balance(token, owner).await?;
                return Ok(format_units(bal, decimals));
            }
            let balance = rpc.native_balance(owner).await?;
            let tiers = rpc.fee_tiers().await?;
            let fee = select_fee_tier(&tiers, fee_tier);
            // A plain native transfer uses 21,000 gas; reserve the buffered limit at max fee.
            let reserve = fee.max_total_fee(gas_with_buffer(21_000));
            let max = balance.saturating_sub(reserve);
            Ok(format_units(max, decimals))
        })
    }

    /// Resolve the pending nonce and sign the transaction locally (no network write).
    /// Sends are serialized so two transactions never race for the same nonce.
    pub fn evm_prepare_send(&self, draft: EvmDraft) -> Task<EvmPrepared> {
        let svc = self.clone();
        self.spawn_task(async move {
            // Serialize sends per wallet; guard is dropped when this scope ends.
            let _send_guard = svc.inner.evm_send_lock.lock().await;
            svc.evm_prepare_inner(draft).await
        })
    }

    async fn evm_prepare_inner(&self, draft: EvmDraft) -> Result<EvmPrepared> {
        let (secret, address_str) = self.evm_secret_snapshot()?;
        let from = Address::from_str(&address_str)
            .map_err(|_| WalletError::InvalidData(t("EVM 地址无效").into()))?;

        let rpc = EvmRpc::new(draft.chain, &draft.rpc_url)?;
        rpc.verify_chain_id().await?;
        let nonce = rpc.nonce_pending(from).await?;

        let (tx_to, value, input) = match draft.token_address {
            Some(token) => (
                token,
                U256::ZERO,
                encode_transfer(draft.recipient, draft.amount_units),
            ),
            None => (draft.recipient, draft.amount_units, Vec::new()),
        };

        let raw = sign_transaction(
            &secret,
            draft.chain.chain_id(),
            nonce,
            draft.gas_limit,
            draft.fee,
            tx_to,
            value,
            input,
        )?;

        Ok(EvmPrepared {
            chain: draft.chain,
            txid: raw.txid,
            raw: raw.raw,
            nonce,
            gas_limit: draft.gas_limit,
            max_total_fee_wei: draft.max_total_fee.to_string(),
            rpc_url: draft.rpc_url,
            symbol: draft.symbol,
            decimals: draft.decimals,
            amount_raw: draft.amount_raw,
            to: draft.to,
        })
    }

    /// Broadcast a prepared transaction and record it as pending.
    ///
    /// Idempotent: retrying with the same `EvmPrepared` resends identical bytes.
    /// If broadcasting errors (timeout, node hiccup), the RPC is asked whether the
    /// txid is already known; if so the send is treated as successful.
    ///
    /// This does not take `evm_send_lock`: callers that invoke prepare and
    /// broadcast as two separate tasks must themselves guarantee only one send
    /// is in flight at a time (the UI's send dialog enforces this).
    pub fn evm_broadcast(&self, prepared: EvmPrepared) -> Task<EvmSendResult> {
        let svc = self.clone();
        self.spawn_task(async move { svc.evm_broadcast_inner(prepared).await })
    }

    async fn evm_broadcast_inner(&self, prepared: EvmPrepared) -> Result<EvmSendResult> {
        let rpc = EvmRpc::new(prepared.chain, &prepared.rpc_url)?;
        rpc.verify_chain_id().await?;
        if let Err(e) = rpc.send_raw_transaction(&prepared.raw).await {
            if !rpc.transaction_exists(&prepared.txid).await {
                return Err(e);
            }
        }
        let txid = prepared.txid;

        let record = SendRecord {
            id: String::new(),
            chain_kind: ChainKind::Evm,
            network: evm_net_key(prepared.chain).to_string(),
            asset: prepared.symbol,
            decimals: prepared.decimals,
            amount: prepared.amount_raw,
            to: prepared.to,
            txid: txid.clone(),
            // Upper bound until the receipt tells us the actual fee.
            fee: prepared.max_total_fee_wei.clone(),
            created_at: 0,
            status: TxStatus::Pending,
            confirmations: 0,
            error: None,
            nonce: Some(prepared.nonce),
        };
        self.inner.history.lock().add(record);
        self.persist_history_serialized().await;

        Ok(EvmSendResult {
            explorer_url: prepared.chain.explorer_tx_url(&txid),
            txid,
            nonce: prepared.nonce,
            gas_limit: prepared.gas_limit,
            max_fee_wei: prepared.max_total_fee_wei,
        })
    }

    /// Convenience wrapper: prepare + broadcast (no retry reuse). The UI uses
    /// `evm_prepare_send` / `evm_broadcast` separately so retries resend the same tx.
    pub fn evm_send(&self, draft: EvmDraft) -> Task<EvmSendResult> {
        let svc = self.clone();
        self.spawn_task(async move {
            // Hold the send lock across prepare AND broadcast so two concurrent
            // sends can never resolve the same pending nonce.
            let _send_guard = svc.inner.evm_send_lock.lock().await;
            let prepared = svc.evm_prepare_inner(draft).await?;
            svc.evm_broadcast_inner(prepared).await
        })
    }
}
