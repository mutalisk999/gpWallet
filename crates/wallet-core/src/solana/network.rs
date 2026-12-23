use serde::{Deserialize, Serialize};

/// Solana networks supported by the wallet.
///
/// Each cluster is pinned by its genesis hash (see [`SolNetwork::genesis_hash`])
/// and ships with built-in public RPC endpoints ([`SolNetwork::rpc_candidates`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SolNetwork {
    Mainnet,
    Devnet,
}

impl SolNetwork {
    pub const ALL: [SolNetwork; 2] = [SolNetwork::Mainnet, SolNetwork::Devnet];

    pub fn label(self) -> &'static str {
        match self {
            SolNetwork::Mainnet => "Solana 主网",
            SolNetwork::Devnet => "Solana Devnet 测试网",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            SolNetwork::Mainnet => "Solana",
            SolNetwork::Devnet => "Solana Devnet",
        }
    }

    pub fn native_symbol(self) -> &'static str {
        "SOL"
    }

    pub fn native_decimals(self) -> u8 {
        9
    }

    pub fn is_testnet(self) -> bool {
        matches!(self, SolNetwork::Devnet)
    }

    pub fn explorer_tx_url(self, signature: &str) -> String {
        match self {
            SolNetwork::Mainnet => format!("https://solscan.io/tx/{signature}"),
            SolNetwork::Devnet => format!("https://solscan.io/tx/{signature}?cluster=devnet"),
        }
    }

    pub fn explorer_address_url(self, address: &str) -> String {
        match self {
            SolNetwork::Mainnet => format!("https://solscan.io/account/{address}"),
            SolNetwork::Devnet => {
                format!("https://solscan.io/account/{address}?cluster=devnet")
            }
        }
    }

    /// Public RPC endpoints used in order; the first one that passes the
    /// genesis-hash check is cached for the session.
    pub fn rpc_candidates(self) -> &'static [&'static str] {
        match self {
            SolNetwork::Mainnet => &[
                "https://api.mainnet-beta.solana.com",
                "https://solana-rpc.publicnode.com",
                "https://solana.api.onfinality.io/public",
            ],
            SolNetwork::Devnet => &[
                "https://api.devnet.solana.com",
                "https://rpc.ankr.com/solana_devnet",
            ],
        }
    }

    /// Testnet faucet links shown in the UI.
    pub fn faucet_urls(self) -> &'static [&'static str] {
        match self {
            SolNetwork::Mainnet => &[],
            SolNetwork::Devnet => &["https://faucet.solana.com/"],
        }
    }

    /// Genesis hash used to make sure an RPC endpoint serves the expected cluster.
    pub fn genesis_hash(self) -> &'static str {
        match self {
            SolNetwork::Mainnet => "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
            SolNetwork::Devnet => "EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genesis_hashes_and_rpcs_are_well_formed() {
        for network in SolNetwork::ALL {
            let bytes = bs58::decode(network.genesis_hash())
                .into_vec()
                .expect("valid base58 genesis hash");
            assert_eq!(bytes.len(), 32);
            for url in network.rpc_candidates() {
                assert!(url.starts_with("https://"));
            }
        }
        assert!(SolNetwork::Mainnet.rpc_candidates().len() >= 2);
        assert!(SolNetwork::Devnet.is_testnet());
        assert!(!SolNetwork::Mainnet.is_testnet());
    }
}
