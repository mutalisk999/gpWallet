use std::str::FromStr;

use bitcoin::bip32::{DerivationPath, Xpriv};
use bitcoin::secp256k1::{Secp256k1, SecretKey};
use bitcoin::{Address, CompressedPublicKey, Network};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{Result, WalletError};
use crate::i18n::tf;

/// The four single-signature BTC address formats supported by the wallet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BtcAddressType {
    P2pkh,
    P2shP2wpkh,
    P2wpkh,
    P2tr,
}

impl BtcAddressType {
    pub const ALL: [BtcAddressType; 4] = [
        BtcAddressType::P2pkh,
        BtcAddressType::P2shP2wpkh,
        BtcAddressType::P2wpkh,
        BtcAddressType::P2tr,
    ];

    /// BIP purpose number used in the derivation path.
    pub fn purpose(self) -> u32 {
        match self {
            BtcAddressType::P2pkh => 44,
            BtcAddressType::P2shP2wpkh => 49,
            BtcAddressType::P2wpkh => 84,
            BtcAddressType::P2tr => 86,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BtcAddressType::P2pkh => "Legacy (P2PKH)",
            BtcAddressType::P2shP2wpkh => "Nested SegWit (P2SH-P2WPKH)",
            BtcAddressType::P2wpkh => "Native SegWit (P2WPKH)",
            BtcAddressType::P2tr => "Taproot (P2TR)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            BtcAddressType::P2pkh => "P2PKH",
            BtcAddressType::P2shP2wpkh => "P2SH-P2WPKH",
            BtcAddressType::P2wpkh => "P2WPKH",
            BtcAddressType::P2tr => "P2TR",
        }
    }
}

/// Public data for one derived BTC address (no secret material).
#[derive(Clone, Debug)]
pub struct DerivedBtcAddress {
    pub kind: BtcAddressType,
    pub address: String,
    pub script_pubkey: Vec<u8>,
    /// Redeem script for P2SH-P2WPKH (`OP_0 <20-byte hash>`).
    pub redeem_script: Option<Vec<u8>>,
    /// 33-byte compressed public key.
    pub pubkey: [u8; 33],
    /// x-only internal key for P2TR.
    pub internal_key: Option<[u8; 32]>,
}

fn coin_type(network: Network) -> u32 {
    if network == Network::Bitcoin {
        0
    } else {
        1
    }
}

fn btc_path(
    network: Network,
    kind: BtcAddressType,
    change: bool,
    index: u32,
) -> Result<DerivationPath> {
    let branch = if change { 1 } else { 0 };
    let path = format!(
        "m/{}'/{}'/0'/{branch}/{index}",
        kind.purpose(),
        coin_type(network)
    );
    DerivationPath::from_str(&path)
        .map_err(|e| WalletError::other(tf("派生路径错误：{}", &[&e.to_string()])))
}

/// Master key fingerprint for PSBT `bip32_derivation` / `tap_key_origins` metadata.
pub fn btc_master_fingerprint(
    seed: &[u8; 64],
    network: Network,
) -> Result<bitcoin::bip32::Fingerprint> {
    let secp = Secp256k1::new();
    let master = Xpriv::new_master(network, seed)
        .map_err(|e| WalletError::other(tf("主密钥派生失败：{}", &[&e.to_string()])))?;
    Ok(master.fingerprint(&secp))
}

/// Full BIP32 key source (master fingerprint + path) for a BTC address.
pub fn btc_key_source(
    seed: &[u8; 64],
    network: Network,
    kind: BtcAddressType,
    change: bool,
    index: u32,
) -> Result<bitcoin::bip32::KeySource> {
    let fingerprint = btc_master_fingerprint(seed, network)?;
    let path = btc_path(network, kind, change, index)?;
    Ok((fingerprint, path))
}

/// Derive the raw 32-byte private key for an explicit BIP32 path from the seed.
pub fn derive_secret_for_path(
    seed: &[u8; 64],
    network: Network,
    path: &DerivationPath,
) -> Result<Zeroizing<[u8; 32]>> {
    let secp = Secp256k1::new();
    let master = Xpriv::new_master(network, seed)
        .map_err(|e| WalletError::other(tf("主密钥派生失败：{}", &[&e.to_string()])))?;
    let child = master
        .derive_priv(&secp, path)
        .map_err(|e| WalletError::other(tf("子密钥派生失败：{}", &[&e.to_string()])))?;
    secret_from_xpriv(&child)
}

fn derive_child_xpriv(
    seed: &[u8; 64],
    network: Network,
    kind: BtcAddressType,
    change: bool,
    index: u32,
) -> Result<Xpriv> {
    let secp = Secp256k1::new();
    let master = Xpriv::new_master(network, seed)
        .map_err(|e| WalletError::other(tf("主密钥派生失败：{}", &[&e.to_string()])))?;
    let path = btc_path(network, kind, change, index)?;
    master
        .derive_priv(&secp, &path)
        .map_err(|e| WalletError::other(tf("子密钥派生失败：{}", &[&e.to_string()])))
}

fn secret_from_xpriv(xpriv: &Xpriv) -> Result<Zeroizing<[u8; 32]>> {
    Ok(Zeroizing::new(xpriv.private_key.secret_bytes()))
}

/// Derive the private key (32 bytes) for a BTC address.
pub fn derive_btc_secret(
    seed: &[u8; 64],
    network: Network,
    kind: BtcAddressType,
    change: bool,
    index: u32,
) -> Result<Zeroizing<[u8; 32]>> {
    let child = derive_child_xpriv(seed, network, kind, change, index)?;
    secret_from_xpriv(&child)
}

/// Derive the public address data for a BTC address.
pub fn derive_btc_address(
    seed: &[u8; 64],
    network: Network,
    kind: BtcAddressType,
    change: bool,
    index: u32,
) -> Result<DerivedBtcAddress> {
    let child = derive_child_xpriv(seed, network, kind, change, index)?;
    let secp = Secp256k1::new();
    let pubkey = child.private_key.public_key(&secp);
    let cpk = CompressedPublicKey(pubkey);
    let pubkey_bytes = cpk.to_bytes();

    let (address, redeem_script, internal_key) = match kind {
        BtcAddressType::P2pkh => (Address::p2pkh(cpk, network), None, None),
        BtcAddressType::P2shP2wpkh => {
            let redeem = Address::p2wpkh(&cpk, network).script_pubkey().to_bytes();
            (Address::p2shwpkh(&cpk, network), Some(redeem), None)
        }
        BtcAddressType::P2wpkh => (Address::p2wpkh(&cpk, network), None, None),
        BtcAddressType::P2tr => {
            let (xonly, _parity) = pubkey.x_only_public_key();
            let addr = Address::p2tr(&secp, xonly, None, network);
            (addr, None, Some(xonly.serialize()))
        }
    };

    Ok(DerivedBtcAddress {
        kind,
        address: address.to_string(),
        script_pubkey: address.script_pubkey().to_bytes(),
        redeem_script,
        pubkey: pubkey_bytes,
        internal_key,
    })
}

/// Parse a secp256k1 secret key from raw 32 bytes (for PSBT signing).
pub fn secret_key_from_bytes(bytes: &[u8; 32]) -> Result<SecretKey> {
    SecretKey::from_slice(bytes).map_err(|_| WalletError::Crypto)
}

// ---------------------------------------------------------------------------
// EVM
// ---------------------------------------------------------------------------

fn evm_child_xpriv(seed: &[u8; 64]) -> Result<Xpriv> {
    let secp = Secp256k1::new();
    let master = Xpriv::new_master(Network::Bitcoin, seed)
        .map_err(|e| WalletError::other(tf("主密钥派生失败：{}", &[&e.to_string()])))?;
    let path = DerivationPath::from_str("m/44'/60'/0'/0/0")
        .map_err(|e| WalletError::other(tf("派生路径错误：{}", &[&e.to_string()])))?;
    master
        .derive_priv(&secp, &path)
        .map_err(|e| WalletError::other(tf("子密钥派生失败：{}", &[&e.to_string()])))
}

/// EVM private key (32 bytes) at `m/44'/60'/0'/0/0`, shared by all EVM chains.
pub fn derive_evm_secret(seed: &[u8; 64]) -> Result<Zeroizing<[u8; 32]>> {
    let child = evm_child_xpriv(seed)?;
    secret_from_xpriv(&child)
}

/// EIP-55 checksummed EVM address for the wallet's single EVM account.
pub fn derive_evm_address(seed: &[u8; 64]) -> Result<String> {
    let secret = derive_evm_secret(seed)?;
    evm_address_from_secret(&secret)
}

/// Convert a raw EVM private key to a checksummed address via alloy.
pub fn evm_address_from_secret(secret: &[u8; 32]) -> Result<String> {
    use alloy::signers::local::PrivateKeySigner;

    let signer = PrivateKeySigner::from_slice(secret).map_err(|_| WalletError::Crypto)?;
    Ok(signer.address().to_checksum(None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mnemonic;

    const ABANDON: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    fn seed_of(pass: &str) -> Zeroizing<[u8; 64]> {
        mnemonic::seed_from_phrase(ABANDON, pass).unwrap()
    }

    #[test]
    fn btc_mainnet_reference_addresses() {
        let seed = seed_of("");
        // BIP44 / BIP49 / BIP84 / BIP86 reference vectors for the "abandon ... about" mnemonic.
        let cases = [
            (BtcAddressType::P2pkh, "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA"),
            (
                BtcAddressType::P2shP2wpkh,
                "37VucYSaXLCAsxYyAPfbSi9eh4iEcbShgf",
            ),
            (
                BtcAddressType::P2wpkh,
                "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu",
            ),
            (
                BtcAddressType::P2tr,
                "bc1p5cyxnuxmeuwuvkwfem96lqzszd02n6xdcjrs20cac6yqjjwudpxqkedrcr",
            ),
        ];
        for (kind, expected) in cases {
            let d = derive_btc_address(&seed, Network::Bitcoin, kind, false, 0).unwrap();
            assert_eq!(d.address, expected, "{kind:?}");
        }
    }

    #[test]
    fn btc_testnet_uses_coin_type_one() {
        let seed = seed_of("");
        let main =
            derive_btc_address(&seed, Network::Bitcoin, BtcAddressType::P2wpkh, false, 0).unwrap();
        let test =
            derive_btc_address(&seed, Network::Testnet4, BtcAddressType::P2wpkh, false, 0).unwrap();
        assert_ne!(main.address, test.address);
        assert!(test.address.starts_with("tb1q"));
        let tap =
            derive_btc_address(&seed, Network::Testnet4, BtcAddressType::P2tr, false, 0).unwrap();
        assert!(tap.address.starts_with("tb1p"));
        let legacy =
            derive_btc_address(&seed, Network::Testnet4, BtcAddressType::P2pkh, false, 0).unwrap();
        assert!(legacy.address.starts_with('m') || legacy.address.starts_with('n'));
    }

    #[test]
    fn passphrase_changes_addresses() {
        let a = derive_btc_address(
            &seed_of(""),
            Network::Bitcoin,
            BtcAddressType::P2wpkh,
            false,
            0,
        )
        .unwrap();
        let b = derive_btc_address(
            &seed_of("secret"),
            Network::Bitcoin,
            BtcAddressType::P2wpkh,
            false,
            0,
        )
        .unwrap();
        assert_ne!(a.address, b.address);
        assert_ne!(
            derive_evm_address(&seed_of("")).unwrap(),
            derive_evm_address(&seed_of("secret")).unwrap()
        );
    }

    #[test]
    fn change_branch_differs() {
        let seed = seed_of("");
        for kind in BtcAddressType::ALL {
            let recv = derive_btc_address(&seed, Network::Bitcoin, kind, false, 0).unwrap();
            let change = derive_btc_address(&seed, Network::Bitcoin, kind, true, 0).unwrap();
            assert_ne!(recv.address, change.address);
        }
    }

    #[test]
    fn evm_reference_address() {
        let seed = seed_of("");
        let addr = derive_evm_address(&seed).unwrap();
        assert_eq!(addr, "0x9858EfFD232B4033E47d90003D41EC34EcaEda94");
    }

    #[test]
    fn secret_matches_address() {
        let seed = seed_of("");
        for kind in BtcAddressType::ALL {
            let secret = derive_btc_secret(&seed, Network::Bitcoin, kind, false, 0).unwrap();
            let sk = secret_key_from_bytes(&secret).unwrap();
            let secp = Secp256k1::new();
            let pk = bitcoin::secp256k1::PublicKey::from_secret_key(&secp, &sk);
            let cpk = CompressedPublicKey(pk);
            let published = derive_btc_address(&seed, Network::Bitcoin, kind, false, 0).unwrap();
            assert_eq!(cpk.to_bytes(), published.pubkey);
        }
    }
}
