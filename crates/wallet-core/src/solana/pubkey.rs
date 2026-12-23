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

/// Derive a program address from seeds (fails when the result is on-curve).
pub fn create_program_address(seeds: &[&[u8]], program: &Pubkey) -> Result<Pubkey> {
    let mut hasher = Sha256::new();
    for seed in seeds {
        if seed.len() > 32 {
            return Err(WalletError::InvalidData(t("派生地址种子过长").into()));
        }
        hasher.update(seed);
    }
    hasher.update(program);
    hasher.update(PDA_MARKER);
    let hash: [u8; 32] = hasher.finalize().into();
    if is_on_curve(&hash) {
        return Err(WalletError::InvalidData(t("派生地址无效").into()));
    }
    Ok(hash)
}

/// Find a valid program-derived address and its bump seed.
pub fn find_program_address(seeds: &[&[u8]], program: &Pubkey) -> (Pubkey, u8) {
    for bump in (0u8..=255).rev() {
        let bump_seed = [bump];
        let mut all: Vec<&[u8]> = seeds.to_vec();
        all.push(&bump_seed);
        if let Ok(address) = create_program_address(&all, program) {
            return (address, bump);
        }
    }
    // SHA-256 outputs are effectively random, so this is unreachable.
    (create_program_address(seeds, program).unwrap_or(*program), 0)
}

/// Associated token account for `wallet` and `mint` under `token_program`.
pub fn associated_token_address(
    wallet: &Pubkey,
    mint: &Pubkey,
    token_program: &Pubkey,
) -> Pubkey {
    let (address, _bump) = find_program_address(&[wallet, token_program, mint], &ata_program_id());
    address
}

/// Metaplex metadata account for `mint`.
pub fn metadata_address(mint: &Pubkey) -> Pubkey {
    let metaplex = program_id(METAPLEX_PROGRAM).unwrap_or([0u8; 32]);
    let (address, _bump) = find_program_address(&[b"metadata", &metaplex, mint], &metaplex);
    address
}

pub fn ata_program_id() -> Pubkey {
    program_id(ATA_PROGRAM).unwrap_or([0u8; 32])
}

pub fn system_program_id() -> Pubkey {
    SYSTEM_PROGRAM
}

pub fn token_program_id() -> Pubkey {
    program_id(TOKEN_PROGRAM).unwrap_or([0u8; 32])
}

pub fn token_2022_program_id() -> Pubkey {
    program_id(TOKEN_2022_PROGRAM).unwrap_or([0u8; 32])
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
        let recreated = create_program_address(&[&wallet, &token, &mint, &bump_seed], &ata_program_id())
            .expect("bump seed yields an off-curve address");
        assert_eq!(recreated, derived);
    }
}
