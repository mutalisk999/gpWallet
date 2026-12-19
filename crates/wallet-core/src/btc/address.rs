use std::str::FromStr;

use bitcoin::address::NetworkChecked;
use bitcoin::{Address, Network};
use serde::{Deserialize, Serialize};

use crate::error::{Result, WalletError};
use crate::i18n::{t, tf};

/// BTC networks supported by the wallet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BtcNetwork {
    Mainnet,
    Testnet4,
}

impl BtcNetwork {
    pub const ALL: [BtcNetwork; 2] = [BtcNetwork::Mainnet, BtcNetwork::Testnet4];

    pub fn network(self) -> Network {
        match self {
            BtcNetwork::Mainnet => Network::Bitcoin,
            BtcNetwork::Testnet4 => Network::Testnet4,
        }
    }

    /// mempool.space REST base URL (no trailing slash).
    pub fn api_base(self) -> &'static str {
        match self {
            BtcNetwork::Mainnet => "https://mempool.space/api",
            BtcNetwork::Testnet4 => "https://mempool.space/testnet4/api",
        }
    }

    pub fn explorer_tx_url(self, txid: &str) -> String {
        match self {
            BtcNetwork::Mainnet => format!("https://mempool.space/tx/{txid}"),
            BtcNetwork::Testnet4 => format!("https://mempool.space/testnet4/tx/{txid}"),
        }
    }

    pub fn explorer_address_url(self, address: &str) -> String {
        match self {
            BtcNetwork::Mainnet => format!("https://mempool.space/address/{address}"),
            BtcNetwork::Testnet4 => format!("https://mempool.space/testnet4/address/{address}"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BtcNetwork::Mainnet => "主网",
            BtcNetwork::Testnet4 => "Testnet4",
        }
    }

    pub fn is_testnet(self) -> bool {
        self != BtcNetwork::Mainnet
    }

    /// BIP44 coin type: 0' on mainnet, 1' on testnet.
    pub fn coin_type(self) -> u32 {
        if self.is_testnet() {
            1
        } else {
            0
        }
    }

    /// Native unit name.
    pub fn native_symbol(self) -> &'static str {
        "BTC"
    }
}

/// Parse and validate a BTC address for the given network.
pub fn parse_address(input: &str, network: BtcNetwork) -> Result<Address<NetworkChecked>> {
    let trimmed = input.trim();
    let addr = Address::from_str(trimmed)
        .map_err(|e| WalletError::InvalidAddress(tf("无法解析地址：{}", &[&e.to_string()])))?;
    addr.require_network(network.network())
        .map_err(|_| WalletError::InvalidAddress(t("地址不属于当前网络").into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_cross_network_addresses() {
        let main = "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu";
        assert!(parse_address(main, BtcNetwork::Mainnet).is_ok());
        assert!(parse_address(main, BtcNetwork::Testnet4).is_err());
        assert!(parse_address("not-an-address", BtcNetwork::Mainnet).is_err());
    }

    #[test]
    fn coin_types() {
        assert_eq!(BtcNetwork::Mainnet.coin_type(), 0);
        assert_eq!(BtcNetwork::Testnet4.coin_type(), 1);
    }
}
