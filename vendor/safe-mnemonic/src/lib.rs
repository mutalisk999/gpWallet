//! Generates BIP39 mnemonic sentences from entropy read from the operating
//! system's cryptographically secure random number generator.
//!
//! Rust port of `github.com/mutalisk999/safe_mnemonic`.

mod wordlist;

use sha2::{Digest, Sha256};
use std::fmt;
use wordlist::WORDLIST;
use zeroize::Zeroize;

const ALLOWED_STRENGTHS: [usize; 5] = [128, 160, 192, 224, 256];

/// Errors returned while generating or encoding a mnemonic.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// The requested entropy strength is not a BIP39-allowed value.
    InvalidStrength(usize),
    /// The entropy byte slice length is not a BIP39-allowed value.
    InvalidEntropyLength(usize),
    /// The operating system's random number generator failed.
    Random(Box<dyn std::error::Error + Send + Sync>),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidStrength(_) => {
                write!(
                    f,
                    "invalid strength value. Allowed values are [128, 160, 192, 224, 256]"
                )
            }
            Error::InvalidEntropyLength(len) => write!(
                f,
                "invalid entropy length {} bytes: strength must be one of [128, 160, 192, 224, 256] bits",
                len
            ),
            Error::Random(err) => write!(f, "read random bytes: {}", err),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Random(err) => Some(err.as_ref()),
            _ => None,
        }
    }
}

impl From<getrandom::Error> for Error {
    fn from(err: getrandom::Error) -> Self {
        Error::Random(Box::new(err))
    }
}

/// Reports whether `strength` is a BIP39-allowed entropy size in bits.
fn valid_strength(strength: usize) -> bool {
    ALLOWED_STRENGTHS.contains(&strength)
}

/// Converts entropy bytes into a BIP39 mnemonic sentence.
///
/// The entropy length must correspond to an allowed BIP39 strength
/// (16, 20, 24, 28 or 32 bytes).
pub(crate) fn encode_secrets(secrets_bytes: &[u8]) -> Result<String, Error> {
    let (strength, checksum_bits): (usize, usize) = match secrets_bytes.len() {
        16 => (128, 4),
        20 => (160, 5),
        24 => (192, 6),
        28 => (224, 7),
        32 => (256, 8),
        len => return Err(Error::InvalidEntropyLength(len)),
    };

    let digest = Sha256::digest(secrets_bytes);
    let checksum_value = u32::from(digest[0]) >> (8 - checksum_bits);

    let total_bits = strength + checksum_bits;
    let word_count = total_bits / 11;
    let mut words: Vec<&str> = Vec::with_capacity(word_count);

    // Stream the entropy (and then the checksum) bits through an accumulator,
    // emitting one 11-bit wordlist index at a time. This naturally preserves
    // leading zero words.
    let mut acc: u32 = 0;
    let mut acc_bits: u32 = 0;

    for &byte in secrets_bytes {
        acc = (acc << 8) | u32::from(byte);
        acc_bits += 8;
        if acc_bits >= 11 {
            acc_bits -= 11;
            let index = ((acc >> acc_bits) & 0x7FF) as usize;
            words.push(WORDLIST[index]);
        }
    }

    acc = (acc << checksum_bits) | checksum_value;
    acc_bits += checksum_bits as u32;
    while acc_bits >= 11 {
        acc_bits -= 11;
        let index = ((acc >> acc_bits) & 0x7FF) as usize;
        words.push(WORDLIST[index]);
    }

    debug_assert_eq!(words.len(), word_count);
    Ok(words.join(" "))
}

/// Generates a mnemonic using `fill` as the entropy source.
fn generate_with_fill<F>(strength: usize, fill: F) -> Result<String, Error>
where
    F: FnOnce(&mut [u8]) -> Result<(), Error>,
{
    if !valid_strength(strength) {
        return Err(Error::InvalidStrength(strength));
    }

    let mut secrets_bytes = vec![0u8; strength / 8];
    let result = fill(&mut secrets_bytes).and_then(|()| encode_secrets(&secrets_bytes));
    // Wipe the entropy buffer regardless of success or failure.
    secrets_bytes.zeroize();
    result
}

/// Creates a BIP39 mnemonic with 128-bit strength (12 words).
///
/// This is the default used by the original Go `Generate()`.
///
/// # Examples
///
/// ```
/// let mnemonic = safe_mnemonic::generate().expect("failed to generate mnemonic");
/// assert_eq!(mnemonic.split_whitespace().count(), 12);
/// ```
pub fn generate() -> Result<String, Error> {
    generate_with_strength(128)
}

/// Creates a BIP39 mnemonic with the given `strength` in bits.
///
/// Allowed strengths are 128, 160, 192, 224 and 256, producing 12, 15, 18,
/// 21 or 24 words respectively.
pub fn generate_with_strength(strength: usize) -> Result<String, Error> {
    generate_with_fill(strength, |buf| getrandom::fill(buf).map_err(Error::from))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn word_index() -> HashMap<&'static str, usize> {
        WORDLIST.iter().enumerate().map(|(i, &w)| (w, i)).collect()
    }

    /// Checks BIP39 word count, wordlist membership and checksum.
    fn validate_mnemonic(mnemonic: &str) {
        let words: Vec<&str> = mnemonic.split_whitespace().collect();
        let word_count = words.len();
        assert_eq!(word_count * 11 % 33, 0, "invalid word count {}", word_count);
        let entropy_bytes_len = word_count * 32 / 3 / 8;
        let checksum_bits = word_count / 3;

        let index = word_index();
        let mut entropy_bytes = Vec::with_capacity(entropy_bytes_len);
        let mut acc: u32 = 0;
        let mut acc_bits: u32 = 0;

        for w in &words {
            let &idx = index
                .get(w)
                .unwrap_or_else(|| panic!("word {:?} is not in the BIP39 wordlist", w));
            acc = (acc << 11) | idx as u32;
            acc_bits += 11;
            while acc_bits >= 8 && entropy_bytes.len() < entropy_bytes_len {
                acc_bits -= 8;
                entropy_bytes.push(((acc >> acc_bits) & 0xFF) as u8);
            }
            acc &= (1u32 << acc_bits) - 1;
        }

        assert_eq!(acc_bits as usize, checksum_bits);
        let checksum = acc & ((1u32 << checksum_bits) - 1);
        let hash = Sha256::digest(&entropy_bytes);
        let expected = u32::from(hash[0]) >> (8 - checksum_bits);
        assert_eq!(checksum, expected, "bad checksum");
    }

    #[test]
    fn generate_strength() {
        for (strength, words) in [(128, 12), (160, 15), (192, 18), (224, 21), (256, 24)] {
            let mnemonic = generate_with_strength(strength)
                .unwrap_or_else(|e| panic!("generate({}) failed: {}", strength, e));
            assert_eq!(
                mnemonic.split_whitespace().count(),
                words,
                "generate({}) word count",
                strength
            );
            validate_mnemonic(&mnemonic);
        }
    }

    #[test]
    fn generate_default_and_repeated_calls() {
        for _ in 0..20 {
            let mnemonic = generate().unwrap();
            assert_eq!(mnemonic.split_whitespace().count(), 12);
            validate_mnemonic(&mnemonic);
        }
    }

    #[test]
    fn generate_invalid_strength() {
        for strength in [0, 1, 64, 129, 512] {
            assert!(
                generate_with_strength(strength).is_err(),
                "generate({}) should have failed",
                strength
            );
        }
    }

    #[test]
    fn generate_random_source_failure() {
        let result = generate_with_fill(128, |_| {
            Err(Error::Random(Box::new(std::io::Error::other(
                "entropy source unavailable",
            ))))
        });
        assert!(matches!(result, Err(Error::Random(_))));
        let err = result.unwrap_err();
        assert!(err.to_string().starts_with("read random bytes:"));
        let source = std::error::Error::source(&err).expect("error should expose its source");
        assert_eq!(source.to_string(), "entropy source unavailable");
    }

    #[test]
    fn wordlist_integrity() {
        assert_eq!(WORDLIST.len(), 2048);

        let mut hash = Sha256::new();
        for (i, w) in WORDLIST.iter().enumerate() {
            assert!(!w.is_empty(), "empty word at index {}", i);
            if i > 0 {
                assert!(
                    WORDLIST[i - 1] < *w,
                    "wordlist not sorted/unique at index {}: {:?} >= {:?}",
                    i,
                    WORDLIST[i - 1],
                    w
                );
            }
            hash.update(w.as_bytes());
            hash.update(b"\n");
        }

        let got = hex::encode(hash.finalize());
        assert_eq!(
            got, "2f5eed53a4727b4bf8880d8f3f199efc90e58503646d9ff8eff3a2ed3b24dbda",
            "wordlist hash mismatch"
        );
    }

    #[test]
    fn encode_official_vectors() {
        let cases: Vec<(&str, Vec<u8>, String)> = vec![
            (
                "128-bit zeros",
                vec![0u8; 16],
                format!("{}about", "abandon ".repeat(11)),
            ),
            (
                "256-bit zeros",
                vec![0u8; 32],
                format!("{}art", "abandon ".repeat(23)),
            ),
            (
                "128-bit 7f",
                vec![0x7f; 16],
                "legal winner thank year wave sausage worth useful legal winner thank yellow"
                    .to_string(),
            ),
            (
                "128-bit 80",
                vec![0x80; 16],
                "letter advice cage absurd amount doctor acoustic avoid letter advice cage above"
                    .to_string(),
            ),
            (
                "128-bit ff",
                vec![0xff; 16],
                format!("{}wrong", "zoo ".repeat(11)),
            ),
        ];

        for (name, entropy, want) in cases {
            let got = encode_secrets(&entropy).unwrap_or_else(|e| panic!("{}: {}", name, e));
            assert_eq!(got, want, "{}", name);
        }
    }

    /// Guards against dropping leading "abandon" words.
    #[test]
    fn encode_leading_zero_word() {
        let mut entropy = vec![0u8; 16];
        entropy[15] = 1; // top 11 bits are zero, first word index is 0

        let mnemonic = encode_secrets(&entropy).unwrap();
        let words: Vec<&str> = mnemonic.split_whitespace().collect();
        assert_eq!(words.len(), 12);
        assert_eq!(words[0], "abandon");
        validate_mnemonic(&mnemonic);
    }

    #[test]
    fn encode_invalid_entropy_length() {
        for n in [0, 1, 15, 17, 19, 21, 31, 33, 64] {
            assert!(
                encode_secrets(&vec![0u8; n]).is_err(),
                "encode_secrets({} bytes) should have failed",
                n
            );
        }
    }
}
