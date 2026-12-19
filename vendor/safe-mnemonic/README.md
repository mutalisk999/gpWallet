# safe_mnemonic

A minimal BIP39 mnemonic generator written in Rust.

Compatible with [python-mnemonic](https://github.com/trezor/python-mnemonic/)
and other BIP39-compliant wallets (English wordlist).

## Usage

```rust
fn main() {
    // 128-bit entropy (default), 12 words.
    match safe_mnemonic::generate() {
        Ok(mnemonic) => println!("{}", mnemonic),
        Err(e) => eprintln!("error: {}", e),
    }

    // 256-bit entropy, 24 words.
    match safe_mnemonic::generate_with_strength(256) {
        Ok(mnemonic) => println!("{}", mnemonic),
        Err(e) => eprintln!("error: {}", e),
    }
}
```

## API

### `pub fn generate() -> Result<String, Error>`

Generates a BIP39 mnemonic sentence using 128-bit strength (12 words).

### `pub fn generate_with_strength(strength: usize) -> Result<String, Error>`

Generates a BIP39 mnemonic sentence with the given strength in bits.

* `strength` must be one of `128`, `160`, `192`, `224`, `256`, producing 12,
  15, 18, 21 or 24 words respectively.
* Returns an error for an invalid strength or if the system random number
  generator fails.

## Security

* Entropy is read directly from the operating system's cryptographically secure
  random number generator via `getrandom`. A failure to read random bytes
  returns an error instead of silently continuing.
* The temporary entropy buffer is zeroized after encoding (via `zeroize`).
* Output follows BIP39: the standard English wordlist (2048 words), fixed word
  count (12/15/18/21/24) and a SHA-256 checksum.
* The generated mnemonic is sensitive key material: do not log it, and store
  backups offline.
* This library only generates the mnemonic. Wallet security also depends on
  secure seed derivation (PBKDF2), passphrase handling and backup storage.
