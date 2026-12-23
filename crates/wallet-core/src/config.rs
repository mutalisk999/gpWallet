use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::btc::BtcNetwork;
use crate::error::Result;
use crate::evm::chainlist::ChainlistData;
use crate::evm::{EvmChain, TokenInfo};
use crate::solana::{SolNetwork, SolTokenInfo};
use crate::storage;

const SETTINGS_VERSION: u32 = 1;
/// Maximum number of user-imported tokens per chain/network. Bounds the number
/// of concurrent balance calls each asset refresh fans out to the RPC.
pub const MAX_CUSTOM_TOKENS_PER_CHAIN: usize = 50;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChainlistCache {
    pub fetched_at: u64,
    pub data: ChainlistData,
}

/// User settings persisted in `settings.json`. No secret material.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub version: u32,
    /// Interface language code ("zh" or "en"); missing means Chinese.
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub selected_btc_network: Option<BtcNetwork>,
    #[serde(default)]
    pub selected_evm_chain: Option<EvmChain>,
    /// RPC chosen per chain (either auto-selected fastest or user override).
    #[serde(default)]
    pub selected_rpc: HashMap<EvmChain, String>,
    /// User-specified RPC overrides (take precedence over automatic selection).
    #[serde(default)]
    pub custom_rpc: HashMap<EvmChain, String>,
    #[serde(default)]
    pub custom_tokens: Vec<TokenInfo>,
    #[serde(default)]
    pub chainlist_cache: Option<ChainlistCache>,
    #[serde(default)]
    pub selected_sol_network: Option<SolNetwork>,
    /// Solana RPC chosen per network (auto-selected fastest or user override).
    #[serde(default)]
    pub selected_sol_rpc: HashMap<SolNetwork, String>,
    /// User-specified Solana RPC overrides (take precedence over automatic selection).
    #[serde(default)]
    pub custom_sol_rpc: HashMap<SolNetwork, String>,
    #[serde(default)]
    pub custom_sol_tokens: Vec<SolTokenInfo>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            language: None,
            selected_btc_network: Some(BtcNetwork::Mainnet),
            selected_evm_chain: Some(EvmChain::EthMainnet),
            selected_rpc: HashMap::new(),
            custom_rpc: HashMap::new(),
            custom_tokens: Vec::new(),
            chainlist_cache: None,
            selected_sol_network: Some(SolNetwork::Mainnet),
            selected_sol_rpc: HashMap::new(),
            custom_sol_rpc: HashMap::new(),
            custom_sol_tokens: Vec::new(),
        }
    }
}

impl Settings {
    /// Load settings; missing or corrupt files fall back to defaults.
    pub fn load(path: &Path) -> Self {
        match storage::read_json::<Settings>(path) {
            Ok(Some(s)) if s.version == SETTINGS_VERSION => s,
            _ => Self::default(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        storage::write_json(path, self)
    }

    /// The RPC URL to use for a chain, if one has been chosen.
    pub fn rpc_for(&self, chain: EvmChain) -> Option<String> {
        self.custom_rpc
            .get(&chain)
            .or_else(|| self.selected_rpc.get(&chain))
            .cloned()
    }

    /// Candidate RPC URLs for a chain: cached chainlist entries followed by fallbacks.
    pub fn rpc_candidates(&self, chain: EvmChain) -> Vec<String> {
        // HashSet keeps deduplication O(n) instead of scanning the output list
        // for every chainlist entry (this runs on the UI thread in settings).
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        let mut out: Vec<String> = Vec::new();
        if let Some(cache) = &self.chainlist_cache {
            if let Some(urls) = cache.data.rpcs.get(&chain.chain_id()) {
                for u in urls {
                    if seen.insert(u.as_str()) {
                        out.push(u.clone());
                    }
                }
            }
        }
        for u in chain.fallback_rpcs() {
            if seen.insert(u) {
                out.push(u.to_string());
            }
        }
        out
    }

    pub fn faucets_for(&self, chain: EvmChain) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if let Some(cache) = &self.chainlist_cache {
            if let Some(f) = cache.data.faucets.get(&chain.chain_id()) {
                out.extend(f.iter().cloned());
            }
        }
        if out.is_empty() {
            out.extend(chain.faucet_urls().iter().map(|s| s.to_string()));
        }
        out
    }

    /// The Solana RPC URL to use for a network, if one has been chosen.
    pub fn sol_rpc_for(&self, network: SolNetwork) -> Option<String> {
        self.custom_sol_rpc
            .get(&network)
            .or_else(|| self.selected_sol_rpc.get(&network))
            .cloned()
    }

    /// Solana RPC candidates: custom override, selected endpoint, then built-ins.
    pub fn sol_rpc_candidates(&self, network: SolNetwork) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if let Some(url) = self.custom_sol_rpc.get(&network) {
            out.push(url.clone());
        }
        if let Some(url) = self.selected_sol_rpc.get(&network) {
            if !out.iter().any(|u| u == url) {
                out.push(url.clone());
            }
        }
        for url in network.rpc_candidates() {
            if !out.iter().any(|u| u == url) {
                out.push(url.to_string());
            }
        }
        out
    }

    pub fn sol_faucets_for(&self, network: SolNetwork) -> Vec<String> {
        network
            .faucet_urls()
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    pub fn add_custom_sol_token(&mut self, token: SolTokenInfo) -> bool {
        if self
            .custom_sol_tokens
            .iter()
            .any(|t| t.key() == token.key())
        {
            return false;
        }
        if self.custom_sol_token_count(token.network) >= MAX_CUSTOM_TOKENS_PER_CHAIN {
            return false;
        }
        self.custom_sol_tokens.push(token);
        true
    }

    pub fn custom_sol_token_count(&self, network: SolNetwork) -> usize {
        self.custom_sol_tokens
            .iter()
            .filter(|t| t.network == network)
            .count()
    }

    pub fn remove_custom_sol_token(&mut self, network: SolNetwork, mint: &str) -> bool {
        let before = self.custom_sol_tokens.len();
        self.custom_sol_tokens
            .retain(|t| !(t.network == network && t.mint == mint));
        self.custom_sol_tokens.len() != before
    }

    pub fn add_custom_token(&mut self, token: TokenInfo) -> bool {
        let key = token.key();
        if self.custom_tokens.iter().any(|t| t.key() == key) {
            return false;
        }
        if self.custom_token_count(token.chain) >= MAX_CUSTOM_TOKENS_PER_CHAIN {
            return false;
        }
        self.custom_tokens.push(token);
        true
    }

    pub fn custom_token_count(&self, chain: EvmChain) -> usize {
        self.custom_tokens
            .iter()
            .filter(|t| t.chain == chain)
            .count()
    }

    pub fn remove_custom_token(&mut self, chain: EvmChain, address: &str) -> bool {
        let before = self.custom_tokens.len();
        let lower = address.to_ascii_lowercase();
        self.custom_tokens
            .retain(|t| !(t.chain == chain && t.address.to_ascii_lowercase() == lower));
        self.custom_tokens.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_missing_or_corrupt_returns_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let s = Settings::load(&path);
        assert_eq!(s.selected_btc_network, Some(BtcNetwork::Mainnet));
        std::fs::write(&path, b"{ not json").unwrap();
        let s = Settings::load(&path);
        assert_eq!(s.selected_evm_chain, Some(EvmChain::EthMainnet));
    }

    #[test]
    fn save_and_load_roundtrip_including_rpc_and_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut s = Settings {
            selected_btc_network: Some(BtcNetwork::Testnet4),
            selected_evm_chain: Some(EvmChain::BscTestnet),
            ..Settings::default()
        };
        s.selected_rpc
            .insert(EvmChain::BscTestnet, "https://rpc.example.com".into());
        s.custom_rpc
            .insert(EvmChain::EthMainnet, "https://my.rpc".into());
        let tok = TokenInfo {
            chain: EvmChain::BscTestnet,
            address: "0x1111111111111111111111111111111111111111".into(),
            symbol: "TST".into(),
            decimals: 18,
            builtin: false,
        };
        assert!(s.add_custom_token(tok.clone()));
        assert!(!s.add_custom_token(tok));
        s.save(&path).unwrap();

        let loaded = Settings::load(&path);
        assert_eq!(loaded.selected_btc_network, Some(BtcNetwork::Testnet4));
        assert_eq!(loaded.selected_evm_chain, Some(EvmChain::BscTestnet));
        assert_eq!(
            loaded.rpc_for(EvmChain::BscTestnet).as_deref(),
            Some("https://rpc.example.com")
        );
        assert_eq!(
            loaded.rpc_for(EvmChain::EthMainnet).as_deref(),
            Some("https://my.rpc")
        );
        assert_eq!(loaded.custom_tokens.len(), 1);
        assert_eq!(loaded.custom_tokens[0].symbol, "TST");

        let mut loaded = loaded;
        assert!(loaded.remove_custom_token(
            EvmChain::BscTestnet,
            "0x1111111111111111111111111111111111111111"
        ));
        assert!(loaded.custom_tokens.is_empty());
    }

    #[test]
    fn language_setting_defaults_to_chinese_and_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, b"{}").unwrap();
        let l = Settings::load(&path);
        assert_eq!(l.language, None);
        let s = Settings {
            language: Some("en".into()),
            ..Settings::default()
        };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path).language.as_deref(), Some("en"));
    }

    #[test]
    fn rpc_candidates_include_chainlist_then_fallbacks() {
        let mut s = Settings::default();
        let mut data = ChainlistData::default();
        data.rpcs.insert(1, vec!["https://cl.example.com".into()]);
        s.chainlist_cache = Some(ChainlistCache {
            fetched_at: 0,
            data,
        });
        let c = s.rpc_candidates(EvmChain::EthMainnet);
        assert_eq!(c[0], "https://cl.example.com");
        assert!(c.contains(&"https://ethereum-rpc.publicnode.com".to_string()));
    }
}
