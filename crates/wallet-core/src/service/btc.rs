use std::collections::HashMap;

use alloy::primitives::U256;
use bitcoin::consensus::encode::deserialize_hex;
use bitcoin::{ScriptBuf, Transaction};

use crate::btc::address::{parse_address, BtcNetwork};
use crate::btc::coin_select::{select_coins, Utxo};
use crate::btc::mempool::MempoolClient;
use crate::btc::psbt::{build_signed_tx, SpendInput, UnsignedSpend};
use crate::error::{Result, WalletError};
use crate::hd::{self, BtcAddressType, DerivedBtcAddress};
use crate::history::{btc_net_key, ChainKind, SendRecord, TxStatus};
use crate::service::{Task, WalletService};

#[derive(Clone, Debug)]
pub struct BtcAccountDto {
    pub kind: BtcAddressType,
    pub label: String,
    pub short_label: String,
    pub address: String,
    pub change_address: String,
}

#[derive(Clone, Debug)]
pub struct BtcAddressBalanceDto {
    pub kind: BtcAddressType,
    pub address: String,
    pub change_address: String,
    pub confirmed_sat: u64,
    pub pending_sat: u64,
    pub utxo_count: usize,
    pub pending_count: usize,
}

#[derive(Clone, Debug)]
pub struct BtcFeesDto {
    pub fastest: u64,
    pub half_hour: u64,
    pub hour: u64,
    pub economy: u64,
    pub minimum: u64,
}

/// Parameters of a BTC send preview; passed back to `btc_send` after confirmation.
/// The transaction is rebuilt from fresh UTXO data on send.
#[derive(Clone, Debug)]
pub struct BtcDraft {
    pub network: BtcNetwork,
    pub kind: BtcAddressType,
    pub to: String,
    pub amount_sat: u64,
    pub fee_rate: u64,
    pub fee_sat: u64,
    pub change_sat: u64,
    pub total_sat: u64,
    pub input_count: usize,
    pub vsize: u64,
}

#[derive(Clone, Debug)]
pub struct BtcSendResult {
    pub txid: String,
    pub fee_sat: u64,
    pub change_sat: u64,
    pub vsize: u64,
    pub explorer_url: String,
}

fn parse_btc_amount(input: &str) -> Result<u64> {
    let v = crate::evm::tokens::parse_units(input, 8)?;
    if v == U256::ZERO {
        return Err(WalletError::InvalidAmount("金额必须大于 0".into()));
    }
    v.try_into()
        .map_err(|_| WalletError::InvalidAmount("金额过大".into()))
}

fn derive_pair(
    seed: &[u8; 64],
    network: BtcNetwork,
    kind: BtcAddressType,
) -> Result<(DerivedBtcAddress, DerivedBtcAddress)> {
    let recv = hd::derive_btc_address(seed, network.network(), kind, false, 0)?;
    let change = hd::derive_btc_address(seed, network.network(), kind, true, 0)?;
    Ok((recv, change))
}

async fn fetch_utxos_for_kind(
    client: &MempoolClient,
    recv: &DerivedBtcAddress,
    change: &DerivedBtcAddress,
) -> Result<Vec<Utxo>> {
    let (recv_res, change_res) = futures::join!(
        client.address_utxos(&recv.address),
        client.address_utxos(&change.address)
    );
    let mut out = Vec::new();
    for u in recv_res? {
        out.push(Utxo {
            txid: u.txid,
            vout: u.vout,
            value: u.value,
            confirmed: u.status.confirmed,
            change: false,
        });
    }
    for u in change_res? {
        out.push(Utxo {
            txid: u.txid,
            vout: u.vout,
            value: u.value,
            confirmed: u.status.confirmed,
            change: true,
        });
    }
    Ok(out)
}

impl WalletService {
    /// Receive + change addresses for all four BTC address types (sync, local derivation).
    pub fn btc_accounts(&self, network: BtcNetwork) -> Result<Vec<BtcAccountDto>> {
        let seed = self.seed_snapshot()?;
        let mut out = Vec::with_capacity(4);
        for kind in BtcAddressType::ALL {
            let (recv, change) = derive_pair(&seed, network, kind)?;
            out.push(BtcAccountDto {
                kind,
                label: kind.label().to_string(),
                short_label: kind.short_label().to_string(),
                address: recv.address,
                change_address: change.address,
            });
        }
        Ok(out)
    }

    /// Fetch balances for all four address types (each = receive + change addresses).
    pub fn btc_balances(&self, network: BtcNetwork) -> Task<Vec<BtcAddressBalanceDto>> {
        let svc = self.clone();
        self.spawn_task(async move {
            let seed = svc.seed_snapshot()?;
            let client = MempoolClient::for_network(network);
            let mut pairs = Vec::with_capacity(4);
            for kind in BtcAddressType::ALL {
                pairs.push((kind, derive_pair(&seed, network, kind)?));
            }
            let mut out = Vec::with_capacity(4);
            for (kind, (recv, change)) in pairs {
                let utxos = fetch_utxos_for_kind(&client, &recv, &change).await?;
                let confirmed_sat: u64 =
                    utxos.iter().filter(|u| u.confirmed).map(|u| u.value).sum();
                let pending_sat: u64 = utxos.iter().filter(|u| !u.confirmed).map(|u| u.value).sum();
                let utxo_count = utxos.iter().filter(|u| u.confirmed).count();
                let pending_count = utxos.iter().filter(|u| !u.confirmed).count();
                out.push(BtcAddressBalanceDto {
                    kind,
                    address: recv.address,
                    change_address: change.address,
                    confirmed_sat,
                    pending_sat,
                    utxo_count,
                    pending_count,
                });
            }
            Ok(out)
        })
    }

    pub fn btc_fees(&self, network: BtcNetwork) -> Task<BtcFeesDto> {
        self.spawn_task(async move {
            let client = MempoolClient::for_network(network);
            let fees = client.recommended_fees().await?;
            Ok(BtcFeesDto {
                fastest: fees.fastest_fee,
                half_hour: fees.half_hour_fee,
                hour: fees.hour_fee,
                economy: fees.economy_fee,
                minimum: fees.minimum_fee,
            })
        })
    }

    /// Validate inputs and compute coin selection / fee without signing or broadcasting.
    pub fn btc_preview_send(
        &self,
        network: BtcNetwork,
        kind: BtcAddressType,
        to: String,
        amount_input: String,
        fee_rate: u64,
    ) -> Task<BtcDraft> {
        let svc = self.clone();
        self.spawn_task(async move {
            let seed = svc.seed_snapshot()?;
            if fee_rate == 0 || fee_rate > 100_000 {
                return Err(WalletError::InvalidAmount(
                    "费率必须在 1–100000 sat/vB 之间".into(),
                ));
            }
            let amount_sat = parse_btc_amount(&amount_input)?;
            let recipient = parse_address(&to, network)?;
            let (recv, change) = derive_pair(&seed, network, kind)?;
            let client = MempoolClient::for_network(network);
            let utxos = fetch_utxos_for_kind(&client, &recv, &change).await?;
            let change_script = ScriptBuf::from_bytes(change.script_pubkey.clone());
            let dust = change_script.minimal_non_dust().to_sat();
            let recipient_script = recipient.script_pubkey().to_bytes();
            let sel = select_coins(
                &utxos,
                kind,
                amount_sat,
                fee_rate,
                &recipient_script,
                &change.script_pubkey,
                dust,
            )?;
            Ok(BtcDraft {
                network,
                kind,
                to: recipient.to_string(),
                amount_sat,
                fee_rate,
                fee_sat: sel.fee,
                change_sat: sel.change,
                total_sat: amount_sat.saturating_add(sel.fee),
                input_count: sel.inputs.len(),
                vsize: sel.vsize,
            })
        })
    }

    /// Maximum sendable amount (decimal BTC string) for the "Max" button:
    /// all confirmed UTXOs of `kind` minus the fee of a no-change transaction.
    pub fn btc_max_amount(
        &self,
        network: BtcNetwork,
        kind: BtcAddressType,
        to: String,
        fee_rate: u64,
    ) -> Task<String> {
        let svc = self.clone();
        self.spawn_task(async move {
            let seed = svc.seed_snapshot()?;
            if fee_rate == 0 || fee_rate > 100_000 {
                return Err(WalletError::InvalidAmount(
                    "费率必须在 1–100000 sat/vB 之间".into(),
                ));
            }
            let recipient = parse_address(&to, network)?;
            let (recv, change) = derive_pair(&seed, network, kind)?;
            let client = MempoolClient::for_network(network);
            let utxos = fetch_utxos_for_kind(&client, &recv, &change).await?;
            let n = utxos.iter().filter(|u| u.confirmed && u.value > 0).count();
            let total: u64 = utxos.iter().filter(|u| u.confirmed).map(|u| u.value).sum();
            if n == 0 {
                return Err(WalletError::InsufficientFunds(
                    "当前地址没有已确认余额".into(),
                ));
            }
            let recipient_script = recipient.script_pubkey().to_bytes();
            let vsize = crate::btc::coin_select::estimate_vsize(kind, n, &[&recipient_script]);
            let fee = crate::btc::coin_select::fee_for(vsize, fee_rate);
            let max = total.saturating_sub(fee);
            if max == 0 {
                return Err(WalletError::InsufficientFunds(
                    "已确认余额不足以支付手续费".into(),
                ));
            }
            Ok(crate::evm::tokens::format_units(U256::from(max), 8))
        })
    }

    /// Rebuild the transaction from fresh UTXO data, sign locally, broadcast via
    /// mempool.space and record it as a pending local send.
    pub fn btc_send(&self, draft: BtcDraft) -> Task<BtcSendResult> {
        let svc = self.clone();
        self.spawn_task(async move {
            let seed = svc.seed_snapshot()?;
            let network = draft.network;
            let kind = draft.kind;
            if draft.fee_rate == 0 || draft.fee_rate > 100_000 || draft.amount_sat == 0 {
                return Err(WalletError::InvalidAmount(
                    "交易参数无效，请重新预览".into(),
                ));
            }
            let recipient = parse_address(&draft.to, network)?;
            let (recv, change) = derive_pair(&seed, network, kind)?;
            let client = MempoolClient::for_network(network);
            let utxos = fetch_utxos_for_kind(&client, &recv, &change).await?;
            let change_script = ScriptBuf::from_bytes(change.script_pubkey.clone());
            let dust = change_script.minimal_non_dust().to_sat();
            let recipient_script = recipient.script_pubkey().to_bytes();
            let sel = select_coins(
                &utxos,
                kind,
                draft.amount_sat,
                draft.fee_rate,
                &recipient_script,
                &change.script_pubkey,
                dust,
            )?;

            // Legacy P2PKH inputs need the full previous transaction.
            let mut prev_txs: HashMap<String, Transaction> = HashMap::new();
            if kind == BtcAddressType::P2pkh {
                let mut unique: Vec<String> = sel.inputs.iter().map(|u| u.txid.clone()).collect();
                unique.sort();
                unique.dedup();
                let fetched = futures::future::join_all(unique.iter().map(|txid| {
                    let client = client.clone();
                    async move { (txid.clone(), client.tx_hex(txid).await) }
                }))
                .await;
                for (txid, res) in fetched {
                    let hex = res?;
                    let tx: Transaction = deserialize_hex(&hex)
                        .map_err(|e| WalletError::InvalidData(format!("前序交易解析失败：{e}")))?;
                    prev_txs.insert(txid, tx);
                }
            }

            let mut key_sources = Vec::with_capacity(sel.inputs.len());
            for utxo in &sel.inputs {
                key_sources.push(hd::btc_key_source(
                    &seed,
                    network.network(),
                    kind,
                    utxo.change,
                    0,
                )?);
            }
            let spend_inputs: Vec<SpendInput<'_>> = sel
                .inputs
                .iter()
                .enumerate()
                .map(|(i, utxo)| {
                    let derived = if utxo.change { &change } else { &recv };
                    SpendInput {
                        utxo,
                        derived,
                        key_source: key_sources[i].clone(),
                        prev_tx: if kind == BtcAddressType::P2pkh {
                            prev_txs.get(&utxo.txid).cloned()
                        } else {
                            None
                        },
                    }
                })
                .collect();
            let change_output = if sel.change > 0 {
                Some((&change, sel.change))
            } else {
                None
            };
            let spend = UnsignedSpend {
                inputs: spend_inputs,
                recipient_script: &recipient_script,
                amount: draft.amount_sat,
                change: change_output,
            };
            let signed = build_signed_tx(network.network(), &spend, &seed)?;
            let broadcast_txid = client.broadcast(&signed.raw_hex).await?;
            if broadcast_txid != signed.txid {
                return Err(WalletError::Broadcast(
                    "广播节点返回的交易 ID 与本地计算不一致".into(),
                ));
            }

            let record = SendRecord {
                id: String::new(),
                chain_kind: ChainKind::Btc,
                network: btc_net_key(network).to_string(),
                asset: "BTC".into(),
                decimals: 8,
                amount: draft.amount_sat.to_string(),
                to: recipient.to_string(),
                txid: signed.txid.clone(),
                fee: signed.fee.to_string(),
                created_at: 0,
                status: TxStatus::Pending,
                confirmations: 0,
                error: None,
                nonce: None,
            };
            {
                let mut hist = svc.inner.history.lock();
                hist.add(record);
                let _ = hist.save(&svc.inner.history_path);
            }

            Ok(BtcSendResult {
                explorer_url: network.explorer_tx_url(&signed.txid),
                txid: signed.txid,
                fee_sat: signed.fee,
                change_sat: sel.change,
                vsize: signed.vsize,
            })
        })
    }
}
