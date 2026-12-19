use bip39::{Language, Mnemonic};
use zeroize::Zeroizing;

use crate::error::{Result, WalletError};
use crate::i18n::{t, tf};

/// Supported mnemonic word counts (BIP39 English wordlist only).
pub const WORD_COUNTS: [usize; 2] = [12, 24];

/// Generate a fresh BIP39 mnemonic using `safe_mnemonic` (OS CSPRNG).
pub fn generate(word_count: usize) -> Result<Zeroizing<String>> {
    let strength = match word_count {
        12 => 128,
        24 => 256,
        _ => {
            return Err(WalletError::InvalidMnemonic(tf(
                "仅支持 12 或 24 个单词，收到 {}",
                &[&word_count.to_string()],
            )))
        }
    };
    let phrase = safe_mnemonic::generate_with_strength(strength)
        .map_err(|e| WalletError::InvalidMnemonic(tf("随机数生成失败：{}", &[&e.to_string()])))?;
    // Defensive: make sure what we generated really is a valid BIP39 mnemonic.
    let m = validate(&phrase)?;
    if m.word_count() != word_count {
        return Err(WalletError::InvalidMnemonic(
            t("生成的单词数与请求不符").into(),
        ));
    }
    Ok(Zeroizing::new(phrase))
}

/// Normalize user input: collapse whitespace and lowercase.
pub fn normalize(input: &str) -> String {
    input
        .split_whitespace()
        .map(|w| w.to_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Validate a mnemonic (normalizing whitespace/case first) and return the parsed value.
pub fn validate(input: &str) -> Result<Mnemonic> {
    let normalized = Zeroizing::new(normalize(input));
    if normalized.is_empty() {
        return Err(WalletError::InvalidMnemonic(t("请输入助记词").into()));
    }
    let words = normalized.split(' ').count();
    if !WORD_COUNTS.contains(&words) {
        return Err(WalletError::InvalidMnemonic(tf(
            "单词数量应为 12 或 24，当前为 {}",
            &[&words.to_string()],
        )));
    }
    Mnemonic::parse_in_normalized(Language::English, normalized.as_str())
        .map_err(|e| WalletError::InvalidMnemonic(tf("校验失败：{}", &[&e.to_string()])))
}

/// Derive the 64-byte BIP39 seed (PBKDF2-HMAC-SHA512, NFKD normalized).
pub fn seed(mnemonic: &Mnemonic, passphrase: &str) -> Zeroizing<[u8; 64]> {
    Zeroizing::new(mnemonic.to_seed(passphrase))
}

/// Convenience: validate + derive seed in one step.
pub fn seed_from_phrase(phrase: &str, passphrase: &str) -> Result<Zeroizing<[u8; 64]>> {
    let m = validate(phrase)?;
    Ok(seed(&m, passphrase))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_12_and_24_are_valid() {
        for count in WORD_COUNTS {
            let phrase = generate(count).unwrap();
            assert_eq!(phrase.split_whitespace().count(), count);
            let parsed = validate(&phrase).unwrap();
            assert_eq!(parsed.word_count(), count);
        }
    }

    #[test]
    fn generate_rejects_unsupported_counts() {
        assert!(generate(15).is_err());
        assert!(generate(0).is_err());
    }

    #[test]
    fn normalize_handles_case_and_whitespace() {
        assert_eq!(
            normalize("  Abandon\tABOUT\nabandon "),
            "abandon about abandon"
        );
    }

    #[test]
    fn validate_rejects_bad_checksum_and_word_count() {
        let bad = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon";
        assert!(validate(bad).is_err());
        assert!(validate("abandon abandon abandon").is_err());
        assert!(validate("notaword abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about").is_err());
    }

    #[test]
    fn bip39_reference_vector() {
        // Trezor BIP39 test vector (entropy 0x00...00, passphrase "TREZOR").
        let phrase = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
        let m = validate(phrase).unwrap();
        let s = seed(&m, "TREZOR");
        let expected = "c55257c360c07c72029aebc1b53c05ed0362ada38ead3e3e9efa3708e53495531f09a6987599d18264c1e1c92f2cf141630c7a3c4ab7c81b2f001698e7463b04";
        assert_eq!(hex::encode(&s[..]), expected);
        // Empty passphrase differs from "TREZOR".
        let plain = seed(&m, "");
        assert_ne!(&plain[..], &s[..]);
    }
}
