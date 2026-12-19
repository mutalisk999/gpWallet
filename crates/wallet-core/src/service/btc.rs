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
use crate::i18n::{t, tf};
use crate::service::{Task, WalletService};

#[derive(Clone, Debug)]
pub struct BtcAccountDto {
    pub kind: BtcAddressType,
    pub label: String,
    pub short_label: String,
    pub address: String,
}

#[derive(Clone, Debug)]
pub struct BtcAddressBalanceDto {
    pub kind: BtcAddressType,
    pub address: String,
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

/// Parameters of a BTC send preview; passed to `btc_prepare_send` after confirmation.
/// Coin selection is re-run from fresh UTXO data and must match this draft.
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

/// A fully built and signed BTC transaction ready to broadcast.
///
/// Kept by the caller so that retrying a broadcast (e.g. after a timeout) sends
/// the exact same raw bytes with the same inputs/txid instead of re-selecting
/// coins and risking a second payment.
#[derive(Clone, Debug)]
pub struct BtcPrepared {
    pub network: BtcNetwork,
    pub to: String,
    pub amount_sat: u64,
    pub txid: String,
    pub raw_hex: String,
    pub fee_sat: u64,
    pub change_sat: u64,
    pub vsize: u64,
    pub input_count: usize,
}

fn parse_btc_amount(input: &str) -> Result<u64> {
    let v = crate::evm::tokens::parse_units(input, 8)?;
    if v == U256::ZERO {
        return Err(WalletError::InvalidAmount(t("金额必须大于 0").into()));
    }
    v.try_into()
        .map_err(|_| WalletError::InvalidAmount(t("金额过大").into()))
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
            let recv = hd::derive_btc_address(&seed, network.network(), kind, false, 0)?;
            out.push(BtcAccountDto {
                kind,
                label: kind.label().to_string(),
                short_label: kind.short_label().to_string(),
                address: recv.address,
            });
        }
        Ok(out)
    }

    /// Fetch balances for all four address types (each = receive + change addresses).
    /// All four types are queried concurrently.
    pub fn btc_balances(&self, network: BtcNetwork) -> Task<Vec<BtcAddressBalanceDto>> {
        let svc = self.clone();
        self.spawn_task(async move {
            let seed = svc.seed_snapshot()?;
            let client = svc.mempool_client(network);
            let mut pairs = Vec::with_capacity(4);
            for kind in BtcAddressType::ALL {
                pairs.push((kind, derive_pair(&seed, network, kind)?));
            }
            let results =
                futures::future::join_all(pairs.into_iter().map(|(kind, (recv, change))| {
                    let client = client.clone();
                    async move {
                        let utxos = fetch_utxos_for_kind(&client, &recv, &change).await?;
                        let confirmed_sat: u64 =
                            utxos.iter().filter(|u| u.confirmed).map(|u| u.value).sum();
                        let pending_sat: u64 =
                            utxos.iter().filter(|u| !u.confirmed).map(|u| u.value).sum();
                        let utxo_count = utxos.iter().filter(|u| u.confirmed).count();
                        let pending_count = utxos.iter().filter(|u| !u.confirmed).count();
                        Ok::<_, WalletError>(BtcAddressBalanceDto {
                            kind,
                            address: recv.address,
                            confirmed_sat,
                            pending_sat,
                            utxo_count,
                            pending_count,
                        })
                    }
                }))
                .await;
            results.into_iter().collect()
        })
    }

    pub fn btc_fees(&self, network: BtcNetwork) -> Task<BtcFeesDto> {
        let client = self.mempool_client(network);
        self.spawn_task(async move {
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
                    t("费率必须在 1–100000 sat/vB 之间").into(),
                ));
            }
            let amount_sat = parse_btc_amount(&amount_input)?;
            let recipient = parse_address(&to, network)?;
            let (recv, change) = derive_pair(&seed, network, kind)?;
            let client = svc.mempool_client(network);
            // Legacy change UTXOs (/1/0) remain spendable, but new change is
            // returned to the receive address (/0/0) of the same type.
            let utxos = fetch_utxos_for_kind(&client, &recv, &change).await?;
            let change_script = ScriptBuf::from_bytes(recv.script_pubkey.clone());
            let dust = change_script.minimal_non_dust().to_sat();
            let recipient_script = recipient.script_pubkey().to_bytes();
            let sel = select_coins(
                &utxos,
                kind,
                amount_sat,
                fee_rate,
                &recipient_script,
                &recv.script_pubkey,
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
                    t("费率必须在 1–100000 sat/vB 之间").into(),
                ));
            }
            let recipient = parse_address(&to, network)?;
            let (recv, change) = derive_pair(&seed, network, kind)?;
            let client = svc.mempool_client(network);
            let utxos = fetch_utxos_for_kind(&client, &recv, &change).await?;
            let n = utxos.iter().filter(|u| u.confirmed && u.value > 0).count();
            let total: u64 = utxos.iter().filter(|u| u.confirmed).map(|u| u.value).sum();
            if n == 0 {
                return Err(WalletError::InsufficientFunds(
                    t("当前地址没有已确认余额").into(),
                ));
            }
            let recipient_script = recipient.script_pubkey().to_bytes();
            let vsize = crate::btc::coin_select::estimate_vsize(kind, n, &[&recipient_script]);
            let fee = crate::btc::coin_select::fee_for(vsize, fee_rate);
            let max = total.saturating_sub(fee);
            if max == 0 {
                return Err(WalletError::InsufficientFunds(
                    t("已确认余额不足以支付手续费").into(),
                ));
            }
            Ok(crate::evm::tokens::format_units(U256::from(max), 8))
        })
    }

    /// Build and sign the transaction for a previewed draft (no network write).
    ///
    /// UTXO data is re-fetched and coin selection re-run; if the result differs
    /// from what the user confirmed in `draft` (fee, change or input count), the
    /// send is rejected so the user can review the new values first.
    pub fn btc_prepare_send(&self, draft: BtcDraft) -> Task<BtcPrepared> {
        let svc = self.clone();
        self.spawn_task(async move {
            let seed = svc.seed_snapshot()?;
            let network = draft.network;
            let kind = draft.kind;
            if draft.fee_rate == 0 || draft.fee_rate > 100_000 || draft.amount_sat == 0 {
                return Err(WalletError::InvalidAmount(
                    t("交易参数无效，请重新预览").into(),
                ));
            }
            let recipient = parse_address(&draft.to, network)?;
            let (recv, change) = derive_pair(&seed, network, kind)?;
            let client = svc.mempool_client(network);
            // New change goes back to the current receive address; UTXOs that
            // were previously received on the legacy change address (/1/0) are
            // still fetched and spent with their own key.
            let utxos = fetch_utxos_for_kind(&client, &recv, &change).await?;
            let change_script = ScriptBuf::from_bytes(recv.script_pubkey.clone());
            let dust = change_script.minimal_non_dust().to_sat();
            let recipient_script = recipient.script_pubkey().to_bytes();
            let sel = select_coins(
                &utxos,
                kind,
                draft.amount_sat,
                draft.fee_rate,
                &recipient_script,
                &recv.script_pubkey,
                dust,
            )?;
            if sel.fee != draft.fee_sat
                || sel.change != draft.change_sat
                || sel.inputs.len() != draft.input_count
            {
                return Err(WalletError::InvalidData(
                    t("UTXO 或手续费已变化，请返回上一步重新预览并确认").into(),
                ));
            }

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
                    let tx: Transaction = deserialize_hex(&hex).map_err(|e| {
                        WalletError::InvalidData(tf("前序交易解析失败：{}", &[&e.to_string()]))
                    })?;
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
                Some((&recv, sel.change))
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

            Ok(BtcPrepared {
                network,
                to: recipient.to_string(),
                amount_sat: draft.amount_sat,
                txid: signed.txid,
                raw_hex: signed.raw_hex,
                fee_sat: signed.fee,
                change_sat: sel.change,
                vsize: signed.vsize,
                input_count: sel.inputs.len(),
            })
        })
    }

    /// Broadcast a prepared transaction via mempool.space and record it as pending.
    ///
    /// Idempotent: retrying with the same `BtcPrepared` sends identical bytes.
    /// If the broadcast request errors (timeout, node hiccup), mempool.space is
    /// queried for the txid; if the transaction turns out to already be known,
    /// the broadcast is treated as successful so a retry can never double-spend.
    pub fn btc_broadcast(&self, prepared: BtcPrepared) -> Task<BtcSendResult> {
        let svc = self.clone();
        self.spawn_task(async move {
            let client = svc.mempool_client(prepared.network);
            match client.broadcast(&prepared.raw_hex).await {
                Ok(txid) => {
                    if txid != prepared.txid {
                        return Err(WalletError::Broadcast(
                            t("广播节点返回的交易 ID 与本地计算不一致").into(),
                        ));
                    }
                }
                Err(e) => {
                    let already_known = client.tx_status(&prepared.txid).await.is_ok();
                    if !already_known {
                        return Err(e);
                    }
                }
            }

            let record = SendRecord {
                id: String::new(),
                chain_kind: ChainKind::Btc,
                network: btc_net_key(prepared.network).to_string(),
                asset: "BTC".into(),
                decimals: 8,
                amount: prepared.amount_sat.to_string(),
                to: prepared.to.clone(),
                txid: prepared.txid.clone(),
                fee: prepared.fee_sat.to_string(),
                created_at: 0,
                status: TxStatus::Pending,
                confirmations: 0,
                error: None,
                nonce: None,
            };
            svc.inner.history.lock().add(record);
            svc.persist_history_serialized().await;

            Ok(BtcSendResult {
                explorer_url: prepared.network.explorer_tx_url(&prepared.txid),
                txid: prepared.txid,
                fee_sat: prepared.fee_sat,
                change_sat: prepared.change_sat,
                vsize: prepared.vsize,
            })
        })
    }

    /// Convenience wrapper: prepare + broadcast (no retry reuse). The UI uses
    /// `btc_prepare_send` / `btc_broadcast` separately so retries resend the same tx.
    pub fn btc_send(&self, draft: BtcDraft) -> Task<BtcSendResult> {
        let svc = self.clone();
        self.spawn_task(async move {
            let prepared = svc
                .btc_prepare_send(draft)
                .await
                .map_err(|_| WalletError::other(t("后台任务已取消")))??;
            svc.btc_broadcast(prepared)
                .await
                .map_err(|_| WalletError::other(t("后台任务已取消")))?
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn prepared(txid: &str) -> BtcPrepared {
        BtcPrepared {
            network: BtcNetwork::Testnet4,
            to: "tb1qw508d6qejxtdg4y5r3zarvary0c5xw7kxpjzsx".into(),
            amount_sat: 10_000,
            txid: txid.to_string(),
            raw_hex: "020000000001".into(),
            fee_sat: 500,
            change_sat: 0,
            vsize: 120,
            input_count: 1,
        }
    }

    #[tokio::test]
    async fn broadcast_error_treated_as_success_when_tx_already_known() {
        let server = MockServer::start().await;
        let txid = "a".repeat(64);
        Mock::given(method("POST"))
            .and(path("/tx"))
            .respond_with(ResponseTemplate::new(500).set_body_string("node hiccup"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/tx/{txid}/status")))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"confirmed": false})),
            )
            .mount(&server)
            .await;

        let dir = tempfile::tempdir().unwrap();
        let svc = WalletService::with_data_dir(dir.path().to_path_buf()).unwrap();
        svc.set_mempool_base_override(Some(server.uri()));

        let result = svc.btc_broadcast(prepared(&txid)).await.unwrap().unwrap();
        assert_eq!(result.txid, txid);
        assert_eq!(svc.history().len(), 1);
        // The record was persisted before the task resolved.
        let persisted = History::load(&dir.path().join("history.json"));
        assert_eq!(persisted.records.len(), 1);
        assert_eq!(persisted.records[0].txid, txid);
        assert_eq!(persisted.records[0].status, TxStatus::Pending);
    }

    #[tokio::test]
    async fn broadcast_failure_with_unknown_tx_returns_error_and_records_nothing() {
        let server = MockServer::start().await;
        let txid = "b".repeat(64);
        Mock::given(method("POST"))
            .and(path("/tx"))
            .respond_with(ResponseTemplate::new(400).set_body_string("min relay fee not met"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/tx/{txid}/status")))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;

        let dir = tempfile::tempdir().unwrap();
        let svc = WalletService::with_data_dir(dir.path().to_path_buf()).unwrap();
        svc.set_mempool_base_override(Some(server.uri()));

        let err = svc
            .btc_broadcast(prepared(&txid))
            .await
            .unwrap()
            .unwrap_err();
        assert!(matches!(err, WalletError::Broadcast(_)));
        assert!(svc.history().is_empty());
        assert!(!dir.path().join("history.json").exists());
    }

    #[tokio::test]
    async fn change_output_returns_to_receive_address() {
        use crate::mnemonic;
        use zeroize::Zeroizing;

        const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let svc = WalletService::with_data_dir(dir.path().to_path_buf()).unwrap();
        svc.set_mempool_base_override(Some(server.uri()));
        svc.create_wallet(
            Zeroizing::new(PHRASE.to_string()),
            Zeroizing::new(String::new()),
            Zeroizing::new("password123".to_string()),
        )
        .await
        .unwrap()
        .unwrap();

        let network = BtcNetwork::Testnet4;
        let kind = BtcAddressType::P2wpkh;
        let accounts = svc.btc_accounts(network).unwrap();
        let acc = accounts.iter().find(|a| a.kind == kind).unwrap();
        let recv_addr = acc.address.clone();
        let recipient_addr = accounts
            .iter()
            .find(|a| a.kind == BtcAddressType::P2tr)
            .unwrap()
            .address
            .clone();
        let parsed = mnemonic::validate(PHRASE).unwrap();
        let seed = mnemonic::seed(&parsed, "");
        let legacy_change_addr = hd::derive_btc_address(&seed, network.network(), kind, true, 0)
            .unwrap()
            .address;

        Mock::given(method("GET"))
            .and(path(format!("/address/{recv_addr}/utxo")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {
                    "txid": "e".repeat(64),
                    "vout": 0,
                    "value": 500_000,
                    "status": { "confirmed": true }
                }
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/address/{legacy_change_addr}/utxo")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .mount(&server)
            .await;

        let draft = svc
            .btc_preview_send(network, kind, recipient_addr.clone(), "0.001".into(), 2)
            .await
            .unwrap()
            .unwrap();
        assert!(draft.change_sat > 0);
        let prepared = svc.btc_prepare_send(draft).await.unwrap().unwrap();

        let tx: Transaction = deserialize_hex(&prepared.raw_hex).unwrap();
        let recv_spk = parse_address(&recv_addr, network).unwrap().script_pubkey();
        let recipient_spk = parse_address(&recipient_addr, network)
            .unwrap()
            .script_pubkey();
        let legacy_spk = parse_address(&legacy_change_addr, network)
            .unwrap()
            .script_pubkey();
        assert_eq!(tx.output.len(), 2);
        assert!(tx
            .output
            .iter()
            .any(|o| o.script_pubkey == recipient_spk && o.value.to_sat() == 100_000));
        let change_out = tx
            .output
            .iter()
            .find(|o| o.script_pubkey == recv_spk)
            .expect("change output must go back to the receive address");
        assert_eq!(change_out.value.to_sat(), prepared.change_sat);
        assert!(!tx.output.iter().any(|o| o.script_pubkey == legacy_spk));
    }

    #[tokio::test]
    async fn broadcast_rejects_mismatched_returned_txid() {
        let server = MockServer::start().await;
        let txid = "c".repeat(64);
        Mock::given(method("POST"))
            .and(path("/tx"))
            .respond_with(ResponseTemplate::new(200).set_body_string("d".repeat(64)))
            .mount(&server)
            .await;

        let dir = tempfile::tempdir().unwrap();
        let svc = WalletService::with_data_dir(dir.path().to_path_buf()).unwrap();
        svc.set_mempool_base_override(Some(server.uri()));

        let err = svc
            .btc_broadcast(prepared(&txid))
            .await
            .unwrap()
            .unwrap_err();
        assert!(matches!(err, WalletError::Broadcast(_)));
        assert!(svc.history().is_empty());
    }
}
