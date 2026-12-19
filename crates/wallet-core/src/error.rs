use std::fmt;

/// All errors surfaced by the wallet core.
///
/// Errors must never contain key material (mnemonic, passphrase, seed, private key).
#[derive(Debug, thiserror::Error)]
pub enum WalletError {
    #[error("助记词无效：{0}")]
    InvalidMnemonic(String),
    #[error("密码错误或密钥文件损坏")]
    InvalidPassword,
    #[error("尚未创建钱包")]
    KeystoreNotFound,
    #[error("钱包已锁定")]
    Locked,
    #[error("数据格式错误：{0}")]
    InvalidData(String),
    #[error("地址无效：{0}")]
    InvalidAddress(String),
    #[error("金额无效：{0}")]
    InvalidAmount(String),
    #[error("余额不足：{0}")]
    InsufficientFunds(String),
    #[error("网络请求失败：{0}")]
    Network(String),
    #[error("服务不可用：{0}")]
    Unavailable(String),
    #[error("交易广播失败：{0}")]
    Broadcast(String),
    #[error("文件读写失败：{0}")]
    Io(String),
    #[error("加密操作失败")]
    Crypto,
    #[error("{0}")]
    Other(String),
}

impl WalletError {
    pub fn other(msg: impl fmt::Display) -> Self {
        Self::Other(msg.to_string())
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
            Self::Network("请求超时，请检查网络后重试".into())
        } else if e.is_connect() {
            Self::Network("无法连接到服务，请检查网络后重试".into())
        } else {
            // Strip the request URL before surfacing the error: custom RPC
            // endpoints often embed API keys in the path or query string, and
            // error text is displayed in the UI.
            Self::Network(e.without_url().to_string())
        }
    }
}

pub type Result<T> = std::result::Result<T, WalletError>;
