use serde::{Deserialize, Serialize};

/// EVM chains supported by the wallet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EvmChain {
    EthMainnet,
    EthSepolia,
    BscMainnet,
    BscTestnet,
}

impl EvmChain {
    pub const ALL: [EvmChain; 4] = [
        EvmChain::EthMainnet,
        EvmChain::EthSepolia,
        EvmChain::BscMainnet,
        EvmChain::BscTestnet,
    ];

    pub fn chain_id(self) -> u64 {
        match self {
            EvmChain::EthMainnet => 1,
            EvmChain::EthSepolia => 11155111,
            EvmChain::BscMainnet => 56,
            EvmChain::BscTestnet => 97,
        }
    }

    pub fn from_chain_id(id: u64) -> Option<EvmChain> {
        EvmChain::ALL.into_iter().find(|c| c.chain_id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            EvmChain::EthMainnet => "Ethereum 主网",
            EvmChain::EthSepolia => "Ethereum Sepolia 测试网",
            EvmChain::BscMainnet => "BNB Smart Chain 主网",
            EvmChain::BscTestnet => "BNB Smart Chain 测试网",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            EvmChain::EthMainnet => "ETH 主网",
            EvmChain::EthSepolia => "Sepolia",
            EvmChain::BscMainnet => "BSC 主网",
            EvmChain::BscTestnet => "BSC 测试网",
        }
    }

    pub fn native_symbol(self) -> &'static str {
        match self {
            EvmChain::EthMainnet => "ETH",
            EvmChain::EthSepolia => "SepoliaETH",
            EvmChain::BscMainnet => "BNB",
            EvmChain::BscTestnet => "tBNB",
        }
    }

    pub fn native_decimals(self) -> u8 {
        18
    }

    pub fn is_testnet(self) -> bool {
        matches!(self, EvmChain::EthSepolia | EvmChain::BscTestnet)
    }

    pub fn explorer_tx_url(self, txid: &str) -> String {
        match self {
            EvmChain::EthMainnet => format!("https://etherscan.io/tx/{txid}"),
            EvmChain::EthSepolia => format!("https://sepolia.etherscan.io/tx/{txid}"),
            EvmChain::BscMainnet => format!("https://bscscan.com/tx/{txid}"),
            EvmChain::BscTestnet => format!("https://testnet.bscscan.com/tx/{txid}"),
        }
    }

    pub fn explorer_address_url(self, address: &str) -> String {
        match self {
            EvmChain::EthMainnet => format!("https://etherscan.io/address/{address}"),
            EvmChain::EthSepolia => format!("https://sepolia.etherscan.io/address/{address}"),
            EvmChain::BscMainnet => format!("https://bscscan.com/address/{address}"),
            EvmChain::BscTestnet => format!("https://testnet.bscscan.com/address/{address}"),
        }
    }

    /// Last-resort public RPCs used when chainlist.org is unreachable.
    pub fn fallback_rpcs(self) -> &'static [&'static str] {
        match self {
            EvmChain::EthMainnet => &[
                "https://ethereum-rpc.publicnode.com",
                "https://eth.llamarpc.com",
                "https://1rpc.io/eth",
            ],
            EvmChain::EthSepolia => &[
                "https://ethereum-sepolia-rpc.publicnode.com",
                "https://1rpc.io/sepolia",
                "https://rpc.sepolia.org",
            ],
            EvmChain::BscMainnet => &[
                "https://bsc-dataseed.bnbchain.org",
                "https://bsc-rpc.publicnode.com",
                "https://bsc-dataseed1.defibit.io",
            ],
            EvmChain::BscTestnet => &[
                "https://bsc-testnet-rpc.publicnode.com",
                "https://data-seed-prebsc-1-s1.bnbchain.org:8545",
                "https://bsc-testnet.drpc.org",
            ],
        }
    }

    /// Testnet faucet links shown in the UI.
    pub fn faucet_urls(self) -> &'static [&'static str] {
        match self {
            EvmChain::EthMainnet | EvmChain::BscMainnet => &[],
            EvmChain::EthSepolia => &[
                "https://cloud.google.com/application/web3/faucet/ethereum/sepolia",
                "https://www.alchemy.com/faucets/ethereum-sepolia",
            ],
            EvmChain::BscTestnet => &["https://testnet.bnbchain.org/faucet-smart"],
        }
    }

    pub fn all_chain_ids() -> [u64; 4] {
        [1, 11155111, 56, 97]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_ids_roundtrip() {
        for c in EvmChain::ALL {
            assert_eq!(EvmChain::from_chain_id(c.chain_id()), Some(c));
        }
        assert_eq!(EvmChain::from_chain_id(999), None);
    }
}
