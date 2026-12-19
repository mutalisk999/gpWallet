use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::btc::BtcNetwork;
use crate::error::Result;
use crate::evm::EvmChain;
use crate::storage;

const HISTORY_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TxStatus {
    Pending,
    Confirmed,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChainKind {
    Btc,
    Evm,
}

pub fn btc_net_key(n: BtcNetwork) -> &'static str {
    match n {
        BtcNetwork::Mainnet => "btc-mainnet",
        BtcNetwork::Testnet4 => "btc-testnet4",
    }
}

pub fn evm_net_key(c: EvmChain) -> &'static str {
    match c {
        EvmChain::EthMainnet => "eth-mainnet",
        EvmChain::EthSepolia => "eth-sepolia",
        EvmChain::BscMainnet => "bsc-mainnet",
        EvmChain::BscTestnet => "bsc-testnet",
    }
}

pub fn btc_network_from_key(key: &str) -> Option<BtcNetwork> {
    BtcNetwork::ALL.into_iter().find(|n| btc_net_key(*n) == key)
}

pub fn evm_chain_from_key(key: &str) -> Option<EvmChain> {
    EvmChain::ALL.into_iter().find(|c| evm_net_key(*c) == key)
}

/// One locally initiated outgoing transaction. Contains no secret material.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SendRecord {
    pub id: String,
    pub chain_kind: ChainKind,
    /// One of `btc-mainnet`, `btc-testnet4`, `eth-mainnet`, `eth-sepolia`, `bsc-mainnet`, `bsc-testnet`.
    pub network: String,
    pub asset: String,
    pub decimals: u8,
    /// Amount in base units, decimal integer string.
    pub amount: String,
    pub to: String,
    pub txid: String,
    /// Fee in base units (native asset), decimal integer string.
    pub fee: String,
    pub created_at: u64,
    pub status: TxStatus,
    pub confirmations: u32,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub nonce: Option<u64>,
}

impl SendRecord {
    pub fn explorer_url(&self) -> Option<String> {
        if self.chain_kind == ChainKind::Btc {
            btc_network_from_key(&self.network).map(|n| n.explorer_tx_url(&self.txid))
        } else {
            evm_chain_from_key(&self.network).map(|c| c.explorer_tx_url(&self.txid))
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct History {
    pub version: u32,
    pub records: Vec<SendRecord>,
}

impl Default for History {
    fn default() -> Self {
        Self {
            version: HISTORY_VERSION,
            records: Vec::new(),
        }
    }
}

fn new_id() -> String {
    let mut bytes = [0u8; 8];
    let _ = getrandom::fill(&mut bytes);
    format!("{}-{}", storage::now_unix(), hex::encode(bytes))
}

impl History {
    pub fn load(path: &Path) -> Self {
        match storage::read_json::<History>(path) {
            Ok(Some(h)) if h.version == HISTORY_VERSION => h,
            _ => Self::default(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        storage::write_json(path, self)
    }

    pub fn add(&mut self, mut record: SendRecord) -> String {
        if record.id.is_empty() {
            record.id = new_id();
        }
        record.created_at = storage::now_unix();
        let id = record.id.clone();
        self.records.insert(0, record);
        id
    }

    pub fn update_status(
        &mut self,
        txid: &str,
        status: TxStatus,
        confirmations: u32,
        error: Option<String>,
    ) -> bool {
        if let Some(r) = self.records.iter_mut().find(|r| r.txid == txid) {
            r.status = status;
            r.confirmations = confirmations;
            r.error = error;
            true
        } else {
            false
        }
    }

    pub fn update_fee(&mut self, txid: &str, fee: &str) -> bool {
        if let Some(r) = self.records.iter_mut().find(|r| r.txid == txid) {
            r.fee = fee.to_string();
            true
        } else {
            false
        }
    }

    pub fn pending(&self) -> Vec<SendRecord> {
        self.records
            .iter()
            .filter(|r| r.status == TxStatus::Pending)
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> SendRecord {
        SendRecord {
            id: String::new(),
            chain_kind: ChainKind::Btc,
            network: btc_net_key(BtcNetwork::Testnet4).into(),
            asset: "BTC".into(),
            decimals: 8,
            amount: "100000".into(),
            to: "tb1qexample".into(),
            txid: "aa".repeat(32),
            fee: "500".into(),
            created_at: 0,
            status: TxStatus::Pending,
            confirmations: 0,
            error: None,
            nonce: None,
        }
    }

    #[test]
    fn add_update_and_persist() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        let mut h = History::default();
        let txid = record().txid.clone();
        let id = h.add(record());
        assert!(!id.is_empty());
        assert_eq!(h.records.len(), 1);
        assert!(h.records[0].created_at > 0);
        assert_eq!(h.pending().len(), 1);
        h.update_status(&txid, TxStatus::Confirmed, 3, None);
        h.save(&path).unwrap();

        let loaded = History::load(&path);
        assert_eq!(loaded.records.len(), 1);
        assert_eq!(loaded.records[0].status, TxStatus::Confirmed);
        assert_eq!(loaded.records[0].confirmations, 3);
        assert!(loaded.pending().is_empty());
    }

    #[test]
    fn explorer_links_by_network() {
        let mut r = record();
        assert!(r
            .explorer_url()
            .unwrap()
            .contains("mempool.space/testnet4/tx/"));
        r.chain_kind = ChainKind::Evm;
        r.network = evm_net_key(EvmChain::EthSepolia).into();
        assert!(r
            .explorer_url()
            .unwrap()
            .contains("sepolia.etherscan.io/tx/"));
        r.network = "unknown".into();
        assert!(r.explorer_url().is_none());
        assert_eq!(
            btc_network_from_key("btc-mainnet"),
            Some(BtcNetwork::Mainnet)
        );
        assert_eq!(
            evm_chain_from_key("bsc-testnet"),
            Some(EvmChain::BscTestnet)
        );
    }

    #[test]
    fn corrupt_history_falls_back_to_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        std::fs::write(&path, b"garbage").unwrap();
        assert!(History::load(&path).records.is_empty());
    }
}
