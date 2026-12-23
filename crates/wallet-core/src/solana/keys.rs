use ed25519_dalek::{Signer, SigningKey};
use hmac::{Hmac, Mac};
use sha2::Sha512;
use zeroize::Zeroizing;

use crate::error::{Result, WalletError};
use crate::i18n::tf;

type HmacSha512 = Hmac<Sha512>;

const HARDENED: u32 = 0x8000_0000;

/// Account path shared with Phantom / Solflare: `m/44'/501'/0'/0'`.
const SOL_DERIVATION_PATH: [u32; 4] = [44, 501, 0, 0];

fn hmac_master(seed: &[u8]) -> Result<(Zeroizing<[u8; 32]>, [u8; 32])> {
    let mut mac = HmacSha512::new_from_slice(b"ed25519 seed")
        .map_err(|e| WalletError::other(tf("主密钥派生失败：{}", &[&e.to_string()])))?;
    mac.update(seed);
    let bytes = mac.finalize().into_bytes();
    let mut key = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(&bytes[..32]);
    let mut chain_code = [0u8; 32];
    chain_code.copy_from_slice(&bytes[32..]);
    Ok((key, chain_code))
}

fn hmac_hardened_child(
    key: &[u8; 32],
    chain_code: &[u8; 32],
    index: u32,
) -> Result<(Zeroizing<[u8; 32]>, [u8; 32])> {
    let mut mac = HmacSha512::new_from_slice(chain_code)
        .map_err(|e| WalletError::other(tf("子密钥派生失败：{}", &[&e.to_string()])))?;
    mac.update(&[0u8]);
    mac.update(key);
    mac.update(&(index | HARDENED).to_be_bytes());
    let bytes = mac.finalize().into_bytes();
    let mut child_key = Zeroizing::new([0u8; 32]);
    child_key.copy_from_slice(&bytes[..32]);
    let mut child_chain = [0u8; 32];
    child_chain.copy_from_slice(&bytes[32..]);
    Ok((child_key, child_chain))
}

/// SLIP-0010 ed25519 private key for the wallet's Solana account.
pub fn derive_sol_secret(seed: &[u8; 64]) -> Result<Zeroizing<[u8; 32]>> {
    let (mut key, mut chain_code) = hmac_master(seed)?;
    for index in SOL_DERIVATION_PATH {
        let (next_key, next_chain) = hmac_hardened_child(&key, &chain_code, index)?;
        key = next_key;
        chain_code = next_chain;
    }
    Ok(key)
}

/// Base58 address for a 32-byte ed25519 secret seed.
pub fn address_from_secret(secret: &[u8; 32]) -> String {
    bs58::encode(verifying_key(secret)).into_string()
}

/// 32-byte ed25519 public key for a secret seed.
pub fn verifying_key(secret: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(secret).verifying_key().to_bytes()
}

/// Detached ed25519 signature over an arbitrary message.
pub fn sign_message(secret: &[u8; 32], message: &[u8]) -> [u8; 64] {
    SigningKey::from_bytes(secret).sign(message).to_bytes()
}

pub fn derive_sol_address(seed: &[u8; 64]) -> Result<String> {
    let secret = derive_sol_secret(seed)?;
    Ok(address_from_secret(&secret))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slip10_reference_vectors() {
        // SLIP-0010 ed25519 test vector 1.
        let seed = hex::decode("000102030405060708090a0b0c0d0e0f").unwrap();
        let (key, chain) = hmac_master(&seed).unwrap();
        assert_eq!(
            hex::encode(&chain[..]),
            "90046a93de5380a72b5e45010748567d5ea02bbf6522f979e05c0d8d8ca9fffb"
        );
        assert_eq!(
            hex::encode(&key[..]),
            "2b4be7f19ee27bbf30c667b642d5f4aa69fd169872f8fc3059c08ebae2eb19e7"
        );
        assert_eq!(
            hex::encode(verifying_key(&key)),
            "a4b2856bfec510abab89753fac1ac0e1112364e7d250545963f135f2a33188ed"
        );

        let (child, child_chain) = hmac_hardened_child(&key, &chain, 0).unwrap();
        assert_eq!(
            hex::encode(&child_chain[..]),
            "8b59aa11380b624e81507a27fedda59fea6d0b779a778918a2fd3590e16e9c69"
        );
        assert_eq!(
            hex::encode(&child[..]),
            "68e0fe46dfb67e368c75379acec591dad19df3cde26e63b93a8e704f1dade7a3"
        );
        assert_eq!(
            hex::encode(verifying_key(&child)),
            "8c8a13df77a28f3445213a0f432fde644acaa215fc72dcdf300d5efaa85d350c"
        );
    }

    #[test]
    fn address_roundtrips_through_base58() {
        let secret = [7u8; 32];
        let address = address_from_secret(&secret);
        let decoded = bs58::decode(&address).into_vec().unwrap();
        assert_eq!(decoded.len(), 32);
        assert_eq!(decoded, verifying_key(&secret));
        // Deterministic for the same seed, different for another seed.
        assert_eq!(address, address_from_secret(&secret));
        assert_ne!(address, address_from_secret(&[8u8; 32]));
    }

    #[test]
    fn solana_reference_address_for_abandon_mnemonic() {
        // Path m/44'/501'/0'/0' (the Phantom/Solflare default). The secret key
        // is checked against an independent SLIP-0010 implementation, and the
        // address uses ed25519-dalek's RFC 8032 canonical compressed encoding
        // (which the SLIP-0010 public-key vectors below also exercise). The
        // final address was additionally reproduced with Python's
        // `cryptography` ed25519 implementation from the same secret seed.
        const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
        let seed = crate::mnemonic::seed_from_phrase(PHRASE, "").unwrap();
        let secret = derive_sol_secret(&seed).unwrap();
        assert_eq!(
            hex::encode(&secret[..]),
            "37df573b3ac4ad5b522e064e25b63ea16bcbe79d449e81a0268d1047948bb445"
        );
        assert_eq!(
            derive_sol_address(&seed).unwrap(),
            "HAgk14JpMQLgt6rVgv7cBQFJWFto5Dqxi472uT3DKpqk"
        );
    }

    #[test]
    fn seed_derivation_is_deterministic_and_path_specific() {
        let seed = [9u8; 64];
        let a = derive_sol_secret(&seed).unwrap();
        let b = derive_sol_secret(&seed).unwrap();
        assert_eq!(&a[..], &b[..]);
        let mut other = seed;
        other[0] ^= 0xff;
        let c = derive_sol_secret(&other).unwrap();
        assert_ne!(&a[..], &c[..]);
        assert_eq!(derive_sol_address(&seed).unwrap(), address_from_secret(&a));
    }
}
