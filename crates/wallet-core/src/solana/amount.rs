use crate::error::{Result, WalletError};
use crate::i18n::{t, tf};

/// Parse a decimal user amount into lamports/base units for `decimals`.
/// Mirrors the EVM parser: rejects signs, scientific notation and excess precision.
pub fn parse_amount(input: &str, decimals: u8) -> Result<u64> {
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
        return Ok(0);
    }
    let value = u128::from_str_radix(trimmed, 10)
        .map_err(|_| WalletError::InvalidAmount(t("金额过大，超出可表示范围").into()))?;
    u64::try_from(value)
        .map_err(|_| WalletError::InvalidAmount(t("金额过大，超出可表示范围").into()))
}

/// Format base units as a decimal string with trailing fractional zeros removed.
pub fn format_amount(amount: u64, decimals: u8) -> String {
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

/// Sanitize token metadata text: trim control characters and cap the length.
pub fn sanitize_symbol(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string();
    if cleaned.is_empty() {
        return None;
    }
    Some(cleaned.chars().take(16).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_roundtrip() {
        assert_eq!(parse_amount("1", 9).unwrap(), 1_000_000_000);
        assert_eq!(format_amount(1_000_000_000, 9), "1");
        assert_eq!(parse_amount("0.000000001", 9).unwrap(), 1);
        assert_eq!(format_amount(1, 9), "0.000000001");
        assert_eq!(parse_amount("123.45", 6).unwrap(), 123_450_000);
        assert_eq!(format_amount(123_450_000, 6), "123.45");
        assert_eq!(parse_amount("0", 9).unwrap(), 0);
        assert_eq!(format_amount(0, 9), "0");
        assert_eq!(parse_amount(".5", 6).unwrap(), 500_000);
        assert_eq!(format_amount(42, 0), "42");
    }

    #[test]
    fn parses_decimals_zero_and_u64_limits() {
        // decimals = 0: no fractional part is allowed at all.
        assert_eq!(parse_amount("42", 0).unwrap(), 42);
        assert!(parse_amount("1.5", 0).is_err());
        assert_eq!(format_amount(42, 0), "42");
        // The exact u64 maximum must round-trip; one more must be rejected.
        assert_eq!(parse_amount("18446744073709551615", 0).unwrap(), u64::MAX);
        assert!(parse_amount("18446744073709551616", 0).is_err());
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse_amount("", 9).is_err());
        assert!(parse_amount("-1", 9).is_err());
        assert!(parse_amount("1.2.3", 9).is_err());
        assert!(parse_amount("1e9", 9).is_err());
        assert!(parse_amount("abc", 9).is_err());
        assert!(parse_amount("0.0000000001", 9).is_err());
        assert!(parse_amount(".", 9).is_err());
        // u64 overflow must be rejected rather than wrapping.
        assert!(parse_amount("184467440737.09551616", 9).is_err());
        assert!(parse_amount("99999999999999999999999999", 9).is_err());
    }

    #[test]
    fn sanitizes_symbols() {
        assert_eq!(sanitize_symbol("  US\u{0000}DC\n").as_deref(), Some("USDC"));
        assert_eq!(sanitize_symbol("   "), None);
        assert_eq!(sanitize_symbol(&"A".repeat(30)).unwrap().len(), 16);
    }
}
