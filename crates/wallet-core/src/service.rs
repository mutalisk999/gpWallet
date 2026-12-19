//! `WalletService`: the UI-facing facade. Every network/disk operation runs on a
//! dedicated tokio runtime and is delivered back through a oneshot receiver that
//! GPUI's executor can await directly.

pub mod btc;
pub mod evm;
pub mod history;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex as SyncMutex;
use tokio::sync::{oneshot, Mutex as AsyncMutex};
use zeroize::Zeroizing;

use crate::btc::BtcNetwork;
use crate::config::Settings;
use crate::error::{Result, WalletError};
use crate::evm::{EvmChain, TokenInfo};
use crate::hd;
use crate::history::History;
use crate::keystore;
use crate::mnemonic;

/// Receiver for a result computed on the core runtime.
pub type Task<T> = oneshot::Receiver<Result<T>>;

pub(crate) struct UnlockedWallet {
    pub(crate) seed: Zeroizing<[u8; 64]>,
    pub(crate) evm_secret: Zeroizing<[u8; 32]>,
    pub(crate) evm_address: String,
}

pub(crate) struct Inner {
    pub(crate) runtime: tokio::runtime::Runtime,
    pub(crate) http: reqwest::Client,
    pub(crate) keystore_path: PathBuf,
    pub(crate) settings_path: PathBuf,
    pub(crate) history_path: PathBuf,
    pub(crate) wallet: SyncMutex<Option<UnlockedWallet>>,
    pub(crate) settings: SyncMutex<Settings>,
    pub(crate) history: SyncMutex<History>,
    pub(crate) evm_send_lock: AsyncMutex<()>,
}

#[derive(Clone)]
pub struct WalletService {
    pub(crate) inner: Arc<Inner>,
}

/// Address preview shown during import before saving the wallet.
#[derive(Clone, Debug)]
pub struct WalletPreview {
    pub evm_address: String,
    pub btc_p2wpkh_mainnet: String,
    pub btc_p2tr_mainnet: String,
}

impl WalletService {
    /// Create a service using the platform app-data directory.
    pub fn new() -> Result<Self> {
        let dir = keystore::default_data_dir()?;
        Self::with_data_dir(dir)
    }

    pub fn with_data_dir(data_dir: PathBuf) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("gpwallet-core")
            .build()
            .map_err(|e| WalletError::other(format!("创建异步运行时失败：{e}")))?;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(45))
            .user_agent("gpWallet/0.1")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        let keystore_path = data_dir.join("keystore.json");
        let settings_path = data_dir.join("settings.json");
        let history_path = data_dir.join("history.json");
        let settings = Settings::load(&settings_path);
        let history = History::load(&history_path);

        Ok(Self {
            inner: Arc::new(Inner {
                runtime,
                http,
                keystore_path,
                settings_path,
                history_path,
                wallet: SyncMutex::new(None),
                settings: SyncMutex::new(settings),
                history: SyncMutex::new(history),
                evm_send_lock: AsyncMutex::new(()),
            }),
        })
    }

    pub fn data_dir(&self) -> PathBuf {
        self.inner
            .keystore_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_default()
    }

    /// Spawn a future on the core runtime and return a receiver for its result.
    pub(crate) fn spawn_task<F, T>(&self, fut: F) -> Task<T>
    where
        F: std::future::Future<Output = Result<T>> + Send + 'static,
        T: Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        self.inner.runtime.spawn(async move {
            let result = fut.await;
            let _ = tx.send(result);
        });
        rx
    }

    pub(crate) fn seed_snapshot(&self) -> Result<Zeroizing<[u8; 64]>> {
        let guard = self.inner.wallet.lock();
        let w = guard.as_ref().ok_or(WalletError::Locked)?;
        Ok(w.seed.clone())
    }

    pub(crate) fn evm_secret_snapshot(&self) -> Result<(Zeroizing<[u8; 32]>, String)> {
        let guard = self.inner.wallet.lock();
        let w = guard.as_ref().ok_or(WalletError::Locked)?;
        Ok((w.evm_secret.clone(), w.evm_address.clone()))
    }

    /// Public EVM address of the unlocked wallet (sync, non-secret).
    pub fn current_evm_address(&self) -> Option<String> {
        self.inner
            .wallet
            .lock()
            .as_ref()
            .map(|w| w.evm_address.clone())
    }

    // -----------------------------------------------------------------
    // Wallet lifecycle
    // -----------------------------------------------------------------

    pub fn has_wallet(&self) -> bool {
        keystore::keystore_exists(&self.inner.keystore_path)
    }

    pub fn is_unlocked(&self) -> bool {
        self.inner.wallet.lock().is_some()
    }

    /// Generate a fresh mnemonic (12 or 24 words) with `safe_mnemonic`.
    pub fn generate_mnemonic(word_count: usize) -> Result<Zeroizing<String>> {
        mnemonic::generate(word_count)
    }

    /// Validate mnemonic + passphrase and derive preview addresses (no state change).
    pub fn preview_wallet(phrase: &str, passphrase: &str) -> Result<WalletPreview> {
        let parsed = mnemonic::validate(phrase)?;
        let seed = mnemonic::seed(&parsed, passphrase);
        use bitcoin::Network;
        let p2wpkh = hd::derive_btc_address(
            &seed,
            Network::Bitcoin,
            hd::BtcAddressType::P2wpkh,
            false,
            0,
        )?;
        let p2tr =
            hd::derive_btc_address(&seed, Network::Bitcoin, hd::BtcAddressType::P2tr, false, 0)?;
        let evm_address = hd::derive_evm_address(&seed)?;
        Ok(WalletPreview {
            evm_address,
            btc_p2wpkh_mainnet: p2wpkh.address,
            btc_p2tr_mainnet: p2tr.address,
        })
    }

    /// Create or import a wallet: validates the mnemonic, writes the encrypted
    /// keystore, then unlocks the wallet in memory.
    pub fn create_wallet(
        &self,
        mnemonic: String,
        passphrase: String,
        password: String,
    ) -> Task<()> {
        let inner = self.inner.clone();
        self.spawn_task(async move {
            let mnemonic = Zeroizing::new(mnemonic);
            let passphrase = Zeroizing::new(passphrase);
            let password = Zeroizing::new(password);
            let path = inner.keystore_path.clone();
            let unlocked = tokio::task::spawn_blocking(move || -> Result<UnlockedWallet> {
                let parsed = mnemonic::validate(&mnemonic)?;
                let normalized = mnemonic::normalize(&mnemonic);
                let seed = mnemonic::seed(&parsed, &passphrase);
                keystore::create_keystore(&path, &normalized, &passphrase, &password)?;
                let evm_secret = hd::derive_evm_secret(&seed)?;
                let evm_address = hd::evm_address_from_secret(&evm_secret)?;
                Ok(UnlockedWallet {
                    seed,
                    evm_secret,
                    evm_address,
                })
            })
            .await
            .map_err(|e| WalletError::other(format!("后台任务失败：{e}")))??;
            *inner.wallet.lock() = Some(unlocked);
            Ok(())
        })
    }

    /// Unlock an existing keystore with the local password.
    pub fn unlock(&self, password: String) -> Task<()> {
        let inner = self.inner.clone();
        self.spawn_task(async move {
            let password = Zeroizing::new(password);
            let path = inner.keystore_path.clone();
            let unlocked = tokio::task::spawn_blocking(move || -> Result<UnlockedWallet> {
                let decrypted = keystore::unlock_keystore(&path, &password)?;
                let parsed = mnemonic::validate(&decrypted.mnemonic)
                    .map_err(|_| WalletError::InvalidData("密钥库中的助记词无效".into()))?;
                let seed = mnemonic::seed(&parsed, &decrypted.passphrase);
                let evm_secret = hd::derive_evm_secret(&seed)?;
                let evm_address = hd::evm_address_from_secret(&evm_secret)?;
                Ok(UnlockedWallet {
                    seed,
                    evm_secret,
                    evm_address,
                })
            })
            .await
            .map_err(|e| WalletError::other(format!("后台任务失败：{e}")))??;
            *inner.wallet.lock() = Some(unlocked);
            Ok(())
        })
    }

    /// Lock the wallet and wipe secrets from memory.
    pub fn lock(&self) {
        *self.inner.wallet.lock() = None;
    }

    /// Delete the local keystore (forgot-password / re-import flow). Keeps settings and history.
    pub fn reset_wallet(&self) -> Result<()> {
        self.lock();
        keystore::remove_keystore(&self.inner.keystore_path)
    }

    // -----------------------------------------------------------------
    // Settings (sync, non-secret)
    // -----------------------------------------------------------------

    pub fn selected_btc_network(&self) -> BtcNetwork {
        self.inner
            .settings
            .lock()
            .selected_btc_network
            .unwrap_or(BtcNetwork::Mainnet)
    }

    pub fn set_selected_btc_network(&self, network: BtcNetwork) {
        let mut s = self.inner.settings.lock();
        s.selected_btc_network = Some(network);
        let _ = s.save(&self.inner.settings_path);
    }

    pub fn selected_evm_chain(&self) -> EvmChain {
        self.inner
            .settings
            .lock()
            .selected_evm_chain
            .unwrap_or(EvmChain::EthMainnet)
    }

    pub fn set_selected_evm_chain(&self, chain: EvmChain) {
        let mut s = self.inner.settings.lock();
        s.selected_evm_chain = Some(chain);
        let _ = s.save(&self.inner.settings_path);
    }

    pub fn custom_tokens(&self, chain: EvmChain) -> Vec<TokenInfo> {
        self.inner
            .settings
            .lock()
            .custom_tokens
            .iter()
            .filter(|t| t.chain == chain)
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHRASE: &str =
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    fn run<T>(task: Task<T>) -> Result<T> {
        futures::executor::block_on(task).map_err(|_| WalletError::other("task cancelled"))?
    }

    #[test]
    fn preview_matches_known_vectors() {
        let p = WalletService::preview_wallet(PHRASE, "").unwrap();
        assert_eq!(p.evm_address, "0x9858EfFD232B4033E47d90003D41EC34EcaEda94");
        assert_eq!(
            p.btc_p2wpkh_mainnet,
            "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu"
        );
        assert_eq!(
            p.btc_p2tr_mainnet,
            "bc1p5cyxnuxmeuwuvkwfem96lqzszd02n6xdcjrs20cac6yqjjwudpxqkedrcr"
        );
        let with_pass = WalletService::preview_wallet(PHRASE, "TREZOR").unwrap();
        assert_ne!(with_pass.evm_address, p.evm_address);
        assert!(WalletService::preview_wallet("not a mnemonic", "").is_err());
    }

    #[test]
    fn create_lock_unlock_reset_lifecycle() {
        let dir = tempfile::tempdir().unwrap();
        let svc = WalletService::with_data_dir(dir.path().to_path_buf()).unwrap();
        assert!(!svc.has_wallet());
        assert!(!svc.is_unlocked());

        // Invalid mnemonic does not create a keystore.
        assert!(
            run(svc.create_wallet("bad words".into(), String::new(), "password123".into()))
                .is_err()
        );
        assert!(!svc.has_wallet());

        run(svc.create_wallet(PHRASE.into(), String::new(), "password123".into())).unwrap();
        assert!(svc.has_wallet());
        assert!(svc.is_unlocked());

        let accounts = svc.btc_accounts(BtcNetwork::Mainnet).unwrap();
        assert_eq!(accounts.len(), 4);
        assert_eq!(
            accounts[2].address,
            "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu"
        );
        let (_, evm_addr) = svc.evm_secret_snapshot().unwrap();
        assert_eq!(evm_addr, "0x9858EfFD232B4033E47d90003D41EC34EcaEda94");

        svc.lock();
        assert!(!svc.is_unlocked());
        assert!(matches!(svc.seed_snapshot(), Err(WalletError::Locked)));

        assert!(run(svc.unlock("wrong-password".into())).is_err());
        assert!(!svc.is_unlocked());

        run(svc.unlock("password123".into())).unwrap();
        assert!(svc.is_unlocked());
        let (_, evm_addr2) = svc.evm_secret_snapshot().unwrap();
        assert_eq!(evm_addr2, evm_addr);

        // Re-open from disk: keystore exists and stays locked until password.
        drop(svc);
        let svc2 = WalletService::with_data_dir(dir.path().to_path_buf()).unwrap();
        assert!(svc2.has_wallet());
        assert!(!svc2.is_unlocked());
        run(svc2.unlock("password123".into())).unwrap();
        assert_eq!(
            svc2.btc_accounts(BtcNetwork::Mainnet).unwrap()[2].address,
            "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu"
        );

        svc2.reset_wallet().unwrap();
        assert!(!svc2.has_wallet());
        assert!(!svc2.is_unlocked());
    }

    #[test]
    fn settings_selection_persists() {
        let dir = tempfile::tempdir().unwrap();
        let svc = WalletService::with_data_dir(dir.path().to_path_buf()).unwrap();
        // EvmChain::ALL is a slice constant; iterate over it directly.
        let first = EvmChain::ALL[0];
        assert_eq!(svc.selected_evm_chain(), EvmChain::EthMainnet);
        svc.set_selected_evm_chain(EvmChain::BscTestnet);
        svc.set_selected_btc_network(BtcNetwork::Testnet4);
        drop(svc);
        let svc2 = WalletService::with_data_dir(dir.path().to_path_buf()).unwrap();
        assert_eq!(svc2.selected_evm_chain(), EvmChain::BscTestnet);
        assert_eq!(svc2.selected_btc_network(), BtcNetwork::Testnet4);
        let _ = first;
    }
}
