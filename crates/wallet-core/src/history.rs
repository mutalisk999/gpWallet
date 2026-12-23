use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::btc::BtcNetwork;
use crate::error::Result;
use crate::evm::EvmChain;
use crate::solana::SolNetwork;
use crate::storage;

const HISTORY_VERSION: u32 = 1;

/// Confirmations are tracked until this count is reached; afterwards the record
/// is considered final and no longer polled.
pub const CONFIRMATION_TARGET: u32 = 6;
/// Age after which a BTC transaction not found by mempool.space is marked failed.
pub const BTC_NOT_FOUND_TIMEOUT_SECS: u64 = 600;
/// Age after which a Solana transaction unknown to the cluster is marked failed.
/// A blockhash is valid for about 150 slots (~60–90 s); 180 s leaves a wide
/// margin, after which an unseen signature can no longer land.
pub const SOL_NOT_FOUND_TIMEOUT_SECS: u64 = 180;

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
    Solana,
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

pub fn sol_net_key(n: SolNetwork) -> &'static str {
    match n {
        SolNetwork::Mainnet => "sol-mainnet",
        SolNetwork::Devnet => "sol-devnet",
    }
}

pub fn sol_network_from_key(key: &str) -> Option<SolNetwork> {
    SolNetwork::ALL.into_iter().find(|n| sol_net_key(*n) == key)
}

/// One locally initiated outgoing transaction. Contains no secret material.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SendRecord {
    pub id: String,
    pub chain_kind: ChainKind,
    /// One of `btc-mainnet`, `btc-testnet4`, `eth-mainnet`, `eth-sepolia`,
    /// `bsc-mainnet`, `bsc-testnet`, `sol-mainnet`, `sol-devnet`.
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
    /// Untranslated Chinese i18n key (or legacy free text); translated at render time.
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub nonce: Option<u64>,
}

impl SendRecord {
    /// True while the record's on-chain status still needs polling: pending
    /// transactions and confirmed ones below `CONFIRMATION_TARGET`.
    pub fn needs_refresh(&self) -> bool {
        match self.status {
            TxStatus::Pending => true,
            TxStatus::Confirmed => self.confirmations < CONFIRMATION_TARGET,
            TxStatus::Failed => false,
        }
    }

    pub fn explorer_url(&self) -> Option<String> {
        match self.chain_kind {
            ChainKind::Btc => {
                btc_network_from_key(&self.network).map(|n| n.explorer_tx_url(&self.txid))
            }
            ChainKind::Evm => {
                evm_chain_from_key(&self.network).map(|c| c.explorer_tx_url(&self.txid))
            }
            ChainKind::Solana => {
                sol_network_from_key(&self.network).map(|n| n.explorer_tx_url(&self.txid))
            }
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
    use std::sync::atomic::{AtomicU64, Ordering};
    static FALLBACK_SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let mut bytes = [0u8; 8];
    if getrandom::fill(&mut bytes).is_err() {
        // CSPRNG unavailable: ids only need uniqueness within history.json.
        let seq = FALLBACK_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        return format!("{}-{:016x}", storage::now_unix(), seq);
    }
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

    /// Insert a new record. If a record with the same txid already exists it is
    /// left untouched and its id is returned (keeps rebroadcast retries idempotent).
    pub fn add(&mut self, mut record: SendRecord) -> String {
        if let Some(existing) = self.records.iter().find(|r| r.txid == record.txid) {
            return existing.id.clone();
        }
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

    /// Apply a status update produced by a background chain probe. Updates that
    /// would move a record backwards (a late "not found" timeout marking an
    /// already confirmed transaction as failed, or a lower confirmation count)
    /// are ignored so concurrent refreshes cannot regress state. Returns true
    /// when the record was updated.
    pub fn apply_refresh_update(
        &mut self,
        txid: &str,
        status: TxStatus,
        confirmations: u32,
        error: Option<String>,
    ) -> bool {
        let Some(r) = self.records.iter_mut().find(|r| r.txid == txid) else {
            return false;
        };
        match (r.status, status) {
            (TxStatus::Confirmed, TxStatus::Pending | TxStatus::Failed) => false,
            (TxStatus::Failed, TxStatus::Pending) => false,
            (TxStatus::Confirmed, TxStatus::Confirmed) if confirmations < r.confirmations => false,
            _ => {
                r.status = status;
                r.confirmations = confirmations;
                r.error = error;
                true
            }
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

    /// Records whose on-chain status/confirmations should still be polled:
    /// all pending transactions plus confirmed ones below the confirmation target.
    pub fn needs_refresh(&self) -> Vec<SendRecord> {
        self.records
            .iter()
            .filter(|r| r.needs_refresh())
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
        r.chain_kind = ChainKind::Solana;
        r.network = sol_net_key(SolNetwork::Devnet).into();
        assert!(r.explorer_url().unwrap().contains("cluster=devnet"));
        assert_eq!(
            sol_network_from_key("sol-mainnet"),
            Some(SolNetwork::Mainnet)
        );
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
    fn add_deduplicates_by_txid_and_needs_refresh_tracks_confirmations() {
        let mut h = History::default();
        let r = record();
        let id1 = h.add(r.clone());
        let id2 = h.add(r.clone());
        assert_eq!(id1, id2);
        assert_eq!(h.records.len(), 1);
        assert_eq!(h.needs_refresh().len(), 1);

        h.update_status(&r.txid, TxStatus::Confirmed, 6, None);
        assert!(h.needs_refresh().is_empty());
        assert!(h.pending().is_empty());

        h.update_status(&r.txid, TxStatus::Confirmed, 3, None);
        assert_eq!(h.needs_refresh().len(), 1);
        h.update_status(&r.txid, TxStatus::Failed, 0, Some("err".into()));
        assert!(h.needs_refresh().is_empty());
    }

    #[test]
    fn corrupt_history_falls_back_to_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        std::fs::write(&path, b"garbage").unwrap();
        assert!(History::load(&path).records.is_empty());
    }

    #[test]
    fn apply_refresh_update_ignores_stale_downgrades() {
        let mut h = History::default();
        let r = record();
        h.add(r.clone());
        assert!(!h.apply_refresh_update("unknown", TxStatus::Failed, 0, None));

        // Pending -> Confirmed with confirmations is applied.
        assert!(h.apply_refresh_update(&r.txid, TxStatus::Confirmed, 2, None));
        assert_eq!(h.records[0].confirmations, 2);
        // More confirmations is applied.
        assert!(h.apply_refresh_update(&r.txid, TxStatus::Confirmed, 4, None));
        assert_eq!(h.records[0].confirmations, 4);
        // Fewer confirmations (stale probe) is rejected.
        assert!(!h.apply_refresh_update(&r.txid, TxStatus::Confirmed, 1, None));
        assert_eq!(h.records[0].confirmations, 4);
        // Confirmed -> Failed / Pending is rejected.
        assert!(!h.apply_refresh_update(&r.txid, TxStatus::Pending, 0, None));
        assert!(!h.apply_refresh_update(&r.txid, TxStatus::Failed, 0, Some("err".into())));
        assert_eq!(h.records[0].status, TxStatus::Confirmed);
        assert!(h.records[0].error.is_none());

        // Failed -> Confirmed is allowed (a late-mined transaction recovers).
        let mut h2 = History::default();
        h2.add(r.clone());
        assert!(h2.apply_refresh_update(&r.txid, TxStatus::Failed, 0, Some("gone".into())));
        assert_eq!(h2.records[0].status, TxStatus::Failed);
        assert!(!h2.apply_refresh_update(&r.txid, TxStatus::Pending, 0, None));
        assert!(h2.apply_refresh_update(&r.txid, TxStatus::Confirmed, 1, None));
        assert_eq!(h2.records[0].status, TxStatus::Confirmed);
        assert!(h2.records[0].error.is_none());
    }
}
