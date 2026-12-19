use alloy::primitives::U256;

use crate::btc::MempoolClient;
use crate::evm::EvmRpc;
use crate::history::{btc_network_from_key, evm_chain_from_key, ChainKind, SendRecord, TxStatus};
use crate::service::{Task, WalletService};

impl WalletService {
    /// Snapshot of all locally recorded sends (newest first).
    pub fn history(&self) -> Vec<SendRecord> {
        self.inner.history.lock().records.clone()
    }

    /// Refresh statuses of pending records against mempool.space / EVM RPC.
    /// Returns the updated full list. Stale/failed lookups keep the record pending
    /// and never fail the whole refresh.
    pub fn refresh_history(&self) -> Task<Vec<SendRecord>> {
        let svc = self.clone();
        self.spawn_task(async move {
            let pending = svc.inner.history.lock().pending();
            if pending.is_empty() {
                return Ok(svc.history());
            }

            // Cache chain tips per network for this refresh pass.
            let mut btc_tips: std::collections::HashMap<String, u32> =
                std::collections::HashMap::new();
            let mut evm_tips: std::collections::HashMap<String, u64> =
                std::collections::HashMap::new();
            let mut updates: Vec<(String, TxStatus, u32, Option<String>, Option<String>)> =
                Vec::new();

            for rec in &pending {
                match rec.chain_kind {
                    ChainKind::Btc => {
                        let Some(net) = btc_network_from_key(&rec.network) else {
                            continue;
                        };
                        let client = MempoolClient::for_network(net);
                        let Ok(status) = client.tx_status(&rec.txid).await else {
                            continue;
                        };
                        if !status.confirmed {
                            continue;
                        }
                        let tip = match btc_tips.get(&rec.network) {
                            Some(t) => *t,
                            None => match client.tip_height().await {
                                Ok(t) => {
                                    btc_tips.insert(rec.network.clone(), t);
                                    t
                                }
                                Err(_) => continue,
                            },
                        };
                        let confs = status
                            .block_height
                            .map(|h| tip.saturating_sub(h).saturating_add(1))
                            .unwrap_or(1);
                        updates.push((rec.txid.clone(), TxStatus::Confirmed, confs, None, None));
                    }
                    ChainKind::Evm => {
                        let Some(chain) = evm_chain_from_key(&rec.network) else {
                            continue;
                        };
                        let Ok(rpc) = svc.resolve_evm_rpc(chain).await else {
                            continue;
                        };
                        refresh_evm_record(&rpc, rec, &mut evm_tips, &mut updates).await;
                    }
                }
            }

            if !updates.is_empty() {
                let mut hist = svc.inner.history.lock();
                for (txid, status, confs, error, fee) in updates {
                    hist.update_status(&txid, status, confs, error);
                    if let Some(f) = fee {
                        hist.update_fee(&txid, &f);
                    }
                }
                let _ = hist.save(&svc.inner.history_path);
            }
            Ok(svc.history())
        })
    }
}

async fn refresh_evm_record(
    rpc: &EvmRpc,
    rec: &SendRecord,
    tips: &mut std::collections::HashMap<String, u64>,
    updates: &mut Vec<(String, TxStatus, u32, Option<String>, Option<String>)>,
) {
    let Ok(Some(receipt)) = rpc.receipt(&rec.txid).await else {
        return;
    };
    let Some(block) = receipt.block_number else {
        return;
    };
    let tip = match tips.get(&rec.network) {
        Some(t) => *t,
        None => match rpc.block_number().await {
            Ok(t) => {
                tips.insert(rec.network.clone(), t);
                t
            }
            Err(_) => block,
        },
    };
    let confs = tip
        .saturating_sub(block)
        .saturating_add(1)
        .min(u32::MAX as u64) as u32;
    let fee = receipt
        .effective_gas_price
        .map(|price| U256::from(receipt.gas_used) * U256::from(price))
        .map(|v| v.to_string());
    if receipt.success {
        updates.push((rec.txid.clone(), TxStatus::Confirmed, confs, None, fee));
    } else {
        updates.push((
            rec.txid.clone(),
            TxStatus::Failed,
            confs,
            Some("交易在链上执行失败（status = 0），手续费已消耗".into()),
            fee,
        ));
    }
}
