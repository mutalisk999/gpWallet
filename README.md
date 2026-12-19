# GPWallet

A local, encrypted, multi-chain desktop wallet built with Rust + GPUI (Windows-first), supporting receive and send for **Bitcoin** and **EVM (ETH / BSC)**. The interface supports Chinese (default) and English.

[中文说明](README_CN.md)

## Features

- **Mnemonic wallet**: `safe-mnemonic` generates 12 / 24-word mnemonics with an optional BIP39 passphrase (25th word); import validates the checksum and previews derived addresses.
- **Local encrypted storage**: Argon2id (64 MiB, t=3, p=1) + AES-256-GCM encrypts the mnemonic and passphrase in `keystore.json`; the password is never stored; secrets are zeroized on lock.
- **Bitcoin**:
  - Mainnet and Testnet4;
  - Four address types derived from the same mnemonic: P2PKH (`m/44'`), P2SH-P2WPKH (`m/49'`), P2WPKH (`m/84'`), P2TR / BIP86 (`m/86'`); Testnet4 uses coin type `1'`;
  - UTXOs, recommended fees and broadcast all go through mempool.space; three fee tiers (fastest / half-hour / 1-hour, plus custom sat/vB); only confirmed UTXOs are spent; largest-first coin selection with a 10% vsize margin, dust change folded into the fee, RBF sequence numbers;
  - Local PSBT signing (ECDSA / Schnorr key-path);
  - Change is returned to the current address type's receive address (`/0/0`); change UTXOs previously received on the legacy change branch (`/1/0`) remain visible in the balance and spendable.
- **EVM**:
  - Ethereum Mainnet / Sepolia and BNB Smart Chain Mainnet / BSC Testnet, sharing the `m/44'/60'/0'/0/0` address;
  - RPC endpoints come from chainlist.org (24-hour cache); only HTTPS candidates are kept, verified by `eth_chainId`, probed concurrently and ranked by latency; built-in fallback endpoints; custom RPC override with mandatory chainId verification;
  - Native coin + built-in tokens (ETH USDT/USDC, BSC USDT/USDC, Sepolia USDC) + custom ERC-20 import (reads `symbol()` / `decimals()`);
  - EIP-1559 preferred, automatic fallback to legacy pricing (e.g. BSC); three fee tiers (slow / standard / fast, shown in gwei per gas) derived from the active RPC (`eth_feeHistory` reward percentiles on EIP-1559 chains, `eth_gasPrice` based tiers on legacy chains); local signing, serialized nonces, pending records after broadcast.
- **Send history**: records only transactions initiated on this machine (`history.json`); automatically refreshes BTC confirmation counts and EVM receipt status.
- **UI**: dark theme built on GPUI 0.3 (via `gpui-kit 1.0.0`); default window 1220×800, vertical scrollbar when content overflows; release builds use the Windows GUI subsystem so no console window opens.
- **Internationalization**: Chinese (default) and English UI, switchable from the language buttons on the unlock/welcome screens, the top bar, or the Settings page; the choice is saved in `settings.json` (`language`) and persists across restarts.

## Build & Run

```bash
cargo run -p wallet-app --release
# or a debug build
cargo run -p wallet-app
```

Data directory: `%APPDATA%\gpwallet\gpWallet` on Windows (`keystore.json`, `settings.json`, `history.json`).

## Tests

```bash
# Offline unit tests (mnemonic, derivation vectors, keystore, BTC coin selection and signing/verification for all four script types, EVM amount/calldata/chainlist, service lifecycle, etc.)
cargo test -p wallet-core
cargo test -p wallet-app

# Read-only live smoke tests (mempool.space, chainlist.org, Sepolia / BSC Testnet RPC)
cargo test -p wallet-core --test live_smoke -- --ignored --nocapture
```

## Project Layout

```
crates/
  wallet-core/   core library (no UI dependency)
    src/btc/      addresses/networks, mempool.space client, coin selection, PSBT build & signing
    src/evm/      chain config, chainlist discovery & probing, RPC wrapper, tokens, transaction signing
    src/service/  WalletService facade: dedicated tokio runtime + oneshot bridge to GPUI
    src/config.rs, history.rs, keystore.rs, mnemonic.rs, hd.rs ...
  wallet-app/    GPUI desktop UI
    src/app.rs    root entity, state, async tasks and polling
    src/views/    onboarding / btc / evm / send / history / settings / shell
    src/widgets.rs, theme.rs
vendor/
  safe-mnemonic/     https://github.com/mutalisk999/safe-mnemonic-rs (pinned commit, unmodified)
  gpui/, gpui-macros/, gpui-pre-macros/   patches for building on a stable toolchain
```

## Third-party Patches

`vendor/gpui`, `vendor/gpui-macros` and `vendor/gpui-pre-macros` are minimal patches over the same crate versions from crates.io (applied via `[patch.crates-io]`) so the project builds on a stable Rust toolchain (replacing unstable APIs such as `std::mem::DropGuard` and `str::trim_prefix`). See `vendor/PATCHES.md` for details.

## Security Notes

- Mnemonics, passphrases, seeds and private keys live only in zeroizing memory inside the core library; the UI holds only DTOs and the temporary strings shown on the backup page.
- Error messages and logs never contain key material; wrong password and authentication failure produce the same generic message (corrupt-file format errors are reported separately).
- Retrying a failed broadcast reuses the same signed transaction (same txid) to avoid double payments; when the broadcast result is ambiguous, on-chain status is checked before retrying.
- Every send shows a confirmation screen first (network, address, amount, fee); on-chain transactions are irreversible — always double-check the recipient address.
