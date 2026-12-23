use serde::{Deserialize, Serialize};

use crate::error::{Result, WalletError};
use crate::i18n::t;
use crate::solana::network::SolNetwork;
use crate::solana::pubkey::{
    parse_pubkey, pubkey_to_string, token_2022_program_id, token_program_id, TOKEN_2022_PROGRAM,
    TOKEN_PROGRAM,
};

/// Maximum token decimals accepted for an imported SPL mint.
pub const MAX_TOKEN_DECIMALS: u8 = 18;

/// An SPL token known to the wallet (built-in or user-imported).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SolTokenInfo {
    pub network: SolNetwork,
    /// Base58 mint address.
    pub mint: String,
    pub symbol: String,
    pub decimals: u8,
    /// Token program that owns the mint. Settings written by older builds may
    /// still hold Token-2022 values; [`tokens_for_network`] filters those out.
    #[serde(default)]
    pub token_program: Option<String>,
    #[serde(default)]
    pub builtin: bool,
}

impl SolTokenInfo {
    /// Identity key for deduplication (mint addresses are case-sensitive).
    pub fn key(&self) -> (SolNetwork, String) {
        (self.network, self.mint.clone())
    }

    pub fn mint_parsed(&self) -> Result<[u8; 32]> {
        parse_pubkey(&self.mint)
            .map_err(|_| WalletError::InvalidAddress(t("代币铸造地址无效").into()))
    }

    /// Program owning the mint, restricted to the two known token programs.
    pub fn program_parsed(&self) -> [u8; 32] {
        match self.token_program.as_deref() {
            Some(program) if program == TOKEN_2022_PROGRAM => token_2022_program_id(),
            _ => token_program_id(),
        }
    }

    /// True when this token may be sent: only classic SPL Token mints are
    /// supported. Token-2022 entries persisted by older builds are ignored so
    /// they can never reach a send preview.
    pub fn is_send_supported(&self) -> bool {
        self.token_program.as_deref() != Some(TOKEN_2022_PROGRAM)
    }
}

fn builtin(network: SolNetwork, mint: &str, symbol: &str, decimals: u8) -> SolTokenInfo {
    SolTokenInfo {
        network,
        mint: mint.to_string(),
        symbol: symbol.to_string(),
        decimals,
        token_program: Some(TOKEN_PROGRAM.to_string()),
        builtin: true,
    }
}

/// Built-in SPL token registry (verified canonical deployments only).
pub fn builtin_tokens(network: SolNetwork) -> Vec<SolTokenInfo> {
    match network {
        SolNetwork::Mainnet => vec![
            builtin(
                network,
                "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB",
                "USDT",
                6,
            ),
            builtin(
                network,
                "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
                "USDC",
                6,
            ),
        ],
        SolNetwork::Devnet => vec![builtin(
            network,
            "4zMMC9srt5Ri5X14GAgXhaHii3GnPAEERYPJgZJDncDU",
            "USDC",
            6,
        )],
    }
}

/// Built-in tokens followed by user-imported tokens (deduplicated by mint).
///
/// Custom entries that reference a Token-2022 mint are skipped: settings written
/// by older builds may still contain them, but such tokens cannot be sent
/// safely (see [`ensure_supported_mint_program`]).
pub fn tokens_for_network(network: SolNetwork, custom: &[SolTokenInfo]) -> Vec<SolTokenInfo> {
    let mut out = builtin_tokens(network);
    for token in custom
        .iter()
        .filter(|t| t.network == network && t.is_send_supported())
    {
        if !out.iter().any(|t| t.mint == token.mint) {
            let mut t = token.clone();
            t.builtin = false;
            out.push(t);
        }
    }
    out
}

/// Validate a user-supplied mint address and return its canonical form.
pub fn parse_mint_address(input: &str) -> Result<String> {
    let pk = parse_pubkey(input).map_err(|_| {
        WalletError::InvalidAddress(t("代币铸造地址应为 32 字节 base58 地址").into())
    })?;
    Ok(pubkey_to_string(&pk))
}

/// Accept only classic SPL Token mints for import.
///
/// Token-2022 mints may carry transfer-fee or transfer-hook extensions that
/// change the amount the recipient actually receives, and the wallet cannot
/// preview that difference. Rejecting them keeps every send exact instead of
/// silently delivering less than the confirmed amount.
pub fn ensure_supported_mint_program(owner: &str) -> Result<()> {
    if owner == TOKEN_PROGRAM {
        return Ok(());
    }
    if owner == TOKEN_2022_PROGRAM {
        return Err(WalletError::InvalidData(
            t("暂不支持 Token-2022 铸造的代币，请使用经典 SPL Token").into(),
        ));
    }
    Err(WalletError::InvalidData(
        t("该地址不是 SPL Token 或 Token-2022 铸造账户").into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_mints_are_valid_pubkeys() {
        for network in SolNetwork::ALL {
            let tokens = builtin_tokens(network);
            assert!(!tokens.is_empty());
            for token in tokens {
                assert!(token.mint_parsed().is_ok(), "{}", token.mint);
                assert!(token.builtin);
                assert!(token.decimals > 0);
            }
        }
        assert_eq!(builtin_tokens(SolNetwork::Mainnet)[0].symbol, "USDT");
        assert_eq!(builtin_tokens(SolNetwork::Devnet)[0].symbol, "USDC");
    }

    #[test]
    fn merges_custom_tokens_without_duplicates() {
        let dup = SolTokenInfo {
            network: SolNetwork::Mainnet,
            mint: "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB".into(),
            symbol: "FAKE".into(),
            decimals: 6,
            token_program: None,
            builtin: false,
        };
        let custom = SolTokenInfo {
            network: SolNetwork::Mainnet,
            mint: "So11111111111111111111111111111111111111112".into(),
            symbol: "WSOL".into(),
            decimals: 9,
            token_program: None,
            builtin: false,
        };
        let other = SolTokenInfo {
            network: SolNetwork::Devnet,
            mint: "So11111111111111111111111111111111111111112".into(),
            symbol: "WSOL".into(),
            decimals: 9,
            token_program: None,
            builtin: false,
        };
        let all = tokens_for_network(SolNetwork::Mainnet, &[dup, custom, other]);
        assert_eq!(all.len(), 3);
        assert_eq!(all[2].symbol, "WSOL");
        assert!(!all[2].builtin);
    }

    #[test]
    fn mint_validation_and_program_selection() {
        assert_eq!(
            parse_mint_address("  EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v ").unwrap(),
            "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v"
        );
        assert!(parse_mint_address("0x1234").is_err());
        assert!(parse_mint_address("").is_err());
        let mut token = builtin(
            SolNetwork::Mainnet,
            "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
            "USDC",
            6,
        );
        assert_eq!(token.program_parsed(), token_program_id());
        token.token_program = Some(TOKEN_2022_PROGRAM.to_string());
        assert_eq!(token.program_parsed(), token_2022_program_id());
        // Unknown programs fall back to the standard SPL token program.
        token.token_program = Some("11111111111111111111111111111111".into());
        assert_eq!(token.program_parsed(), token_program_id());
        assert!(token.is_send_supported());
        token.token_program = Some(TOKEN_2022_PROGRAM.to_string());
        assert!(!token.is_send_supported());
    }

    /// Entries persisted by older builds may reference Token-2022 mints; they
    /// must never surface in the asset list (and therefore never be sendable).
    #[test]
    fn token_2022_custom_tokens_are_never_listed() {
        let legacy = SolTokenInfo {
            network: SolNetwork::Mainnet,
            mint: "So11111111111111111111111111111111111111112".into(),
            symbol: "OLD".into(),
            decimals: 9,
            token_program: Some(TOKEN_2022_PROGRAM.to_string()),
            builtin: false,
        };
        assert_eq!(
            tokens_for_network(SolNetwork::Mainnet, &[legacy]),
            builtin_tokens(SolNetwork::Mainnet)
        );
    }

    #[test]
    fn import_accepts_only_classic_spl_mints() {
        assert!(ensure_supported_mint_program(TOKEN_PROGRAM).is_ok());
        let err = ensure_supported_mint_program(TOKEN_2022_PROGRAM).unwrap_err();
        assert!(err.to_string().contains("Token-2022"), "{err}");
        assert!(ensure_supported_mint_program("11111111111111111111111111111111").is_err());
    }
}
