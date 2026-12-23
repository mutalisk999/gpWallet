use std::sync::OnceLock;

use curve25519_dalek::edwards::CompressedEdwardsY;
use sha2::{Digest, Sha256};

use crate::error::{Result, WalletError};
use crate::i18n::t;

/// A Solana public key (32 raw bytes).
pub type Pubkey = [u8; 32];

/// The system program (`11111111111111111111111111111111`).
pub const SYSTEM_PROGRAM: Pubkey = [0u8; 32];
/// SPL Token program (`TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA`).
pub const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
/// Token-2022 program (`TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb`).
pub const TOKEN_2022_PROGRAM: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";
/// Associated Token Account program (`ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL`).
pub const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
/// Metaplex token metadata program (`metaqbxxUerdq28cj1RbAWkYQm3ybzjb6a8bt518x1s`).
pub const METAPLEX_PROGRAM: &str = "metaqbxxUerdq28cj1RbAWkYQm3ybzjb6a8bt518x1s";

const PDA_MARKER: &[u8] = b"ProgramDerivedAddress";

/// Parse a base58-encoded 32-byte public key.
pub fn parse_pubkey(input: &str) -> Result<Pubkey> {
    let s = input.trim();
    if s.is_empty() || s.len() > 64 {
        return Err(WalletError::InvalidAddress(t("地址格式无效").into()));
    }
    let bytes = bs58::decode(s)
        .into_vec()
        .map_err(|_| WalletError::InvalidAddress(t("地址格式无效").into()))?;
    let arr: Pubkey = bytes
        .try_into()
        .map_err(|_| WalletError::InvalidAddress(t("地址格式无效").into()))?;
    Ok(arr)
}

/// Parse a literal program id into raw bytes.
pub fn program_id(input: &str) -> Result<Pubkey> {
    parse_pubkey(input)
}

pub fn pubkey_to_string(pk: &Pubkey) -> String {
    bs58::encode(pk).into_string()
}

/// True when the 32 bytes decompress to a valid ed25519 curve point.
///
/// This mirrors the Solana runtime check exactly: only decompression is
/// tested (a small-order point still counts as on-curve and cannot be a PDA).
fn is_on_curve(bytes: &[u8; 32]) -> bool {
    CompressedEdwardsY(*bytes).decompress().is_some()
}

/// Hash seeds plus an optional bump seed (applied last) into an address candidate.
fn hash_program_address(seeds: &[&[u8]], bump: Option<u8>, program: &Pubkey) -> Pubkey {
    let mut hasher = Sha256::new();
    for seed in seeds {
        hasher.update(seed);
    }
    if let Some(bump) = bump {
        hasher.update([bump]);
    }
    hasher.update(program);
    hasher.update(PDA_MARKER);
    hasher.finalize().into()
}

/// Derive a program address from seeds (fails when the result is on-curve).
pub fn create_program_address(seeds: &[&[u8]], program: &Pubkey) -> Result<Pubkey> {
    if seeds.iter().any(|seed| seed.len() > 32) {
        return Err(WalletError::InvalidData(t("派生地址种子过长").into()));
    }
    let hash = hash_program_address(seeds, None, program);
    if is_on_curve(&hash) {
        return Err(WalletError::InvalidData(t("派生地址无效").into()));
    }
    Ok(hash)
}

/// Find a valid program-derived address and its bump seed.
pub fn find_program_address(seeds: &[&[u8]], program: &Pubkey) -> (Pubkey, u8) {
    // An over-long seed can never derive, so reject it up front (this call
    // has no Result to report through).
    assert!(
        seeds.iter().all(|seed| seed.len() <= 32),
        "find_program_address: seed longer than 32 bytes"
    );
    // Hash directly instead of rebuilding a seed list for every bump.
    for bump in (0u8..=255).rev() {
        let hash = hash_program_address(seeds, Some(bump), program);
        if !is_on_curve(&hash) {
            return (hash, bump);
        }
    }
    // SHA-256 outputs are uniformly random, so 256 consecutive on-curve hashes
    // are impossible in practice. Fail loudly instead of silently returning a
    // plausible-looking but wrong address (such as the program id itself).
    panic!("find_program_address: no valid bump seed after 256 attempts")
}

/// Associated token account for `wallet` and `mint` under `token_program`.
pub fn associated_token_address(wallet: &Pubkey, mint: &Pubkey, token_program: &Pubkey) -> Pubkey {
    let (address, _bump) = find_program_address(&[wallet, token_program, mint], &ata_program_id());
    address
}

/// Metaplex metadata account for `mint`.
pub fn metadata_address(mint: &Pubkey) -> Pubkey {
    let metaplex = metaplex_program_id();
    let (address, _bump) = find_program_address(&[b"metadata", &metaplex, mint], &metaplex);
    address
}

/// Decode a hard-coded program id once.
///
/// These constants are compile-time strings; a typo must be a loud failure,
/// never a silent fallback to the System Program (which would derive accounts
/// under the wrong program while still looking valid).
fn cached_program_id(cell: &'static OnceLock<Pubkey>, encoded: &str) -> Pubkey {
    *cell.get_or_init(|| program_id(encoded).expect("hard-coded program id must be valid base58"))
}

fn metaplex_program_id() -> Pubkey {
    static ID: OnceLock<Pubkey> = OnceLock::new();
    cached_program_id(&ID, METAPLEX_PROGRAM)
}

pub fn ata_program_id() -> Pubkey {
    static ID: OnceLock<Pubkey> = OnceLock::new();
    cached_program_id(&ID, ATA_PROGRAM)
}

pub fn system_program_id() -> Pubkey {
    SYSTEM_PROGRAM
}

pub fn token_program_id() -> Pubkey {
    static ID: OnceLock<Pubkey> = OnceLock::new();
    cached_program_id(&ID, TOKEN_PROGRAM)
}

pub fn token_2022_program_id() -> Pubkey {
    static ID: OnceLock<Pubkey> = OnceLock::new();
    cached_program_id(&ID, TOKEN_2022_PROGRAM)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_roundtrip() {
        let usdc = parse_pubkey("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v").unwrap();
        assert_eq!(usdc.len(), 32);
        assert_eq!(
            pubkey_to_string(&usdc),
            "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v"
        );
        assert!(parse_pubkey("not-a-key").is_err());
        assert!(parse_pubkey("").is_err());
        // A 31-byte payload must be rejected.
        let short = bs58::encode([1u8; 31]).into_string();
        assert!(parse_pubkey(&short).is_err());
    }

    #[test]
    fn program_addresses_are_deterministic() {
        // Reference vector cross-checked with an independent implementation:
        // USDC associated token account of a known wallet.
        let wallet = parse_pubkey("9WzDXwBbmkg8ZTbNMqUxvQRAyrZzDsGYdLVL9zYtAWWM").unwrap();
        let mint = parse_pubkey("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v").unwrap();
        let token = token_program_id();
        let a = associated_token_address(&wallet, &mint, &token);
        let b = associated_token_address(&wallet, &mint, &token);
        assert_eq!(a, b);
        assert_eq!(
            pubkey_to_string(&a),
            "FGETo8T8wMcN2wCjav8VK6eh3dLk63evNDPxzLSJra8B"
        );
        assert_ne!(a, associated_token_address(&[4u8; 32], &mint, &token));
        // Different token programs produce different accounts.
        assert_ne!(
            a,
            associated_token_address(&wallet, &mint, &token_2022_program_id())
        );
        // find_program_address always finds a bump; create_program_address may
        // legitimately fail on an on-curve hash, so the bump makes it succeed.
        let (derived, bump) = find_program_address(&[&wallet, &token, &mint], &ata_program_id());
        assert_eq!(derived, a);
        let bump_seed = [bump];
        let recreated =
            create_program_address(&[&wallet, &token, &mint, &bump_seed], &ata_program_id())
                .expect("bump seed yields an off-curve address");
        assert_eq!(recreated, derived);
    }
}
