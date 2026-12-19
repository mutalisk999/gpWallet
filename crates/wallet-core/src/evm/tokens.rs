use std::str::FromStr;

use alloy::primitives::{Address, U256};
use serde::{Deserialize, Serialize};

use crate::error::{Result, WalletError};
use crate::evm::chains::EvmChain;
use crate::i18n::{t, tf};

pub const MAX_TOKEN_DECIMALS: u8 = 36;

/// An ERC-20 token known to the wallet (built-in or user-imported).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenInfo {
    pub chain: EvmChain,
    /// EIP-55 checksummed contract address.
    pub address: String,
    pub symbol: String,
    pub decimals: u8,
    #[serde(default)]
    pub builtin: bool,
}

impl TokenInfo {
    pub fn address_parsed(&self) -> Result<Address> {
        Address::from_str(self.address.trim())
            .map_err(|_| WalletError::InvalidAddress(t("代币合约地址无效").into()))
    }

    /// Case-insensitive identity key for deduplication.
    pub fn key(&self) -> (EvmChain, String) {
        (self.chain, self.address.to_ascii_lowercase())
    }
}

fn builtin(chain: EvmChain, address: &str, symbol: &str, decimals: u8) -> TokenInfo {
    let checksummed = Address::from_str(address)
        .map(|a| a.to_checksum(None))
        .unwrap_or_else(|_| address.to_string());
    TokenInfo {
        chain,
        address: checksummed,
        symbol: symbol.to_string(),
        decimals,
        builtin: true,
    }
}

/// Built-in token registry. Every entry was verified on-chain (symbol()/decimals()).
/// Testnets only include tokens with a canonical, verified deployment; other test
/// tokens can be added through custom ERC-20 import.
pub fn builtin_tokens(chain: EvmChain) -> Vec<TokenInfo> {
    match chain {
        EvmChain::EthMainnet => vec![
            builtin(
                chain,
                "0xdAC17F958D2ee523a2206206994597C13D831ec7",
                "USDT",
                6,
            ),
            builtin(
                chain,
                "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48",
                "USDC",
                6,
            ),
        ],
        EvmChain::BscMainnet => vec![
            builtin(
                chain,
                "0x55d398326f99059fF775485246999027B3197955",
                "USDT",
                18,
            ),
            builtin(
                chain,
                "0x8AC76a51cc950d9822D68b83fE1Ad97B32Cd580d",
                "USDC",
                18,
            ),
        ],
        EvmChain::EthSepolia => vec![
            // Circle's official Sepolia USDC (verified: symbol "USDC", decimals 6).
            builtin(
                chain,
                "0x1c7D4B196Cb0C7B01d743Fbc6116a902379C7238",
                "USDC",
                6,
            ),
        ],
        EvmChain::BscTestnet => vec![],
    }
}

/// Built-in tokens for the chain followed by user-imported tokens (deduplicated by address).
pub fn tokens_for_chain(chain: EvmChain, custom: &[TokenInfo]) -> Vec<TokenInfo> {
    let mut out = builtin_tokens(chain);
    for token in custom.iter().filter(|t| t.chain == chain) {
        let key = token.address.to_ascii_lowercase();
        if !out.iter().any(|t| t.address.to_ascii_lowercase() == key) {
            let mut t = token.clone();
            t.builtin = false;
            out.push(t);
        }
    }
    out
}

/// Validate a user-supplied ERC-20 contract address and return its checksummed form.
pub fn parse_contract_address(input: &str) -> Result<String> {
    let s = input.trim();
    let hex_part = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    if hex_part.len() != 40 || !hex_part.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(WalletError::InvalidAddress(
            t("合约地址应为 0x 开头的 40 位十六进制字符串").into(),
        ));
    }
    let addr =
        Address::from_str(s).map_err(|_| WalletError::InvalidAddress(t("合约地址无效").into()))?;
    Ok(addr.to_checksum(None))
}

// ---------------------------------------------------------------------------
// ERC-20 calldata
// ---------------------------------------------------------------------------

fn address_word(addr: Address) -> [u8; 32] {
    let mut word = [0u8; 32];
    word[12..].copy_from_slice(addr.as_slice());
    word
}

/// `balanceOf(address)` calldata (selector 0x70a08231).
pub fn encode_balance_of(owner: Address) -> Vec<u8> {
    let mut out = Vec::with_capacity(36);
    out.extend_from_slice(&[0x70, 0xa0, 0x82, 0x31]);
    out.extend_from_slice(&address_word(owner));
    out
}

/// `transfer(address,uint256)` calldata (selector 0xa9059cbb).
pub fn encode_transfer(to: Address, amount: U256) -> Vec<u8> {
    let mut out = Vec::with_capacity(68);
    out.extend_from_slice(&[0xa9, 0x05, 0x9c, 0xbb]);
    out.extend_from_slice(&address_word(to));
    out.extend_from_slice(&amount.to_be_bytes::<32>());
    out
}

/// Human-readable calldata for tests and logs (never contains secrets).
pub fn transfer_calldata_hex(to: Address, amount: U256) -> String {
    hex::encode(encode_transfer(to, amount))
}

/// `symbol()` selector (0x95d89b41).
pub fn symbol_calldata() -> Vec<u8> {
    vec![0x95, 0xd8, 0x9b, 0x41]
}

/// `decimals()` selector (0x313ce567).
pub fn decimals_calldata() -> Vec<u8> {
    vec![0x31, 0x3c, 0xe5, 0x67]
}

/// Decode the first 32-byte word of an `eth_call` result as U256.
pub fn decode_u256(data: &[u8]) -> Result<U256> {
    if data.len() < 32 {
        return Err(WalletError::InvalidData(t("合约返回值过短").into()));
    }
    Ok(U256::from_be_slice(&data[..32]))
}

/// Sanitize token metadata text: trim NULs/control chars, cap length.
pub fn sanitize_token_text(raw: &str, max_chars: usize) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string();
    if cleaned.is_empty() {
        return None;
    }
    let capped: String = cleaned.chars().take(max_chars).collect();
    Some(capped)
}

/// Parse `symbol()` return data. Supports ABI `string` and `bytes32` (e.g. MKR).
/// Returns `None` if the data is malformed; callers should then ask the user for a label.
pub fn parse_erc20_symbol(data: &[u8]) -> Option<String> {
    // Try ABI string: word0 = offset (usually 32), at offset: length + bytes.
    if data.len() >= 64 {
        let offset = usize::try_from(U256::from_be_slice(&data[..32])).ok()?;
        // The length word sits at `offset`; string bytes start right after it.
        let len_end = offset.checked_add(32)?;
        if offset >= 32 && len_end <= data.len() {
            let len = usize::try_from(U256::from_be_slice(&data[offset..len_end])).ok()?;
            let str_start = len_end;
            let str_end = str_start.checked_add(len)?;
            if len > 0 && len <= 64 && str_end <= data.len() {
                if let Ok(s) = std::str::from_utf8(&data[str_start..str_end]) {
                    if let Some(clean) = sanitize_token_text(s, 16) {
                        return Some(clean);
                    }
                }
            }
        }
    }
    // Fallback: bytes32.
    if data.len() >= 32 {
        let end = data[..32].iter().position(|&b| b == 0).unwrap_or(32);
        if end > 0 {
            if let Ok(s) = std::str::from_utf8(&data[..end]) {
                return sanitize_token_text(s, 16);
            }
        }
    }
    None
}

/// Parse `decimals()` return data; accepts 0..=36.
pub fn parse_erc20_decimals(data: &[u8]) -> Option<u8> {
    if data.len() < 32 {
        return None;
    }
    let word = &data[..32];
    if word[..31].iter().any(|&b| b != 0) {
        return None;
    }
    let d = word[31];
    (d <= MAX_TOKEN_DECIMALS).then_some(d)
}

// ---------------------------------------------------------------------------
// Amount parsing / formatting (integer only)
// ---------------------------------------------------------------------------

/// Parse a decimal user amount into base units for `decimals`.
/// Rejects empty input, negatives, signs, scientific notation and excess precision.
pub fn parse_units(input: &str, decimals: u8) -> Result<U256> {
    let s = input.trim();
    if s.is_empty() {
        return Err(WalletError::InvalidAmount(t("请输入金额").into()));
    }
    if s.starts_with('-') {
        return Err(WalletError::InvalidAmount(t("金额不能为负数").into()));
    }
    let s = s.strip_prefix('+').unwrap_or(s);
    if !s.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return Err(WalletError::InvalidAmount(
            t("金额只能包含数字和小数点").into(),
        ));
    }
    let mut parts = s.split('.');
    let int_part = parts.next().unwrap_or("");
    let frac_part = parts.next().unwrap_or("");
    if parts.next().is_some() {
        return Err(WalletError::InvalidAmount(t("金额格式无效").into()));
    }
    if int_part.is_empty() && frac_part.is_empty() {
        return Err(WalletError::InvalidAmount(t("金额格式无效").into()));
    }
    let frac_len = frac_part.len();
    if frac_len > decimals as usize {
        return Err(WalletError::InvalidAmount(tf(
            "小数位数不能超过 {} 位",
            &[&decimals.to_string()],
        )));
    }
    let mut combined = String::with_capacity(int_part.len() + decimals as usize);
    combined.push_str(int_part);
    combined.push_str(frac_part);
    for _ in 0..(decimals as usize - frac_len) {
        combined.push('0');
    }
    let trimmed = combined.trim_start_matches('0');
    if trimmed.is_empty() {
        return Ok(U256::ZERO);
    }
    U256::from_str_radix(trimmed, 10)
        .map_err(|_| WalletError::InvalidAmount(t("金额过大，超出可表示范围").into()))
}

/// Format base units as a decimal string with trailing fractional zeros removed.
pub fn format_units(amount: U256, decimals: u8) -> String {
    let digits = amount.to_string();
    let dec = decimals as usize;
    if dec == 0 {
        return digits;
    }
    let (int_part, frac_part) = if digits.len() <= dec {
        ("0".to_string(), format!("{:0>width$}", digits, width = dec))
    } else {
        let split = digits.len() - dec;
        (digits[..split].to_string(), digits[split..].to_string())
    };
    let frac_trimmed = frac_part.trim_end_matches('0');
    if frac_trimmed.is_empty() {
        int_part
    } else {
        format!("{int_part}.{frac_trimmed}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_registry_matches_verified_contracts() {
        let eth = builtin_tokens(EvmChain::EthMainnet);
        assert_eq!(eth.len(), 2);
        assert_eq!(eth[0].symbol, "USDT");
        assert_eq!(eth[0].decimals, 6);
        assert!(eth[0].builtin);
        let bsc = builtin_tokens(EvmChain::BscMainnet);
        assert_eq!(bsc[0].symbol, "USDT");
        assert_eq!(bsc[0].decimals, 18);
        let sep = builtin_tokens(EvmChain::EthSepolia);
        assert_eq!(sep.len(), 1);
        assert_eq!(sep[0].symbol, "USDC");
        assert!(builtin_tokens(EvmChain::BscTestnet).is_empty());
    }

    #[test]
    fn tokens_for_chain_merges_custom_without_duplicates() {
        let dup = TokenInfo {
            chain: EvmChain::EthMainnet,
            address: "0xdac17f958d2ee523a2206206994597c13d831ec7".into(),
            symbol: "FAKE".into(),
            decimals: 6,
            builtin: false,
        };
        let custom = TokenInfo {
            chain: EvmChain::EthMainnet,
            address: "0x1111111111111111111111111111111111111111".into(),
            symbol: "TEST".into(),
            decimals: 18,
            builtin: false,
        };
        let all = tokens_for_chain(
            EvmChain::EthMainnet,
            &[
                dup,
                custom,
                TokenInfo {
                    chain: EvmChain::BscMainnet,
                    address: "0x2222222222222222222222222222222222222222".into(),
                    symbol: "OTHER".into(),
                    decimals: 18,
                    builtin: false,
                },
            ],
        );
        assert_eq!(all.len(), 3);
        assert!(all.iter().all(|t| t.chain == EvmChain::EthMainnet));
        assert!(all[0].builtin);
        assert_eq!(all[2].symbol, "TEST");
        assert!(!all[2].builtin);
    }

    #[test]
    fn contract_address_validation() {
        assert_eq!(
            parse_contract_address("0xdac17f958d2ee523a2206206994597c13d831ec7").unwrap(),
            "0xdAC17F958D2ee523a2206206994597C13D831ec7"
        );
        assert!(parse_contract_address("0x1234").is_err());
        assert!(parse_contract_address("dac17f958d2ee523a2206206994597c13d831ec7ff").is_err());
        assert!(parse_contract_address("zzc17f958d2ee523a2206206994597c13d831ec7").is_err());
    }

    #[test]
    fn calldata_selectors_and_encoding() {
        let to = Address::from_str("0x9858EfFD232B4033E47d90003D41EC34EcaEda94").unwrap();
        let data = encode_transfer(to, U256::from(1_000_000u64));
        assert_eq!(hex::encode(&data[..4]), "a9059cbb");
        assert_eq!(data.len(), 68);
        assert_eq!(
            hex::encode(&data[4..36]),
            format!("{:0>64}", "9858effd232b4033e47d90003d41ec34ecaeda94")
        );
        assert_eq!(data[67], 0x40); // 1_000_000 = 0x0F4240
        let bal = encode_balance_of(to);
        assert_eq!(hex::encode(&bal[..4]), "70a08231");
        assert_eq!(bal.len(), 36);
        assert_eq!(hex::encode(symbol_calldata()), "95d89b41");
        assert_eq!(hex::encode(decimals_calldata()), "313ce567");
    }

    #[test]
    fn parses_abi_string_and_bytes32_symbols() {
        // ABI-encoded "USDC" (as returned by Circle's Sepolia contract).
        let usdc = hex::decode("000000000000000000000000000000000000000000000000000000000000002000000000000000000000000000000000000000000000000000000000000000045553444300000000000000000000000000000000000000000000000000000000").unwrap();
        assert_eq!(parse_erc20_symbol(&usdc).as_deref(), Some("USDC"));
        // bytes32 "MKR"
        let mut mkr = [0u8; 32];
        mkr[..3].copy_from_slice(b"MKR");
        assert_eq!(parse_erc20_symbol(&mkr).as_deref(), Some("MKR"));
        // Garbage / too long / empty.
        assert_eq!(parse_erc20_symbol(&[0u8; 32]), None);
        // Crafted offset near usize::MAX must not overflow / panic.
        let mut huge_offset = vec![0u8; 96];
        huge_offset[..32].copy_from_slice(&U256::MAX.to_be_bytes::<32>());
        assert_eq!(parse_erc20_symbol(&huge_offset), None);
        huge_offset[..32].copy_from_slice(&U256::from(usize::MAX as u64 - 16).to_be_bytes::<32>());
        assert_eq!(parse_erc20_symbol(&huge_offset), None);
        let long = "A".repeat(100);
        let mut abi = vec![0u8; 64];
        abi[31] = 32;
        let len = long.len() as u64;
        abi[63] = len as u8;
        abi.extend_from_slice(long.as_bytes());
        assert_eq!(parse_erc20_symbol(&abi), None); // > 64 bytes rejected
                                                    // Sanitization.
        assert_eq!(
            sanitize_token_text("  US\u{0000}DT\n", 16).as_deref(),
            Some("USDT")
        );
        assert_eq!(sanitize_token_text("   ", 16), None);
    }

    #[test]
    fn parses_decimals() {
        let mut d = [0u8; 32];
        d[31] = 6;
        assert_eq!(parse_erc20_decimals(&d), Some(6));
        d[31] = 37;
        assert_eq!(parse_erc20_decimals(&d), None);
        d[31] = 18;
        d[30] = 1;
        assert_eq!(parse_erc20_decimals(&d), None);
        assert_eq!(parse_erc20_decimals(&[0u8; 31]), None);
    }

    #[test]
    fn amount_parse_format_roundtrip() {
        let one_eth = parse_units("1", 18).unwrap();
        assert_eq!(one_eth, U256::from(1_000_000_000_000_000_000u128));
        assert_eq!(format_units(one_eth, 18), "1");

        let frac = parse_units("0.000001", 18).unwrap();
        assert_eq!(format_units(frac, 18), "0.000001");

        let usdt = parse_units("123.45", 6).unwrap();
        assert_eq!(usdt, U256::from(123_450_000u64));
        assert_eq!(format_units(usdt, 6), "123.45");

        assert_eq!(parse_units("0", 18).unwrap(), U256::ZERO);
        assert_eq!(format_units(U256::ZERO, 18), "0");
        assert_eq!(parse_units(".5", 6).unwrap(), U256::from(500_000u64));
        assert_eq!(parse_units("5.", 6).unwrap(), U256::from(5_000_000u64));
        assert_eq!(format_units(U256::from(5u64), 6), "0.000005");
        assert_eq!(format_units(U256::from(42u64), 0), "42");
        assert_eq!(parse_units("42", 0).unwrap(), U256::from(42u64));

        // Roundtrip on large values.
        let big = parse_units("123456789012345678901234567890.123456789012345678", 18).unwrap();
        assert_eq!(
            format_units(big, 18),
            "123456789012345678901234567890.123456789012345678"
        );
    }

    #[test]
    fn amount_rejects_bad_input() {
        assert!(parse_units("", 18).is_err());
        assert!(parse_units("-1", 18).is_err());
        assert!(parse_units("1.2.3", 18).is_err());
        assert!(parse_units("1e18", 18).is_err());
        assert!(parse_units("abc", 18).is_err());
        assert!(parse_units("0.0000001", 6).is_err()); // 7 decimals > 6
        assert!(parse_units(".", 18).is_err());
        let huge = "9".repeat(100);
        assert!(parse_units(&huge, 18).is_err());
    }
}
