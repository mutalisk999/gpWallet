use std::collections::HashMap;

use alloy::primitives::U256;

use crate::btc::BtcNetwork;
use crate::evm::{EvmChain, EvmRpc};
use crate::history::{
    btc_network_from_key, evm_chain_from_key, sol_network_from_key, ChainKind, SendRecord,
    TxStatus, BTC_NOT_FOUND_TIMEOUT_SECS, CONFIRMATION_TARGET, SOL_NOT_FOUND_TIMEOUT_SECS,
};
use crate::service::{Task, WalletService};
use crate::solana::{SolNetwork, SolRpc};

/// `(txid, new status, confirmations, error, fee)` update produced by a refresh.
type RecordUpdate = (String, TxStatus, u32, Option<String>, Option<String>);

/// Upper bound on concurrent chain lookups per refresh, so a long history
/// cannot flood mempool.space or public RPCs.
const MAX_REFRESH_CONCURRENCY: usize = 8;

/// Result of checking one tracked record: either a terminal update decided
/// immediately, or data that still needs the chain tip to compute confirmations.
enum Probe {
    Update(RecordUpdate),
    BtcConfirmed {
        txid: String,
        network: String,
        block_height: Option<u32>,
    },
    EvmReceipt {
        txid: String,
        network: String,
        block: u64,
        fee: Option<String>,
        success: bool,
    },
    SolStatus {
        txid: String,
        confirmations: u32,
        fee: Option<String>,
    },
}

impl WalletService {
    /// Snapshot of all locally recorded sends (newest first).
    pub fn history(&self) -> Vec<SendRecord> {
        self.inner.history.lock().records.clone()
    }

    /// Refresh statuses/confirmations of records that are still being tracked
    /// (pending ones and confirmed ones below `CONFIRMATION_TARGET`) against
    /// mempool.space / EVM RPC. Returns the updated full list. Stale/failed
    /// lookups keep the record unchanged and never fail the whole refresh.
    ///
    /// Record lookups run concurrently (bounded by `MAX_REFRESH_CONCURRENCY`),
    /// and chain tips are fetched once per unique network afterwards.
    pub fn refresh_history(&self) -> Task<Vec<SendRecord>> {
        let svc = self.clone();
        self.spawn_task(async move {
            let tracked = svc.inner.history.lock().needs_refresh();
            if tracked.is_empty() {
                return Ok(svc.history());
            }

            let now = crate::storage::now_unix();

            // Resolve each distinct EVM chain's RPC once, concurrently.
            let mut unique_chains: Vec<EvmChain> = Vec::new();
            for rec in &tracked {
                if rec.chain_kind == ChainKind::Evm {
                    if let Some(chain) = evm_chain_from_key(&rec.network) {
                        if !unique_chains.contains(&chain) {
                            unique_chains.push(chain);
                        }
                    }
                }
            }
            let evm_rpcs: HashMap<EvmChain, EvmRpc> =
                futures::future::join_all(unique_chains.into_iter().map(|chain| {
                    let svc = svc.clone();
                    async move { (chain, svc.resolve_evm_rpc(chain).await.ok()) }
                }))
                .await
                .into_iter()
                .filter_map(|(chain, rpc)| rpc.map(|rpc| (chain, rpc)))
                .collect();

            // Resolve each distinct Solana network's RPC once, concurrently.
            let mut unique_sol: Vec<SolNetwork> = Vec::new();
            for rec in &tracked {
                if rec.chain_kind == ChainKind::Solana {
                    if let Some(net) = sol_network_from_key(&rec.network) {
                        if !unique_sol.contains(&net) {
                            unique_sol.push(net);
                        }
                    }
                }
            }
            let sol_rpcs: HashMap<SolNetwork, SolRpc> =
                futures::future::join_all(unique_sol.into_iter().map(|net| {
                    let svc = svc.clone();
                    async move { (net, svc.resolve_sol_rpc(net).await.ok()) }
                }))
                .await
                .into_iter()
                .filter_map(|(net, rpc)| rpc.map(|rpc| (net, rpc)))
                .collect();

            // Phase 1: query every tracked record concurrently, in bounded chunks.
            let mut probes: Vec<Probe> = Vec::new();
            for chunk in tracked.chunks(MAX_REFRESH_CONCURRENCY) {
                let results = futures::future::join_all(
                    chunk
                        .iter()
                        .map(|rec| probe_record(rec, &evm_rpcs, &sol_rpcs, now, &svc)),
                )
                .await;
                probes.extend(results.into_iter().flatten());
            }

            // Phase 2: fetch each required chain tip once, concurrently.
            let mut btc_networks: Vec<(String, BtcNetwork)> = Vec::new();
            let mut evm_tip_chains: Vec<(String, EvmChain)> = Vec::new();
            for probe in &probes {
                match probe {
                    Probe::BtcConfirmed {
                        network,
                        block_height: Some(_),
                        ..
                    } if !btc_networks.iter().any(|(key, _)| key == network) => {
                        if let Some(net) = btc_network_from_key(network) {
                            btc_networks.push((network.clone(), net));
                        }
                    }
                    Probe::EvmReceipt { network, .. }
                        if !evm_tip_chains.iter().any(|(key, _)| key == network) =>
                    {
                        if let Some(chain) = evm_chain_from_key(network) {
                            evm_tip_chains.push((network.clone(), chain));
                        }
                    }
                    _ => {}
                }
            }
            let btc_tips: HashMap<String, Option<u32>> =
                futures::future::join_all(btc_networks.into_iter().map(|(key, net)| {
                    let svc = svc.clone();
                    async move {
                        let tip = svc.mempool_client(net).tip_height().await.ok();
                        (key, tip)
                    }
                }))
                .await
                .into_iter()
                .collect();
            let evm_tips: HashMap<String, u64> =
                futures::future::join_all(evm_tip_chains.into_iter().map(|(key, chain)| {
                    let rpc = evm_rpcs.get(&chain).cloned();
                    async move {
                        let tip = match rpc {
                            Some(rpc) => rpc.block_number().await.ok(),
                            None => None,
                        };
                        (key, tip)
                    }
                }))
                .await
                .into_iter()
                .filter_map(|(key, tip)| tip.map(|tip| (key, tip)))
                .collect();

            // Phase 3: turn probe results into updates.
            let mut updates: Vec<RecordUpdate> = Vec::new();
            for probe in probes {
                match probe {
                    Probe::Update(update) => updates.push(update),
                    Probe::BtcConfirmed {
                        txid,
                        network,
                        block_height,
                    } => {
                        let tip = btc_tips.get(&network).copied().flatten();
                        let Some(confs) = btc_confirmations(block_height, tip) else {
                            continue;
                        };
                        updates.push((txid, TxStatus::Confirmed, confs, None, None));
                    }
                    Probe::SolStatus {
                        txid,
                        confirmations,
                        fee,
                    } => {
                        updates.push((txid, TxStatus::Confirmed, confirmations, None, fee));
                    }
                    Probe::EvmReceipt {
                        txid,
                        network,
                        block,
                        fee,
                        success,
                    } => {
                        let tip = evm_tips.get(&network).copied().unwrap_or(block);
                        let confs = evm_confirmations(tip, block);
                        if success {
                            updates.push((txid, TxStatus::Confirmed, confs, None, fee));
                        } else {
                            updates.push((
                                txid,
                                TxStatus::Failed,
                                confs,
                                // Store the untranslated i18n key; the UI translates
                                // at render so persisted records follow language switches.
                                Some("交易在链上执行失败（status = 0），手续费已消耗".into()),
                                fee,
                            ));
                        }
                    }
                }
            }

            if !updates.is_empty() {
                let mut changed = false;
                {
                    let mut hist = svc.inner.history.lock();
                    for (txid, status, confs, error, fee) in updates {
                        if hist.apply_refresh_update(&txid, status, confs, error) {
                            if let Some(f) = fee {
                                hist.update_fee(&txid, &f);
                            }
                            changed = true;
                        }
                    }
                }
                if changed {
                    svc.persist_history_serialized().await;
                }
            }
            Ok(svc.history())
        })
    }
}

/// Confirmations for a confirmed BTC transaction, capped at `CONFIRMATION_TARGET`.
/// Returns `None` when the block height is known but the chain tip is unavailable.
fn btc_confirmations(block_height: Option<u32>, tip: Option<u32>) -> Option<u32> {
    match block_height {
        Some(height) => tip.map(|tip| {
            tip.saturating_sub(height)
                .saturating_add(1)
                .min(CONFIRMATION_TARGET)
        }),
        None => Some(1),
    }
}

/// Confirmations for a mined EVM transaction, capped at `CONFIRMATION_TARGET`.
fn evm_confirmations(tip: u64, block: u64) -> u32 {
    tip.saturating_sub(block)
        .saturating_add(1)
        .min(CONFIRMATION_TARGET as u64) as u32
}

/// Check one tracked record against its chain. Returns `None` when there is
/// nothing to update (still pending, lookup failed, or unknown network).
async fn probe_record(
    rec: &SendRecord,
    evm_rpcs: &HashMap<EvmChain, EvmRpc>,
    sol_rpcs: &HashMap<SolNetwork, SolRpc>,
    now: u64,
    svc: &WalletService,
) -> Option<Probe> {
    match rec.chain_kind {
        ChainKind::Btc => {
            let net = btc_network_from_key(&rec.network)?;
            let client = svc.mempool_client(net);
            match client.tx_status_opt(&rec.txid).await {
                Ok(Some(status)) => {
                    if !status.confirmed {
                        return None;
                    }
                    Some(Probe::BtcConfirmed {
                        txid: rec.txid.clone(),
                        network: rec.network.clone(),
                        block_height: status.block_height,
                    })
                }
                Ok(None) => {
                    // Not found: if a pending send is old enough, it was
                    // likely dropped from mempools (e.g. fee too low).
                    if rec.status == TxStatus::Pending
                        && now.saturating_sub(rec.created_at) > BTC_NOT_FOUND_TIMEOUT_SECS
                    {
                        Some(Probe::Update((
                            rec.txid.clone(),
                            TxStatus::Failed,
                            0,
                            Some(
                                "交易未在 mempool.space 中找到（可能因手续费过低被节点丢弃，或尚未广播成功）"
                                    .into(),
                            ),
                            None,
                        )))
                    } else {
                        None
                    }
                }
                Err(_) => None,
            }
        }
        ChainKind::Evm => {
            let chain = evm_chain_from_key(&rec.network)?;
            let rpc = evm_rpcs.get(&chain)?.clone();
            let Ok(Some(receipt)) = rpc.receipt(&rec.txid).await else {
                return None;
            };
            let block = receipt.block_number?;
            let fee = receipt
                .effective_gas_price
                .map(|price| U256::from(receipt.gas_used) * U256::from(price))
                .map(|v| v.to_string());
            Some(Probe::EvmReceipt {
                txid: rec.txid.clone(),
                network: rec.network.clone(),
                block,
                fee,
                success: receipt.success,
            })
        }
        ChainKind::Solana => {
            let net = sol_network_from_key(&rec.network)?;
            let rpc = sol_rpcs.get(&net)?.clone();
            match rpc.signature_status(&rec.txid).await {
                Ok(Some(status)) => {
                    if status.error.is_some() {
                        // A transaction that landed but failed still burned its
                        // fee, so record the real amount instead of the cap.
                        let fee = rpc
                            .transaction_fee(&rec.txid)
                            .await
                            .ok()
                            .flatten()
                            .map(|f| f.to_string());
                        return Some(Probe::Update((
                            rec.txid.clone(),
                            TxStatus::Failed,
                            0,
                            Some("交易在链上执行失败（Solana 交易错误），手续费已消耗".into()),
                            fee,
                        )));
                    }
                    // Solana has no confirmation count comparable to BTC/EVM:
                    // a rooted transaction reports `confirmations: null`, while
                    // a confirmed one reports the slots since landing.
                    let confirmations = match status.confirmations {
                        Some(c) => (c as u32).saturating_add(1).min(CONFIRMATION_TARGET),
                        None => CONFIRMATION_TARGET,
                    };
                    let fee = rpc
                        .transaction_fee(&rec.txid)
                        .await
                        .ok()
                        .flatten()
                        .map(|f| f.to_string());
                    Some(Probe::SolStatus {
                        txid: rec.txid.clone(),
                        confirmations,
                        fee,
                    })
                }
                Ok(None) => {
                    // Unknown to the cluster: once its blockhash has certainly
                    // expired, a pending send was never accepted.
                    if rec.status == TxStatus::Pending
                        && now.saturating_sub(rec.created_at) > SOL_NOT_FOUND_TIMEOUT_SECS
                    {
                        Some(Probe::Update((
                            rec.txid.clone(),
                            TxStatus::Failed,
                            0,
                            Some(
                                "交易未在 Solana 网络中找到（区块哈希可能已过期，请重新发送）"
                                    .into(),
                            ),
                            None,
                        )))
                    } else {
                        None
                    }
                }
                Err(_) => None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn btc_confirmations_handle_missing_tip_and_cap_at_target() {
        assert_eq!(btc_confirmations(Some(100), Some(100)), Some(1));
        assert_eq!(btc_confirmations(Some(100), Some(105)), Some(6));
        assert_eq!(btc_confirmations(Some(100), Some(200)), Some(6));
        // Block height reported without block_time/height fallback -> 1 confirmation.
        assert_eq!(btc_confirmations(None, None), Some(1));
        // Height known but chain tip unavailable -> skip the update.
        assert_eq!(btc_confirmations(Some(100), None), None);
    }

    #[test]
    fn evm_confirmations_handle_boundaries() {
        assert_eq!(evm_confirmations(100, 100), 1);
        assert_eq!(evm_confirmations(105, 100), 6);
        assert_eq!(evm_confirmations(10_000_000, 100), 6);
        // A tip behind the receipt block never underflows.
        assert_eq!(evm_confirmations(90, 100), 1);
    }

    /// A Solana transaction that landed but failed still burned a fee; the
    /// probe must read the real amount back from `getTransaction` instead of
    /// leaving the upper-bound estimate in history.
    #[tokio::test]
    async fn solana_failed_probe_reports_real_fee() {
        use wiremock::matchers::{body_string_contains, method};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(body_string_contains("getSignatureStatuses"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": {"value": [{
                    "slot": 1,
                    "confirmations": 10,
                    "err": {"InstructionError": [0, "Custom"]},
                    "confirmationStatus": "confirmed"
                }]}
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(body_string_contains("getTransaction"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "result": {"meta": {"fee": 5000}}
            })))
            .mount(&server)
            .await;

        let rpc = SolRpc::new(SolNetwork::Devnet, &server.uri(), reqwest::Client::new()).unwrap();
        let sol_rpcs: HashMap<SolNetwork, SolRpc> =
            [(SolNetwork::Devnet, rpc)].into_iter().collect();
        let record = SendRecord {
            id: "id".into(),
            chain_kind: ChainKind::Solana,
            network: crate::history::sol_net_key(SolNetwork::Devnet).into(),
            asset: "SOL".into(),
            decimals: 9,
            amount: "1000000000".into(),
            to: "recipient".into(),
            txid: "signature".into(),
            fee: "7000".into(),
            created_at: 0,
            status: TxStatus::Pending,
            confirmations: 0,
            error: None,
            nonce: None,
        };
        let dir = tempfile::tempdir().unwrap();
        let svc = crate::service::WalletService::with_data_dir(dir.path().to_path_buf()).unwrap();
        let probe = probe_record(
            &record,
            &HashMap::new(),
            &sol_rpcs,
            crate::storage::now_unix(),
            &svc,
        )
        .await
        .expect("probe yields an update");

        match probe {
            Probe::Update((txid, status, confirmations, error, fee)) => {
                assert_eq!(txid, "signature");
                assert_eq!(status, TxStatus::Failed);
                assert_eq!(confirmations, 0);
                assert!(error.as_deref().unwrap_or_default().contains("Solana"));
                assert_eq!(fee.as_deref(), Some("5000"));
            }
            _ => panic!("expected a terminal update"),
        }
    }
}
