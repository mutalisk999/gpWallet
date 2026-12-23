use std::fmt;

use crate::i18n::{t, tf};

/// All errors surfaced by the wallet core.
///
/// Errors must never contain key material (mnemonic, passphrase, seed, private key).
#[derive(Debug)]
pub enum WalletError {
    InvalidMnemonic(String),
    InvalidPassword,
    KeystoreNotFound,
    Locked,
    InvalidData(String),
    InvalidAddress(String),
    InvalidAmount(String),
    InsufficientFunds(String),
    Network(String),
    Unavailable(String),
    Broadcast(String),
    /// A Solana transaction's blockhash expired before it landed; the signed
    /// bytes can never be accepted, so retrying them is pointless.
    BroadcastBlockhashExpired,
    Io(String),
    Crypto,
    Other(String),
}

impl fmt::Display for WalletError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMnemonic(detail) => f.write_str(&tf("助记词无效：{}", &[detail])),
            Self::InvalidPassword => f.write_str(t("密码错误或密钥文件损坏")),
            Self::KeystoreNotFound => f.write_str(t("尚未创建钱包")),
            Self::Locked => f.write_str(t("钱包已锁定")),
            Self::InvalidData(detail) => f.write_str(&tf("数据格式错误：{}", &[detail])),
            Self::InvalidAddress(detail) => f.write_str(&tf("地址无效：{}", &[detail])),
            Self::InvalidAmount(detail) => f.write_str(&tf("金额无效：{}", &[detail])),
            Self::InsufficientFunds(detail) => f.write_str(&tf("余额不足：{}", &[detail])),
            Self::Network(detail) => f.write_str(&tf("网络请求失败：{}", &[detail])),
            Self::Unavailable(detail) => f.write_str(&tf("服务不可用：{}", &[detail])),
            Self::Broadcast(detail) => f.write_str(&tf("交易广播失败：{}", &[detail])),
            Self::BroadcastBlockhashExpired => {
                f.write_str(&tf("交易广播失败：{}", &[t("区块哈希已过期，请重试")]))
            }
            Self::Io(detail) => f.write_str(&tf("文件读写失败：{}", &[detail])),
            Self::Crypto => f.write_str(t("加密操作失败")),
            Self::Other(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for WalletError {}

impl WalletError {
    pub fn other(msg: impl fmt::Display) -> Self {
        Self::Other(msg.to_string())
    }

    /// True when a Solana broadcast failed because its blockhash expired: the
    /// signed bytes can never land, so callers must prepare a fresh transaction
    /// instead of resending the same one.
    pub fn is_expired_blockhash(&self) -> bool {
        matches!(self, Self::BroadcastBlockhashExpired)
    }
}

impl From<std::io::Error> for WalletError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

impl From<serde_json::Error> for WalletError {
    fn from(e: serde_json::Error) -> Self {
        Self::InvalidData(e.to_string())
    }
}

impl From<reqwest::Error> for WalletError {
    fn from(e: reqwest::Error) -> Self {
        if e.is_timeout() {
            Self::Network(t("请求超时，请检查网络后重试").into())
        } else if e.is_connect() {
            Self::Network(t("无法连接到服务，请检查网络后重试").into())
        } else {
            // Strip the request URL before surfacing the error: custom RPC
            // endpoints often embed API keys in the path or query string, and
            // error text is displayed in the UI.
            Self::Network(e.without_url().to_string())
        }
    }
}

pub type Result<T> = std::result::Result<T, WalletError>;
