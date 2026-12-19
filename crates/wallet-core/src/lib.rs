//! GPWallet core library: keys, keystore, BTC and EVM chain logic.
//! No UI dependencies; every module is unit-testable offline.

pub mod btc;
pub mod config;
pub mod error;
pub mod evm;
pub mod hd;
pub mod history;
pub mod i18n;
pub mod keystore;
pub mod mnemonic;
pub mod service;
mod storage;

pub use error::{Result, WalletError};
