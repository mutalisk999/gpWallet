//! Solana service: RPC resolution, asset balances, SPL token import and
//! SOL / SPL transfers (preview → sign → broadcast).

use crate::config::MAX_CUSTOM_TOKENS_PER_CHAIN;
use crate::error::{Result, WalletError};
use crate::evm::chainlist::ProbedRpc;
use crate::history::{sol_net_key, ChainKind, SendRecord, TxStatus};
use crate::i18n::{t, tf};
use crate::service::{Task, WalletService};
use crate::solana::amount::{format_amount, parse_amount, sanitize_symbol};
use crate::solana::network::SolNetwork;
use crate::solana::pubkey::{associated_token_address, parse_pubkey, pubkey_to_string, Pubkey};
use crate::solana::rpc::{rank_sol_rpcs, SolFeeQuote, SolFeeTiers, SolRpc};
use crate::solana::tokens::{parse_mint_address, tokens_for_network, SolTokenInfo};
use crate::solana::tx::{
    create_ata_idempotent, set_compute_unit_limit, set_compute_unit_price, sign_transaction,
    spl_transfer, system_transfer, ATA_RENT_LAMPORTS, DEFAULT_CU_LIMIT,
};

/// Upper bound on concurrent SPL balance reads per asset refresh, so a long
/// custom-token list cannot flood a public RPC in one burst.
const MAX_ASSET_REFRESH_CONCURRENCY: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SolAssetKind {
    Native,
    Spl { mint: String },
}

#[derive(Clone, Debug)]
pub struct SolAssetBalanceDto {
    pub asset: SolAssetKind,
    pub symbol: String,
    pub decimals: u8,
    pub balance_raw: String,
    pub balance: String,
    pub builtin: bool,
    pub error: Option<String>,
}

/// Selectable Solana fee tier (priority fee price per compute unit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SolFeeTier {
    Slow,
    Standard,
    Fast,
}

#[derive(Clone, Debug)]
pub struct SolFeeTierDto {
    pub price_micro_lamports_per_cu: String,
    pub max_fee_lamports: String,
}

#[derive(Clone, Debug)]
pub struct SolFeesDto {
    pub network: SolNetwork,
    /// Always ordered: slow, standard, fast.
    pub tiers: Vec<SolFeeTierDto>,
}

fn sol_fee_tier_dto(fee: SolFeeQuote) -> SolFeeTierDto {
    SolFeeTierDto {
        price_micro_lamports_per_cu: fee.price_micro_lamports_per_cu.to_string(),
        max_fee_lamports: fee.max_fee_lamports.to_string(),
    }
}

fn select_sol_fee_tier(tiers: &SolFeeTiers, tier: SolFeeTier) -> SolFeeQuote {
    match tier {
        SolFeeTier::Slow => tiers.slow,
        SolFeeTier::Standard => tiers.standard,
        SolFeeTier::Fast => tiers.fast,
    }
}

#[derive(Clone, Debug)]
pub struct SolAssetsDto {
    pub network: SolNetwork,
    pub address: String,
    pub rpc_url: String,
    pub assets: Vec<SolAssetBalanceDto>,
}

#[derive(Clone, Debug)]
pub struct SolRpcInfoDto {
    pub network: SolNetwork,
    pub current_url: Option<String>,
    pub custom_override: Option<String>,
    pub candidates: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct SolDraft {
    pub network: SolNetwork,
    pub asset: SolAssetKind,
    pub symbol: String,
    pub decimals: u8,
    pub to: String,
    pub amount_raw: String,
    pub amount: String,
    pub fee_tier: SolFeeTier,
    pub priority_price: String,
    pub max_fee_lamports: String,
    /// True when the recipient's associated token account must be created.
    pub needs_ata: bool,
    pub rpc_url: String,
    pub(crate) recipient: Pubkey,
    pub(crate) mint: Option<Pubkey>,
    pub(crate) token_program: Option<Pubkey>,
    pub(crate) amount_units: u64,
    pub(crate) fee: SolFeeQuote,
}

/// A fully signed Solana transaction ready to broadcast.
///
/// Retaining the signed bytes lets the caller retry a failed broadcast with the
/// exact same transaction (same signature), so a retry cannot pay twice.
#[derive(Clone, Debug)]
pub struct SolPrepared {
    pub network: SolNetwork,
    pub signature: String,
    pub raw: Vec<u8>,
    pub rpc_url: String,
    pub symbol: String,
    pub decimals: u8,
    pub amount_raw: String,
    pub to: String,
    pub max_fee_lamports: String,
    /// Priority-fee price in micro-lamports per compute unit.
    pub priority_price: String,
}

#[derive(Clone, Debug)]
pub struct SolSendResult {
    pub signature: String,
    pub explorer_url: String,
    pub max_fee_lamports: String,
    pub priority_price: String,
}

impl WalletService {
    /// Sync snapshot of Solana RPC selection for the settings / Solana panels.
    pub fn sol_rpc_info(&self, network: SolNetwork) -> SolRpcInfoDto {
        let s = self.inner.settings.lock();
        SolRpcInfoDto {
            network,
            current_url: s.sol_rpc_for(network),
            custom_override: s.custom_sol_rpc.get(&network).cloned(),
            candidates: s.sol_rpc_candidates(network),
        }
    }

    /// True when `url` already served the expected cluster for `network` this
    /// session, so polling can skip the `getGenesisHash` round trip.
    fn sol_rpc_verified(&self, network: SolNetwork, url: &str) -> bool {
        self.inner
            .sol_verified_rpcs
            .lock()
            .contains(&(network, url.to_string()))
    }

    fn mark_sol_rpc_verified(&self, network: SolNetwork, url: &str) {
        self.inner
            .sol_verified_rpcs
            .lock()
            .insert((network, url.to_string()));
    }

    /// Force re-probe of all candidate endpoints and select the fastest one.
    pub fn sol_reprobe(&self, network: SolNetwork) -> Task<Vec<ProbedRpc>> {
        let svc = self.clone();
        self.spawn_task(async move {
            let candidates: Vec<String> = {
                let s = svc.inner.settings.lock();
                s.sol_rpc_candidates(network)
            };
            let ranked = rank_sol_rpcs(&svc.inner.http, &candidates, network).await;
            if ranked.is_empty() {
                return Err(WalletError::Unavailable(tf(
                    "{}：所有候选 RPC 均不可用",
                    &[t(network.short_label())],
                )));
            }
            {
                let mut s = svc.inner.settings.lock();
                s.selected_sol_rpc.insert(network, ranked[0].url.clone());
            }
            // Ranking probes each endpoint's genesis hash, so the winner is
            // already verified for this session.
            svc.mark_sol_rpc_verified(network, &ranked[0].url);
            svc.persist_settings_logged().await;
            Ok(ranked)
        })
    }

    /// Verify and save a user-specified Solana RPC URL for `network`.
    pub fn sol_set_custom_rpc(&self, network: SolNetwork, url: String) -> Task<()> {
        let svc = self.clone();
        self.spawn_task(async move {
            let trimmed = url.trim().to_string();
            let rpc = SolRpc::new(network, &trimmed, svc.inner.http.clone())?;
            rpc.verify_genesis_hash().await?;
            svc.mark_sol_rpc_verified(network, &trimmed);
            {
                let mut s = svc.inner.settings.lock();
                s.custom_sol_rpc.insert(network, trimmed);
            }
            svc.persist_settings_serialized().await
        })
    }

    pub fn sol_clear_custom_rpc(&self, network: SolNetwork) {
        let removed = {
            let mut s = self.inner.settings.lock();
            s.custom_sol_rpc.remove(&network)
        };
        if let Some(url) = removed {
            // Forget the cached genesis check so the same URL is verified again
            // if the user re-adds it later.
            self.inner.sol_verified_rpcs.lock().remove(&(network, url));
        }
        self.schedule_persist_settings();
    }

    /// Resolve a working, genesis-verified RPC endpoint for `network`.
    ///
    /// Verification is cached per `(network, URL)` for the session: background
    /// refreshes run every few seconds and would otherwise pay a `getGenesisHash`
    /// round trip each time. Sends still verify explicitly before broadcasting.
    pub(crate) async fn resolve_sol_rpc(&self, network: SolNetwork) -> Result<SolRpc> {
        let custom = self
            .inner
            .settings
            .lock()
            .custom_sol_rpc
            .get(&network)
            .cloned();
        if let Some(url) = custom {
            let rpc = SolRpc::new(network, &url, self.inner.http.clone())?;
            if !self.sol_rpc_verified(network, &url) {
                rpc.verify_genesis_hash().await.map_err(|e| {
                    WalletError::Network(tf(
                        "自定义 RPC 不可用：{}。请在设置中更换或恢复自动选择",
                        &[&e.to_string()],
                    ))
                })?;
                self.mark_sol_rpc_verified(network, &url);
            }
            return Ok(rpc);
        }

        let selected = self
            .inner
            .settings
            .lock()
            .selected_sol_rpc
            .get(&network)
            .cloned();
        if let Some(url) = selected {
            if let Ok(rpc) = SolRpc::new(network, &url, self.inner.http.clone()) {
                if self.sol_rpc_verified(network, &url) || rpc.verify_genesis_hash().await.is_ok() {
                    self.mark_sol_rpc_verified(network, &url);
                    return Ok(rpc);
                }
            }
        }

        let candidates: Vec<String> = {
            let s = self.inner.settings.lock();
            s.sol_rpc_candidates(network)
        };
        let ranked = rank_sol_rpcs(&self.inner.http, &candidates, network).await;
        let best = ranked.into_iter().next().ok_or_else(|| {
            WalletError::Unavailable(tf(
                "{}：没有可用的 RPC 节点，请检查网络或在设置中手动填写 RPC",
                &[t(network.short_label())],
            ))
        })?;
        {
            let mut s = self.inner.settings.lock();
            s.selected_sol_rpc.insert(network, best.url.clone());
        }
        self.persist_settings_logged().await;
        // Ranking probed each endpoint's genesis hash, so the winner is already
        // verified for this session.
        self.mark_sol_rpc_verified(network, &best.url);
        SolRpc::new(network, &best.url, self.inner.http.clone())
    }

    /// Refresh the native SOL balance and every known SPL token balance.
    pub fn sol_refresh_assets(&self, network: SolNetwork) -> Task<SolAssetsDto> {
        let svc = self.clone();
        self.spawn_task(async move {
            let (_, address_str) = svc.sol_secret_snapshot()?;
            let owner = parse_pubkey(&address_str)
                .map_err(|_| WalletError::InvalidData(t("Solana 地址无效").into()))?;
            let rpc = svc.resolve_sol_rpc(network).await?;
            let tokens = {
                let custom = svc.inner.settings.lock().custom_sol_tokens.clone();
                tokens_for_network(network, &custom)
            };

            let fetch_tokens = async {
                let mut results = Vec::with_capacity(tokens.len());
                for chunk in tokens.chunks(MAX_ASSET_REFRESH_CONCURRENCY) {
                    let chunk_results = futures::future::join_all(chunk.iter().map(|token| {
                        let rpc = rpc.clone();
                        let token = token.clone();
                        async move {
                            let mint = token.mint_parsed()?;
                            let ata =
                                associated_token_address(&owner, &mint, &token.program_parsed());
                            rpc.token_balance(&ata).await
                        }
                    }));
                    results.extend(chunk_results.await);
                }
                results
            };
            let (native_res, results) = futures::join!(rpc.balance(&owner), fetch_tokens);
            let native = native_res?;

            let mut assets = vec![SolAssetBalanceDto {
                asset: SolAssetKind::Native,
                symbol: network.native_symbol().to_string(),
                decimals: network.native_decimals(),
                balance_raw: native.to_string(),
                balance: format_amount(native, network.native_decimals()),
                builtin: true,
                error: None,
            }];

            for (token, res) in tokens.iter().zip(results) {
                match res {
                    Ok(bal) => assets.push(SolAssetBalanceDto {
                        asset: SolAssetKind::Spl {
                            mint: token.mint.clone(),
                        },
                        symbol: token.symbol.clone(),
                        decimals: token.decimals,
                        balance_raw: bal.to_string(),
                        balance: format_amount(bal, token.decimals),
                        builtin: token.builtin,
                        error: None,
                    }),
                    Err(e) => assets.push(SolAssetBalanceDto {
                        asset: SolAssetKind::Spl {
                            mint: token.mint.clone(),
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

            Ok(SolAssetsDto {
                network,
                address: address_str,
                rpc_url: rpc.url().to_string(),
                assets,
            })
        })
    }

    /// Read mint metadata (decimals, token program, Metaplex symbol) and add the
    /// mint as a custom SPL token. `symbol_override` is used when the mint has no
    /// metadata or its symbol cannot be parsed.
    pub fn sol_add_custom_token(
        &self,
        network: SolNetwork,
        mint: String,
        symbol_override: Option<String>,
    ) -> Task<SolTokenInfo> {
        let svc = self.clone();
        self.spawn_task(async move {
            let canonical = parse_mint_address(&mint)?;
            {
                let s = svc.inner.settings.lock();
                let custom = s.custom_sol_tokens.clone();
                let exists = tokens_for_network(network, &custom)
                    .iter()
                    .any(|t| t.mint == canonical);
                if exists {
                    return Err(WalletError::InvalidData(
                        t("该代币已在当前网络列表中").into(),
                    ));
                }
                if s.custom_sol_token_count(network) >= MAX_CUSTOM_TOKENS_PER_CHAIN {
                    return Err(WalletError::InvalidData(tf(
                        "自定义代币数量已达上限（每个网络最多 {} 个）",
                        &[&MAX_CUSTOM_TOKENS_PER_CHAIN.to_string()],
                    )));
                }
            }
            let mint_pk = parse_pubkey(&canonical)?;
            let rpc = svc.resolve_sol_rpc(network).await?;
            let info = rpc.fetch_mint_info(&mint_pk).await?;
            let symbol = match info.symbol {
                Some(s) => s,
                None => symbol_override
                    .as_deref()
                    .and_then(sanitize_symbol)
                    .ok_or_else(|| {
                        WalletError::InvalidData(
                            t("无法读取代币符号，请手动填写代币符号后重试").into(),
                        )
                    })?,
            };
            let token = SolTokenInfo {
                network,
                mint: canonical,
                symbol,
                decimals: info.decimals,
                token_program: Some(info.token_program),
                builtin: false,
            };
            {
                let mut s = svc.inner.settings.lock();
                if s.custom_sol_token_count(network) >= MAX_CUSTOM_TOKENS_PER_CHAIN {
                    return Err(WalletError::InvalidData(tf(
                        "自定义代币数量已达上限（每个网络最多 {} 个）",
                        &[&MAX_CUSTOM_TOKENS_PER_CHAIN.to_string()],
                    )));
                }
                if !s.add_custom_sol_token(token.clone()) {
                    return Err(WalletError::InvalidData(
                        t("该代币已在当前网络列表中").into(),
                    ));
                }
            }
            svc.persist_settings_serialized().await?;
            Ok(token)
        })
    }

    pub fn sol_remove_custom_token(&self, network: SolNetwork, mint: &str) -> bool {
        let removed = {
            let mut s = self.inner.settings.lock();
            s.remove_custom_sol_token(network, mint)
        };
        if removed {
            self.schedule_persist_settings();
        }
        removed
    }

    fn resolve_sol_asset(
        &self,
        network: SolNetwork,
        asset: &SolAssetKind,
    ) -> Result<(String, u8, Option<(Pubkey, Pubkey)>)> {
        match asset {
            SolAssetKind::Native => Ok((
                network.native_symbol().to_string(),
                network.native_decimals(),
                None,
            )),
            SolAssetKind::Spl { mint } => {
                let mint_pk = parse_pubkey(mint)
                    .map_err(|_| WalletError::InvalidAddress(t("代币铸造地址无效").into()))?;
                let custom = self.inner.settings.lock().custom_sol_tokens.clone();
                let tokens = tokens_for_network(network, &custom);
                let token = tokens
                    .iter()
                    .find(|t| t.mint == mint.trim())
                    .ok_or_else(|| {
                        WalletError::InvalidData(t("未知代币，请先刷新代币列表").into())
                    })?;
                Ok((
                    token.symbol.clone(),
                    token.decimals,
                    Some((mint_pk, token.program_parsed())),
                ))
            }
        }
    }

    /// Three fee tiers (priority price per compute unit) for `network`.
    pub fn sol_fees(&self, network: SolNetwork) -> Task<SolFeesDto> {
        let svc = self.clone();
        self.spawn_task(async move {
            let (_, address_str) = svc.sol_secret_snapshot()?;
            let owner = parse_pubkey(&address_str)
                .map_err(|_| WalletError::InvalidData(t("Solana 地址无效").into()))?;
            let rpc = svc.resolve_sol_rpc(network).await?;
            let tiers = rpc.fee_tiers(&[owner]).await;
            Ok(SolFeesDto {
                network,
                tiers: vec![
                    sol_fee_tier_dto(tiers.slow),
                    sol_fee_tier_dto(tiers.standard),
                    sol_fee_tier_dto(tiers.fast),
                ],
            })
        })
    }

    /// Validate recipient, amount, balances and fees; returns everything needed
    /// for the confirmation dialog.
    pub fn sol_preview_send(
        &self,
        network: SolNetwork,
        asset: SolAssetKind,
        to: String,
        amount_input: String,
        fee_tier: SolFeeTier,
    ) -> Task<SolDraft> {
        let svc = self.clone();
        self.spawn_task(async move {
            let (_, address_str) = svc.sol_secret_snapshot()?;
            let from = parse_pubkey(&address_str)
                .map_err(|_| WalletError::InvalidData(t("Solana 地址无效").into()))?;
            let recipient = parse_pubkey(to.trim())
                .map_err(|_| WalletError::InvalidAddress(t("收款地址格式无效").into()))?;
            let (symbol, decimals, token_info) = svc.resolve_sol_asset(network, &asset)?;
            let amount_units = parse_amount(&amount_input, decimals)?;
            if amount_units == 0 {
                return Err(WalletError::InvalidAmount(t("金额必须大于 0").into()));
            }

            let rpc = svc.resolve_sol_rpc(network).await?;
            let native_balance = rpc.balance(&from).await?;

            let (mint, token_program, needs_ata) = match token_info {
                Some((mint, program)) => {
                    let source = associated_token_address(&from, &mint, &program);
                    let token_balance = rpc.token_balance(&source).await?;
                    if token_balance < amount_units {
                        return Err(WalletError::InsufficientFunds(tf(
                            "{} 余额不足（可用 {}）",
                            &[&symbol, &format_amount(token_balance, decimals)],
                        )));
                    }
                    let destination = associated_token_address(&recipient, &mint, &program);
                    let needs_ata = !rpc.account_exists(&destination).await?;
                    (Some(mint), Some(program), needs_ata)
                }
                None => (None, None, false),
            };

            let tiers = rpc.fee_tiers(&[from, recipient]).await;
            let fee = select_sol_fee_tier(&tiers, fee_tier);
            let mut need_native = fee.max_fee_lamports;
            if needs_ata {
                need_native = need_native.saturating_add(ATA_RENT_LAMPORTS);
            }
            if mint.is_none() {
                need_native = need_native.saturating_add(amount_units);
                if native_balance < need_native {
                    return Err(WalletError::InsufficientFunds(tf(
                        "{} 余额不足以支付金额和手续费上限（需要约 {} {}，可用 {} {}）",
                        &[
                            network.native_symbol(),
                            &format_amount(need_native, network.native_decimals()),
                            network.native_symbol(),
                            &format_amount(native_balance, network.native_decimals()),
                            network.native_symbol(),
                        ],
                    )));
                }
            } else if native_balance < need_native {
                return Err(WalletError::InsufficientFunds(tf(
                    "SOL 余额不足以支付手续费上限（需要约 {} SOL，可用 {} SOL）",
                    &[
                        &format_amount(need_native, network.native_decimals()),
                        &format_amount(native_balance, network.native_decimals()),
                    ],
                )));
            }

            Ok(SolDraft {
                network,
                asset,
                symbol,
                decimals,
                to: pubkey_to_string(&recipient),
                amount_raw: amount_units.to_string(),
                amount: format_amount(amount_units, decimals),
                fee_tier,
                priority_price: fee.price_micro_lamports_per_cu.to_string(),
                max_fee_lamports: fee.max_fee_lamports.to_string(),
                needs_ata,
                rpc_url: rpc.url().to_string(),
                recipient,
                mint,
                token_program,
                amount_units,
                fee,
            })
        })
    }

    /// Compute the maximum sendable amount for the "Max" button.
    pub fn sol_max_amount(
        &self,
        network: SolNetwork,
        asset: SolAssetKind,
        fee_tier: SolFeeTier,
    ) -> Task<String> {
        let svc = self.clone();
        self.spawn_task(async move {
            let (_, address_str) = svc.sol_secret_snapshot()?;
            let owner = parse_pubkey(&address_str)
                .map_err(|_| WalletError::InvalidData(t("Solana 地址无效").into()))?;
            let (_, decimals, token_info) = svc.resolve_sol_asset(network, &asset)?;
            let rpc = svc.resolve_sol_rpc(network).await?;
            if let Some((mint, program)) = token_info {
                let ata = associated_token_address(&owner, &mint, &program);
                let balance = rpc.token_balance(&ata).await?;
                return Ok(format_amount(balance, decimals));
            }
            let balance = rpc.balance(&owner).await?;
            let tiers = rpc.fee_tiers(&[owner]).await;
            let fee = select_sol_fee_tier(&tiers, fee_tier);
            let max = balance.saturating_sub(fee.max_fee_lamports);
            Ok(format_amount(max, decimals))
        })
    }

    /// Fetch the latest blockhash, build and sign the transaction locally.
    /// Sends are serialized so two transactions never race for the same blockhash.
    pub fn sol_prepare_send(&self, draft: SolDraft) -> Task<SolPrepared> {
        let svc = self.clone();
        self.spawn_task(async move {
            let _send_guard = svc.inner.sol_send_lock.lock().await;
            svc.sol_prepare_inner(draft).await
        })
    }

    async fn sol_prepare_inner(&self, draft: SolDraft) -> Result<SolPrepared> {
        let (secret, address_str) = self.sol_secret_snapshot()?;
        let from = parse_pubkey(&address_str)
            .map_err(|_| WalletError::InvalidData(t("Solana 地址无效").into()))?;

        let rpc = SolRpc::new(draft.network, &draft.rpc_url, self.inner.http.clone())?;
        rpc.verify_genesis_hash().await?;
        let blockhash = rpc.latest_blockhash().await?;

        let mut instructions = vec![
            set_compute_unit_limit(DEFAULT_CU_LIMIT),
            set_compute_unit_price(draft.fee.price_micro_lamports_per_cu),
        ];
        match (draft.mint, draft.token_program) {
            (Some(mint), Some(program)) => {
                let source = associated_token_address(&from, &mint, &program);
                let destination = associated_token_address(&draft.recipient, &mint, &program);
                if !rpc.account_exists(&destination).await? {
                    instructions.push(create_ata_idempotent(
                        from,
                        destination,
                        draft.recipient,
                        mint,
                        program,
                    ));
                }
                instructions.push(spl_transfer(
                    source,
                    destination,
                    from,
                    draft.amount_units,
                    program,
                ));
            }
            _ => instructions.push(system_transfer(from, draft.recipient, draft.amount_units)),
        }

        let signed = sign_transaction(from, &instructions, &blockhash, &secret)?;
        Ok(SolPrepared {
            network: draft.network,
            signature: signed.signature,
            raw: signed.raw,
            rpc_url: draft.rpc_url,
            symbol: draft.symbol,
            decimals: draft.decimals,
            amount_raw: draft.amount_raw,
            to: draft.to,
            max_fee_lamports: draft.max_fee_lamports,
            priority_price: draft.fee.price_micro_lamports_per_cu.to_string(),
        })
    }

    /// Broadcast a prepared transaction and record it as pending.
    ///
    /// Idempotent: retrying with the same `SolPrepared` resends identical bytes.
    /// If broadcasting errors, the cluster is asked whether the signature is
    /// already known; if so the send is treated as successful.
    pub fn sol_broadcast(&self, prepared: SolPrepared) -> Task<SolSendResult> {
        let svc = self.clone();
        self.spawn_task(async move { svc.sol_broadcast_inner(prepared).await })
    }

    async fn sol_broadcast_inner(&self, prepared: SolPrepared) -> Result<SolSendResult> {
        let rpc = SolRpc::new(prepared.network, &prepared.rpc_url, self.inner.http.clone())?;
        rpc.verify_genesis_hash().await?;
        if let Err(e) = rpc.send_transaction(&prepared.raw).await {
            let known = matches!(rpc.signature_status(&prepared.signature).await, Ok(Some(_)));
            if !known {
                return Err(e);
            }
        }
        let signature = prepared.signature;

        let record = SendRecord {
            id: String::new(),
            chain_kind: ChainKind::Solana,
            network: sol_net_key(prepared.network).to_string(),
            asset: prepared.symbol,
            decimals: prepared.decimals,
            amount: prepared.amount_raw,
            to: prepared.to,
            txid: signature.clone(),
            // Upper bound until the transaction status reports the real fee.
            fee: prepared.max_fee_lamports.clone(),
            created_at: 0,
            status: TxStatus::Pending,
            confirmations: 0,
            error: None,
            nonce: None,
        };
        self.inner.history.lock().add(record);
        self.persist_history_serialized().await;

        Ok(SolSendResult {
            explorer_url: prepared.network.explorer_tx_url(&signature),
            signature,
            max_fee_lamports: prepared.max_fee_lamports,
            priority_price: prepared.priority_price,
        })
    }
}
