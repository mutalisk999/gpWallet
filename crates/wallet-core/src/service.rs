//! `WalletService`: the UI-facing facade. Every network/disk operation runs on a
//! dedicated tokio runtime and is delivered back through a oneshot receiver that
//! GPUI's executor can await directly.

pub mod btc;
pub mod evm;
pub mod history;
pub mod solana;

use std::collections::HashSet;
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
use crate::i18n::{self, t, tf, Lang};
use crate::keystore;
use crate::mnemonic;
use crate::solana::{SolNetwork, SolTokenInfo};

/// Receiver for a result computed on the core runtime.
pub type Task<T> = oneshot::Receiver<Result<T>>;

pub(crate) struct UnlockedWallet {
    pub(crate) seed: Zeroizing<[u8; 64]>,
    pub(crate) evm_secret: Zeroizing<[u8; 32]>,
    pub(crate) evm_address: String,
    pub(crate) sol_secret: Zeroizing<[u8; 32]>,
    pub(crate) sol_address: String,
}

/// Wrapper around the tokio runtime that always shuts down in the background
/// on drop. `Runtime::drop` panics when it runs inside an async context, which
/// can happen when the last `Arc<Inner>` is released by an in-flight task on a
/// worker thread; `shutdown_background` is safe from any thread.
pub(crate) struct CoreRuntime(Option<tokio::runtime::Runtime>);

impl CoreRuntime {
    fn spawn<F>(&self, fut: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        if let Some(rt) = &self.0 {
            rt.spawn(fut);
        }
    }
}

impl Drop for CoreRuntime {
    fn drop(&mut self) {
        if let Some(rt) = self.0.take() {
            rt.shutdown_background();
        }
    }
}

pub(crate) struct Inner {
    pub(crate) runtime: CoreRuntime,
    pub(crate) http: reqwest::Client,
    pub(crate) keystore_path: PathBuf,
    pub(crate) settings_path: PathBuf,
    pub(crate) history_path: PathBuf,
    pub(crate) wallet: SyncMutex<Option<UnlockedWallet>>,
    pub(crate) settings: SyncMutex<Settings>,
    pub(crate) history: SyncMutex<History>,
    /// Serializes settings writes so an older snapshot can never overwrite a newer one.
    pub(crate) settings_persist_lock: SyncMutex<()>,
    /// Serializes history writes so an older snapshot can never overwrite a newer one.
    pub(crate) history_persist_lock: SyncMutex<()>,
    pub(crate) evm_send_lock: AsyncMutex<()>,
    pub(crate) sol_send_lock: AsyncMutex<()>,
    /// Solana `(network, RPC URL)` pairs that already passed the genesis-hash
    /// check this session. Refreshes poll every few seconds and would otherwise
    /// re-verify on every round trip; sends verify explicitly before broadcasting.
    pub(crate) sol_verified_rpcs: SyncMutex<HashSet<(SolNetwork, String)>>,
    /// Test-only override for the mempool.space API base URL.
    pub(crate) mempool_base_override: SyncMutex<Option<String>>,
}

#[derive(Clone)]
pub struct WalletService {
    pub(crate) inner: Arc<Inner>,
}

/// Address preview shown during import before saving the wallet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WalletPreview {
    pub evm_address: String,
    pub btc_p2wpkh_mainnet: String,
    pub btc_p2tr_mainnet: String,
    pub sol_address: String,
}

impl WalletService {
    /// Create a service using the platform app-data directory.
    pub fn new() -> Result<Self> {
        let dir = keystore::default_data_dir()?;
        Self::with_data_dir(dir)
    }

    /// Create a service backed by `data_dir` and apply the persisted interface
    /// language to the process-global [`crate::i18n`] state.
    ///
    /// Because the language is global, only one service per process should be
    /// active: constructing two services with different `settings.language`
    /// values would make the last one win for both (tests that need a specific
    /// language should use `i18n::translate_in`/`tf_in` instead).
    pub fn with_data_dir(data_dir: PathBuf) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("gpwallet-core")
            .build()
            .map_err(|e| WalletError::other(tf("创建异步运行时失败：{}", &[&e.to_string()])))?;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(45))
            .user_agent("gpWallet/0.1")
            .build()
            .map_err(|e| WalletError::other(tf("初始化网络客户端失败：{}", &[&e.to_string()])))?;

        let keystore_path = data_dir.join("keystore.json");
        let settings_path = data_dir.join("settings.json");
        let history_path = data_dir.join("history.json");
        let settings = Settings::load(&settings_path);
        i18n::set(Lang::from_setting(settings.language.as_deref()));
        let history = History::load(&history_path);

        Ok(Self {
            inner: Arc::new(Inner {
                runtime: CoreRuntime(Some(runtime)),
                http,
                keystore_path,
                settings_path,
                history_path,
                wallet: SyncMutex::new(None),
                settings: SyncMutex::new(settings),
                history: SyncMutex::new(history),
                settings_persist_lock: SyncMutex::new(()),
                history_persist_lock: SyncMutex::new(()),
                evm_send_lock: AsyncMutex::new(()),
                sol_send_lock: AsyncMutex::new(()),
                sol_verified_rpcs: SyncMutex::new(HashSet::new()),
                mempool_base_override: SyncMutex::new(None),
            }),
        })
    }

    // -----------------------------------------------------------------
    // Persistence & shared HTTP client
    // -----------------------------------------------------------------

    /// Persist settings on a blocking worker thread. The settings lock is only
    /// held long enough to clone a snapshot, and `settings_persist_lock`
    /// guarantees snapshots are written in lock order (never an older one last).
    pub(crate) async fn persist_settings_serialized(&self) -> Result<()> {
        let inner = self.inner.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let _guard = inner.settings_persist_lock.lock();
            let snapshot = inner.settings.lock().clone();
            snapshot.save(&inner.settings_path)
        })
        .await
        .map_err(|e| WalletError::other(tf("保存设置后台任务失败：{}", &[&e.to_string()])))?
    }

    /// Persist settings, logging (not hiding) I/O failures. Settings are
    /// non-critical state, so callers do not abort the user action when saving fails.
    pub(crate) async fn persist_settings_logged(&self) {
        if let Err(e) = self.persist_settings_serialized().await {
            eprintln!("{}", tf("保存设置失败：{}", &[&e.to_string()]));
        }
    }

    /// Schedule settings persistence on the core runtime (for sync UI callers).
    pub(crate) fn schedule_persist_settings(&self) {
        let svc = self.clone();
        drop(self.spawn_task(async move {
            svc.persist_settings_logged().await;
            Ok(())
        }));
    }

    /// Persist the local send history on a blocking worker thread. Cloning the
    /// snapshot inside `history_persist_lock` ensures concurrent writers can
    /// never persist an older snapshot after a newer one. Failures are logged:
    /// the transaction was already broadcast, so the send result still stands.
    pub(crate) async fn persist_history_serialized(&self) {
        let inner = self.inner.clone();
        let result = tokio::task::spawn_blocking(move || {
            let _guard = inner.history_persist_lock.lock();
            let snapshot = inner.history.lock().clone();
            snapshot.save(&inner.history_path)
        })
        .await;
        match result {
            Ok(Ok(())) => {}
            Ok(Err(e)) => eprintln!("{}", tf("保存发送记录失败：{}", &[&e.to_string()])),
            Err(e) => eprintln!("{}", tf("保存发送记录后台任务失败：{}", &[&e.to_string()])),
        }
    }

    /// Mempool.space client for `network`, reusing the shared HTTP client
    /// (connection pool / TLS config) instead of building a new one per request.
    pub(crate) fn mempool_client(&self, network: BtcNetwork) -> crate::btc::MempoolClient {
        let base = self
            .inner
            .mempool_base_override
            .lock()
            .clone()
            .unwrap_or_else(|| network.api_base().to_string());
        crate::btc::MempoolClient::with_client(base, self.inner.http.clone())
    }

    #[cfg(test)]
    pub(crate) fn set_mempool_base_override(&self, base: Option<String>) {
        *self.inner.mempool_base_override.lock() = base;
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
            if tx.send(result).is_err() {
                // Receiver dropped: the caller cancelled or its window closed.
            }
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

    pub(crate) fn sol_secret_snapshot(&self) -> Result<(Zeroizing<[u8; 32]>, String)> {
        let guard = self.inner.wallet.lock();
        let w = guard.as_ref().ok_or(WalletError::Locked)?;
        Ok((w.sol_secret.clone(), w.sol_address.clone()))
    }

    /// Public EVM address of the unlocked wallet (sync, non-secret).
    pub fn current_evm_address(&self) -> Option<String> {
        self.inner
            .wallet
            .lock()
            .as_ref()
            .map(|w| w.evm_address.clone())
    }

    /// Public Solana address of the unlocked wallet (sync, non-secret).
    pub fn current_sol_address(&self) -> Option<String> {
        self.inner
            .wallet
            .lock()
            .as_ref()
            .map(|w| w.sol_address.clone())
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
        let sol_address = crate::solana::keys::derive_sol_address(&seed)?;
        Ok(WalletPreview {
            evm_address,
            btc_p2wpkh_mainnet: p2wpkh.address,
            btc_p2tr_mainnet: p2tr.address,
            sol_address,
        })
    }

    /// Create or import a wallet: validates the mnemonic, writes the encrypted
    /// keystore, then unlocks the wallet in memory.
    ///
    /// Refuses to overwrite an existing keystore so a wallet can never be
    /// clobbered accidentally; callers must use `reset_wallet` first.
    pub fn create_wallet(
        &self,
        mnemonic: Zeroizing<String>,
        passphrase: Zeroizing<String>,
        password: Zeroizing<String>,
    ) -> Task<()> {
        let inner = self.inner.clone();
        self.spawn_task(async move {
            let path = inner.keystore_path.clone();
            let unlocked = tokio::task::spawn_blocking(move || -> Result<UnlockedWallet> {
                if keystore::keystore_exists(&path) {
                    return Err(WalletError::InvalidData(
                        t("已存在本地钱包，请先解锁或重置钱包").into(),
                    ));
                }
                let parsed = mnemonic::validate(&mnemonic)?;
                let normalized = Zeroizing::new(mnemonic::normalize(&mnemonic));
                let seed = mnemonic::seed(&parsed, &passphrase);
                keystore::create_keystore(&path, &normalized, &passphrase, &password)?;
                let evm_secret = hd::derive_evm_secret(&seed)?;
                let evm_address = hd::evm_address_from_secret(&evm_secret)?;
                let sol_secret = crate::solana::keys::derive_sol_secret(&seed)?;
                let sol_address = crate::solana::keys::address_from_secret(&sol_secret);
                Ok(UnlockedWallet {
                    seed,
                    evm_secret,
                    evm_address,
                    sol_secret,
                    sol_address,
                })
            })
            .await
            .map_err(|e| WalletError::other(tf("后台任务失败：{}", &[&e.to_string()])))??;
            *inner.wallet.lock() = Some(unlocked);
            Ok(())
        })
    }

    /// Unlock an existing keystore with the local password.
    pub fn unlock(&self, password: Zeroizing<String>) -> Task<()> {
        let inner = self.inner.clone();
        self.spawn_task(async move {
            let path = inner.keystore_path.clone();
            let unlocked = tokio::task::spawn_blocking(move || -> Result<UnlockedWallet> {
                let decrypted = keystore::unlock_keystore(&path, &password)?;
                let parsed = mnemonic::validate(&decrypted.mnemonic)
                    .map_err(|_| WalletError::InvalidData(t("密钥库中的助记词无效").into()))?;
                let seed = mnemonic::seed(&parsed, &decrypted.passphrase);
                let evm_secret = hd::derive_evm_secret(&seed)?;
                let evm_address = hd::evm_address_from_secret(&evm_secret)?;
                let sol_secret = crate::solana::keys::derive_sol_secret(&seed)?;
                let sol_address = crate::solana::keys::address_from_secret(&sol_secret);
                Ok(UnlockedWallet {
                    seed,
                    evm_secret,
                    evm_address,
                    sol_secret,
                    sol_address,
                })
            })
            .await
            .map_err(|e| WalletError::other(tf("后台任务失败：{}", &[&e.to_string()])))??;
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

    /// Current interface language (defaults to Chinese).
    pub fn language(&self) -> Lang {
        Lang::from_setting(self.inner.settings.lock().language.as_deref())
    }

    /// Switch the interface language, apply it globally and persist it.
    pub fn set_language(&self, lang: Lang) {
        i18n::set(lang);
        {
            let mut s = self.inner.settings.lock();
            s.language = Some(lang.code().to_string());
        }
        self.schedule_persist_settings();
    }

    pub fn selected_btc_network(&self) -> BtcNetwork {
        self.inner
            .settings
            .lock()
            .selected_btc_network
            .unwrap_or(BtcNetwork::Mainnet)
    }

    pub fn set_selected_btc_network(&self, network: BtcNetwork) {
        {
            let mut s = self.inner.settings.lock();
            s.selected_btc_network = Some(network);
        }
        self.schedule_persist_settings();
    }

    pub fn selected_evm_chain(&self) -> EvmChain {
        self.inner
            .settings
            .lock()
            .selected_evm_chain
            .unwrap_or(EvmChain::EthMainnet)
    }

    pub fn set_selected_evm_chain(&self, chain: EvmChain) {
        {
            let mut s = self.inner.settings.lock();
            s.selected_evm_chain = Some(chain);
        }
        self.schedule_persist_settings();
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

    pub fn selected_sol_network(&self) -> SolNetwork {
        self.inner
            .settings
            .lock()
            .selected_sol_network
            .unwrap_or(SolNetwork::Mainnet)
    }

    pub fn set_selected_sol_network(&self, network: SolNetwork) {
        {
            let mut s = self.inner.settings.lock();
            s.selected_sol_network = Some(network);
        }
        self.schedule_persist_settings();
    }

    pub fn custom_sol_tokens(&self, network: SolNetwork) -> Vec<SolTokenInfo> {
        self.inner
            .settings
            .lock()
            .custom_sol_tokens
            .iter()
            .filter(|t| t.network == network)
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
        assert!(run(svc.create_wallet(
            Zeroizing::new("bad words".to_string()),
            Zeroizing::new(String::new()),
            Zeroizing::new("password123".to_string()),
        ))
        .is_err());
        assert!(!svc.has_wallet());

        run(svc.create_wallet(
            Zeroizing::new(PHRASE.to_string()),
            Zeroizing::new(String::new()),
            Zeroizing::new("password123".to_string()),
        ))
        .unwrap();
        assert!(svc.has_wallet());
        assert!(svc.is_unlocked());

        // A second create must not overwrite the existing keystore.
        assert!(run(svc.create_wallet(
            Zeroizing::new(PHRASE.to_string()),
            Zeroizing::new(String::new()),
            Zeroizing::new("another-password".to_string()),
        ))
        .is_err());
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

        assert!(run(svc.unlock(Zeroizing::new("wrong-password".to_string()))).is_err());
        assert!(!svc.is_unlocked());

        run(svc.unlock(Zeroizing::new("password123".to_string()))).unwrap();
        assert!(svc.is_unlocked());
        let (_, evm_addr2) = svc.evm_secret_snapshot().unwrap();
        assert_eq!(evm_addr2, evm_addr);

        // Re-open from disk: keystore exists and stays locked until password.
        drop(svc);
        let svc2 = WalletService::with_data_dir(dir.path().to_path_buf()).unwrap();
        assert!(svc2.has_wallet());
        assert!(!svc2.is_unlocked());
        run(svc2.unlock(Zeroizing::new("password123".to_string()))).unwrap();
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
        assert_eq!(svc.selected_evm_chain(), EvmChain::EthMainnet);
        svc.set_selected_evm_chain(EvmChain::BscTestnet);
        svc.set_selected_btc_network(BtcNetwork::Testnet4);
        // Persistence is scheduled asynchronously on the core runtime.
        let settings_path = dir.path().join("settings.json");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let loaded = Settings::load(&settings_path);
            if loaded.selected_evm_chain == Some(EvmChain::BscTestnet)
                && loaded.selected_btc_network == Some(BtcNetwork::Testnet4)
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "settings were not persisted in time"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn evm_add_custom_token_enforces_per_chain_cap() {
        use crate::config::MAX_CUSTOM_TOKENS_PER_CHAIN;
        use crate::evm::TokenInfo;

        let dir = tempfile::tempdir().unwrap();
        let mut settings = Settings::default();
        for i in 0..MAX_CUSTOM_TOKENS_PER_CHAIN {
            assert!(settings.add_custom_token(TokenInfo {
                chain: EvmChain::BscTestnet,
                address: format!("0x{:040x}", i + 1),
                symbol: format!("T{i}"),
                decimals: 18,
                builtin: false,
            }));
        }
        settings.save(&dir.path().join("settings.json")).unwrap();
        let svc = WalletService::with_data_dir(dir.path().to_path_buf()).unwrap();
        let err = run(svc.evm_add_custom_token(
            EvmChain::BscTestnet,
            format!("0x{}", "ab".repeat(20)),
            Some("OVER".into()),
        ))
        .unwrap_err();
        assert!(err.to_string().contains("上限"));
    }
}
