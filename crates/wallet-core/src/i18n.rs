//! Lightweight i18n support: Chinese (default) and English.
//!
//! Chinese source strings are the lookup keys. UI and core code wrap every
//! user-visible Chinese literal with [`t`] (static text) or [`tf`] (template
//! with `{}` placeholders, translated before substitution so word order can
//! differ between languages). Unknown keys fall back to the Chinese source.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Zh,
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::Zh, Lang::En];

    pub fn code(self) -> &'static str {
        match self {
            Lang::Zh => "zh",
            Lang::En => "en",
        }
    }

    /// Name shown in the language switcher.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::Zh => "中文",
            Lang::En => "English",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        match code.trim().to_ascii_lowercase().as_str() {
            "zh" | "zh-cn" | "zh_cn" => Some(Lang::Zh),
            "en" | "en-us" | "en_us" | "en-gb" | "en_gb" => Some(Lang::En),
            _ => None,
        }
    }

    /// Resolve a persisted setting; missing/unknown values default to Chinese.
    pub fn from_setting(code: Option<&str>) -> Lang {
        code.and_then(Lang::from_code).unwrap_or(Lang::Zh)
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn current() -> Lang {
    match CURRENT.load(Ordering::Acquire) {
        1 => Lang::En,
        _ => Lang::Zh,
    }
}

pub fn set(lang: Lang) {
    CURRENT.store(
        match lang {
            Lang::Zh => 0,
            Lang::En => 1,
        },
        Ordering::Release,
    );
}

fn translate_in(lang: Lang, key: &str) -> &str {
    match lang {
        Lang::Zh => key,
        Lang::En => en(key).unwrap_or(key),
    }
}

/// Translate a Chinese source string for the current language.
///
/// The returned lifetime matches the input, so passing a string literal yields
/// a `&'static str`.
pub fn t(key: &str) -> &str {
    translate_in(current(), key)
}

fn tf_in(lang: Lang, template: &str, args: &[&str]) -> String {
    let translated = translate_in(lang, template);
    debug_assert_eq!(
        translated.matches("{}").count(),
        args.len(),
        "tf placeholder/argument mismatch for template {template:?}"
    );
    if args.is_empty() {
        return translated.to_string();
    }
    let mut out =
        String::with_capacity(translated.len() + args.iter().map(|a| a.len()).sum::<usize>());
    let mut rest = translated;
    let mut idx = 0;
    while let Some(pos) = rest.find("{}") {
        out.push_str(&rest[..pos]);
        if let Some(arg) = args.get(idx) {
            out.push_str(arg);
        } else {
            out.push_str("{}");
        }
        idx += 1;
        rest = &rest[pos + 2..];
    }
    out.push_str(rest);
    out
}

/// Translate a template containing `{}` placeholders and substitute `args` in
/// order.
pub fn tf(template: &str, args: &[&str]) -> String {
    tf_in(current(), template, args)
}

/// English lookup table keyed by the Chinese source text.
fn en(key: &str) -> Option<&'static str> {
    let value = match key {
        "1 小时" => "1 hour",
        "1 生成助记词" => "1 Generate mnemonic",
        "1. 选择助记词长度" => "1. Choose mnemonic length",
        "12 个单词" => "12 words",
        "2 备份确认" => "2 Backup check",
        "2. 可选：设置 BIP39 passphrase" => "2. Optional: set a BIP39 passphrase",
        "24 个单词" => "24 words",
        "3 设置密码" => "3 Set password",
        "BNB Smart Chain 主网" => "BNB Smart Chain Mainnet",
        "BNB Smart Chain 测试网" => "BNB Smart Chain Testnet",
        "BSC 主网" => "BSC Mainnet",
        "BSC 测试网" => "BSC Testnet",
        "BTC 数据来源" => "BTC data source",
        "Bitcoin Mainnet · 主网" => "Bitcoin Mainnet",
        "Bitcoin Testnet4 · 测试网" => "Bitcoin Testnet4",
        "Bitcoin 主网 · P2TR（bc1p…）" => "Bitcoin Mainnet · P2TR (bc1p…)",
        "Bitcoin 主网 · P2WPKH（bc1q…）" => "Bitcoin Mainnet · P2WPKH (bc1q…)",
        "Bitcoin 钱包" => "Bitcoin Wallet",
        "ERC-20 合约地址（0x 开头的 40 位十六进制）" => {
            "ERC-20 contract address (40 hex chars starting with 0x)"
        }
        "ETH 主网" => "ETH Mainnet",
        "EVM 地址无效" => "Invalid EVM address",
        "EVM 地址（ETH / BSC 通用）" => "EVM address (shared across ETH / BSC)",
        "EVM 收款地址" => "EVM receive address",
        "EVM 签名失败：{}" => "EVM signing failed: {}",
        "EVM 网络" => "EVM",
        "EVM 节点来源" => "EVM node source",
        "Ethereum Sepolia 测试网" => "Ethereum Sepolia Testnet",
        "Ethereum 主网" => "Ethereum Mainnet",
        "P2PKH 输入缺少前序交易" => "P2PKH input is missing the previous transaction",
        "P2PKH 输入缺少唯一签名" => "P2PKH input is missing a unique signature",
        "P2SH-P2WPKH 缺少 redeem script" => "P2SH-P2WPKH is missing the redeem script",
        "P2TR 输入缺少签名" => "P2TR input is missing a signature",
        "Passphrase（第 25 词）" => "Passphrase (25th word)",
        "RPC 地址不能包含用户名或密码" => "RPC URL must not include a username or password",
        "RPC 地址必须以 https:// 开头（本地测试仅允许 http://localhost 或 http://127.0.0.1）" => {
            "RPC URL must start with https:// (only http://localhost or http://127.0.0.1 is allowed for local testing)"
        }
        "RPC 地址无效" => "Invalid RPC URL",
        "RPC 地址无效：{}" => "Invalid RPC URL: {}",
        "RPC 地址缺少主机名" => "RPC URL is missing a host name",
        "RPC 节点" => "RPC node",
        "RPC 节点 chainId 不匹配（期望 {}，实际 {}）" => {
            "RPC node chainId mismatch (expected {}, got {})"
        }
        "RPC 节点来自 chainlist.org 并已校验 chainId；可在「设置」中重新测速或填写自定义 RPC。" => {
            "RPC nodes come from chainlist.org and are verified via chainId; you can re-probe or enter a custom RPC in Settings."
        }
        "RPC 请求超时，请稍后重试" => "RPC request timed out, please try again later",
        "RPC 返回的 gasPrice 为 0，请更换节点" => {
            "RPC returned gasPrice = 0, please choose another node"
        }
        "RPC 错误：{}" => "RPC error: {}",
        "SegWit 输入缺少唯一签名" => "SegWit input is missing a unique signature",
        "SegWit 输入缺少签名" => "SegWit input is missing a signature",
        "Taproot 输入缺少签名" => "Taproot input is missing a signature",
        "Testnet4 水龙头 ↗" => "Testnet4 faucet ↗",
        "UTXO 交易 ID 无效" => "Invalid UTXO transaction ID",
        "UTXO 或手续费已变化，请返回上一步重新预览并确认" => {
            "UTXOs or fees have changed, please go back and preview again"
        }
        "UTXO、推荐费率与广播均通过 mempool.space（主网 / Testnet4）。" => {
            "UTXOs, recommended fees and broadcasting all go through mempool.space (Mainnet / Testnet4)."
        }
        "chainlist 数据解析失败：{}" => "Failed to parse chainlist data: {}",
        "chainlist.org 的 rpcs.json，每 24 小时自动更新一次。" => {
            "chainlist.org's rpcs.json, refreshed automatically every 24 hours."
        }
        "chainlist.org 返回 HTTP {}" => "chainlist.org returned HTTP {}",
        "mempool.space 响应无法解析：{}" => "Could not parse mempool.space response: {}",
        "mempool.space 拒绝交易：{}" => "mempool.space rejected the transaction: {}",
        "mempool.space 返回 HTTP 404：交易不存在" => {
            "mempool.space returned HTTP 404: transaction not found"
        }
        "mempool.space 返回 HTTP {}：{}" => "mempool.space returned HTTP {}: {}",
        "passphrase 相当于第 25 个单词：请务必牢记并单独备份。遗失 passphrase 后，仅凭助记词无法恢复此钱包。" => {
            "The passphrase acts as the 25th word: remember it and back it up separately. If you lose the passphrase, the mnemonic alone cannot recover this wallet."
        }
        "settings.json 保存网络选择、RPC 配置与自定义代币；history.json 仅保存本机发起的发送记录。均不含私钥或助记词。" => {
            "settings.json stores network selection, RPC configuration and custom tokens; history.json stores only sends initiated on this device. Neither contains private keys or mnemonics."
        }
        "{} · 主网" => "{} · Mainnet",
        "{} · 测试网" => "{} · Testnet",
        "{} 个" => "{}",
        "{} 个输入 · {} vB" => "{} input(s) · {} vB",
        "{} 余额不足以支付金额和手续费上限（需要约 {} {}，可用 {} {}）" => {
            "Insufficient {} balance to cover the amount and max fee (need about {} {}, available {} {})"
        }
        "{} 余额不足（可用 {}）" => "Insufficient {} balance (available {})",
        "{} 原生资产" => "{} native asset",
        "{}：所有候选 RPC 均不可用" => "{}: all candidate RPCs are unavailable",
        "{}：没有可用的 RPC 节点，请检查网络或在设置中手动填写 RPC" => {
            "{}: no RPC node is available; check your network or enter an RPC manually in Settings"
        }
        "← 返回" => "← Back",
        "三档单价来自当前 RPC（EIP-1559 feeHistory 或 gasPrice），实际费用按链上 Gas 用量结算。" => {
            "Fee tiers come from the active RPC (EIP-1559 feeHistory or gasPrice); the actual cost is settled by on-chain gas usage."
        }
        "上一步" => "Back",
        "上限" => "Cap",
        "上限/预估" => "Max / Est.",
        "下一步" => "Next",
        "不支持的密钥库格式" => "Unsupported keystore format",
        "不能向零地址转账" => "Cannot send to the zero address",
        "两次输入的密码不一致" => "Passwords do not match",
        "主密钥派生失败：{}" => "Master key derivation failed: {}",
        "主网" => "Mainnet",
        "主网 Mainnet" => "Mainnet",
        "二维码生成失败" => "Failed to generate QR code",
        "交易 ID" => "Tx ID",
        "交易 ID (Txid)" => "Transaction ID (Txid)",
        "交易 ID 格式无效" => "Invalid transaction ID format",
        "Nonce：{}" => "Nonce: {}",
        "交易 nonce 过低，请刷新余额后重试" => {
            "Transaction nonce too low, refresh balances and try again"
        }
        "交易参数无效，请重新预览" => "Invalid transaction parameters, please preview again",
        "交易在链上执行失败（status = 0），手续费已消耗" => {
            "Transaction failed on-chain (status = 0); gas fee was consumed"
        }
        "交易已发送至网络。状态会自动更新到「发送记录」。" => {
            "Transaction sent to the network. Its status will update automatically in History."
        }
        "交易已广播" => "Transaction broadcast",
        "交易广播失败：{}" => "Transaction broadcast failed: {}",
        "交易执行被回滚（可能是代币余额不足或合约限制）" => {
            "Transaction reverted (possibly insufficient token balance or contract restriction)"
        }
        "交易未在 mempool.space 中找到（可能因手续费过低被节点丢弃，或尚未广播成功）" => {
            "Transaction not found on mempool.space (it may have been dropped for a low fee or never broadcast successfully)"
        }
        "交易预估失败：合约执行被回滚（请检查代币余额与收款地址）" => {
            "Transaction estimation failed: contract execution reverted (check token balance and recipient address)"
        }
        "仅已确认的 UTXO 可用于付款；待确认余额需等待区块确认。" => {
            "Only confirmed UTXOs can be spent; pending balance must wait for block confirmations."
        }
        "仅支持 12 或 24 个单词，收到 {}" => "Only 12 or 24 words are supported, got {}",
        "仅记录本机发起的发送交易，数据保存在本地。待确认交易会定时查询链上状态；如长时间未确认，请检查网络手续费是否过低。" => {
            "Only sends initiated on this device are recorded, stored locally. Pending transactions are checked periodically; if unconfirmed for a long time, check whether the fee was too low."
        }
        "付款" => "Send",
        "付款仅花费当前地址类型的已确认 UTXO，找零返回当前收款地址。费率与广播均通过 mempool.space。" => {
            "Sending spends only confirmed UTXOs of the current address type; change returns to the current receive address. Fees and broadcast go through mempool.space."
        }
        "代币 decimals() 返回值无效（仅支持 0–36）" => {
            "Invalid token decimals() value (only 0–36 supported)"
        }
        "代币合约" => "Token contract",
        "代币合约地址无效" => "Invalid token contract address",
        "代币将保存在本机并仅显示在 {} 网络中。" => "The token is stored locally and shown only on {}.",
        "代币符号（可选）" => "Token symbol (optional)",
        "任何人获得这些单词（及 passphrase）即可完全控制您的资产。请勿截图、拍照或发送给他人。" => {
            "Anyone with these words (and the passphrase) has full control of your assets. Do not screenshot, photograph or share them."
        }
        "余额不足：{}" => "Insufficient balance: {}",
        "余额加载失败：{}" => "Failed to load balance: {}",
        "余额（已确认 / 待确认）" => "Balance (confirmed / pending)",
        "保存发送记录后台任务失败：{}" => "Failed to save send history (background task): {}",
        "保存发送记录失败：{}" => "Failed to save send history: {}",
        "保存设置后台任务失败：{}" => "Failed to save settings (background task): {}",
        "保存设置失败：{}" => "Failed to save settings: {}",
        "候选节点与延迟" => "Candidate nodes and latency",
        "全部" => "All",
        "内置" => "Built-in",
        "再次输入密码" => "Confirm password",
        "创建异步运行时失败：{}" => "Failed to create async runtime: {}",
        "创建新钱包" => "Create New Wallet",
        "创建钱包" => "Create Wallet",
        "初始化网络客户端失败：{}" => "Failed to initialize HTTP client: {}",
        "初始化钱包服务失败：无法创建异步运行时" => {
            "Failed to initialize wallet service: cannot create async runtime"
        }
        "刷新" => "Refresh",
        "刷新 chainlist 缓存失败：{}" => "Failed to refresh chainlist cache: {}",
        "刷新中…" => "Refreshing…",
        "刷新余额" => "Refresh Balance",
        "刷新状态" => "Refresh Status",
        "前序交易与 UTXO 不匹配" => "Previous transaction does not match the UTXO",
        "前序交易数据格式无效" => "Invalid previous transaction data",
        "前序交易解析失败：{}" => "Failed to parse previous transaction: {}",
        "前往 Bitcoin 面板" => "Go to Bitcoin panel",
        "前往 EVM 面板" => "Go to EVM panel",
        "加密操作失败" => "Encryption operation failed",
        "加密方式" => "Encryption",
        "加载失败：{}" => "Failed to load: {}",
        "助记词" => "Mnemonic",
        "助记词口令" => "passphrase",
        "助记词与 passphrase 使用 Argon2id (64 MiB, t=3) 派生密钥，AES-256-GCM 加密后保存为 keystore.json；密码不落盘。" => {
            "The mnemonic and passphrase are encrypted with AES-256-GCM using a key derived via Argon2id (64 MiB, t=3) and stored in keystore.json; the password is never stored."
        }
        "助记词与私钥仅保存在本机，使用 Argon2id + AES-256-GCM 加密。GPWallet 不会上传您的密钥。" => {
            "The mnemonic and private keys stay on this device, encrypted with Argon2id + AES-256-GCM. GPWallet never uploads your keys."
        }
        "助记词或 passphrase 已修改，请重新点击「校验并预览地址」后确认" => {
            "The mnemonic or passphrase changed; click \"Verify & Preview Addresses\" again to confirm"
        }
        "助记词无效：{}" => "Invalid mnemonic: {}",
        "助记词（{} 个单词）· 请按顺序抄写并离线保存" => {
            "Mnemonic ({} words) · write them down in order and keep them offline"
        }
        "区块浏览器 ↗" => "Block explorer ↗",
        "区块高度响应无效" => "Invalid block height response",
        "半小时" => "30 min",
        "单词数量应为 12 或 24，当前为 {}" => "Word count must be 12 or 24, got {}",
        "原生币" => "Native",
        "原生币余额不足以支付金额和手续费" => {
            "Insufficient native balance to cover the amount and fee"
        }
        "发送" => "Send",
        "发送 BTC" => "Send BTC",
        "发送 {}" => "Send {}",
        "发送记录" => "History",
        "发送资产" => "Send asset",
        "取消" => "Cancel",
        "可用（已确认）：{} BTC" => "Available (confirmed): {} BTC",
        "可用：{} {}" => "Available: {} {}",
        "可选：BIP39 passphrase" => "Optional: BIP39 passphrase",
        "可选：BIP39 passphrase（第 25 词）" => "Optional: BIP39 passphrase (25th word)",
        "可选：BIP39 passphrase（第 25 词），留空则使用标准助记词" => {
            "Optional: BIP39 passphrase (25th word); leave blank for a standard mnemonic"
        }
        "可选：代币符号（合约 symbol() 不可用时手动填写）" => {
            "Optional: token symbol (enter manually if symbol() is unavailable)"
        }
        "合约 {}" => "Contract {}",
        "合约地址" => "Contract address",
        "合约地址应为 0x 开头的 40 位十六进制字符串" => {
            "Contract address must be a 40-character hex string starting with 0x"
        }
        "合约地址无效" => "Invalid contract address",
        "合约返回值过短" => "Contract return value too short",
        "合计支出" => "Total",
        "同一助记词在所有支持的 EVM 链（ETH / BSC 主网与测试网）上共用此地址（m/44'/60'/0'/0/0）。" => {
            "The same mnemonic shares this address across all supported EVM chains (ETH / BSC mainnet and testnet) (m/44'/60'/0'/0/0)."
        }
        "后台任务失败：{}" => "Background task failed: {}",
        "后台任务已取消" => "Background task cancelled",
        "在区块浏览器中查看 ↗" => "View in block explorer ↗",
        "在浏览器中查看 ↗" => "View in explorer ↗",
        "地址不属于当前网络" => "Address does not belong to the current network",
        "地址无效：{}" => "Invalid address: {}",
        "地址格式无效" => "Invalid address format",
        "备份确认已完成" => "Backup check complete",
        "复制 Txid" => "Copy Txid",
        "复制 passphrase" => "Copy passphrase",
        "复制助记词" => "Copy mnemonic",
        "复制地址" => "Copy address",
        "复制收款地址" => "Copy receive address",
        "多链桌面钱包" => "Multi-chain desktop wallet",
        "失败" => "Failed",
        "子密钥派生失败：{}" => "Child key derivation failed: {}",
        "存在同 nonce 的待处理交易，暂时无法替换" => {
            "A pending transaction with the same nonce exists; replacement is not possible now"
        }
        "完成" => "Done",
        "完成第一笔 BTC、EVM 或 Solana 转账后，交易会显示在这里。" => {
            "Your first BTC, EVM or Solana transfer will appear here."
        }
        "实际" => "Actual",
        "实际以链上 Gas 用量为准" => "Actual usage depends on on-chain gas",
        "密码" => "Password",
        "密码用于在本机加密保存助记词，至少 8 位。请勿与其他网站使用相同密码；GPWallet 无法帮您找回密码。" => {
            "The password encrypts the mnemonic on this device and must be at least 8 characters. Do not reuse a password from other sites; GPWallet cannot recover it for you."
        }
        "密码至少需要 8 个字符" => "Password must be at least 8 characters",
        "密码至少需要 8 位" => "Password must be at least 8 characters",
        "密码错误或密钥文件损坏" => "Wrong password or corrupted keystore file",
        "密码（至少 8 位）" => "Password (at least 8 characters)",
        "密钥库中的助记词无效" => "Mnemonic in the keystore is invalid",
        "密钥库损坏" => "Keystore is corrupted",
        "密钥派生参数无效" => "Invalid key derivation parameters",
        "导入助记词" => "Import Mnemonic",
        "导入并保存" => "Import & Save",
        "导航" => "Navigation",
        "将自动调用合约的 symbol() 与 decimals()（decimals 需在 0–36 之间）。若 symbol() 非标准或调用失败，请在上方手动填写符号后重试。" => {
            "The contract's symbol() and decimals() are read automatically (decimals must be 0–36). If symbol() is non-standard or fails, enter the symbol above and retry."
        }
        "小数位数不能超过 {} 位" => "Decimals cannot exceed {} places",
        "尚无候选节点，点击「重新拉取 chainlist 并测速」。" => {
            "No candidate nodes yet; click \"Re-fetch chainlist & Probe\"."
        }
        "尚未创建钱包" => "No wallet has been created yet",
        "尚未选择" => "Not selected",
        "已删除本地密钥，请使用助记词重新导入" => {
            "Local key deleted; import again with your mnemonic"
        }
        "已加密" => "Encrypted",
        "已复制{}" => "Copied {}",
        "已复制{}，30 秒后将自动清空剪贴板" => "Copied {}; clipboard will be cleared in 30 seconds",
        "已存在本地钱包，请先解锁或重置钱包" => {
            "A local wallet already exists; unlock or reset it first"
        }
        "已恢复自动选择 RPC 节点" => "Restored automatic RPC node selection",
        "已提交 · 等待确认" => "Submitted · awaiting confirmation",
        "已添加代币 {}（{}）" => "Added token {} ({})",
        "已确认" => "Confirmed",
        "已确认 UTXO" => "Confirmed UTXO",
        "已确认 · {}+ 确认" => "Confirmed · {}+ confirmations",
        "已确认 · {} 确认" => "Confirmed · {} confirmations",
        "已确认余额" => "Confirmed balance",
        "已确认余额 {} sat，需要约 {} sat（含手续费）" => {
            "Confirmed balance {} sat, need about {} sat (including fee)"
        }
        "已确认余额不足以支付手续费" => "Confirmed balance is insufficient to cover the fee",
        "已移除自定义代币" => "Removed custom token",
        "已解锁" => "Unlocked",
        "广播节点返回的交易 ID 与本地计算不一致" => {
            "Transaction ID returned by the broadcasting node does not match the local calculation"
        }
        "广播返回了意外的响应：{}" => "Broadcast returned an unexpected response: {}",
        "当前" => "Current",
        "当前 RPC：{}" => "Current RPC: {}",
        "当前为测试网 Testnet4，仅用于测试。测试币没有实际价值，可从水龙头领取。" => {
            "You are on Testnet4 for testing only. Test coins have no real value and can be obtained from the faucet."
        }
        "当前使用的 RPC" => "Current RPC",
        "当前地址没有已确认余额" => "Current address has no confirmed balance",
        "当前网络暂无自定义代币。" => "No custom tokens on this network yet.",
        "待确认" => "Pending",
        "必须是 https:// 地址（本地测试允许 http://localhost），且节点实际 chainId 必须等于 {}。" => {
            "Must be an https:// URL (http://localhost is allowed for local testing), and the node's actual chainId must equal {}."
        }
        "忘记密码？重置钱包" => "Forgot password? Reset wallet",
        "快" => "Fast",
        "恢复自动选择" => "Restore auto selection",
        "您已确认助记词备份，可直接继续设置本地解锁密码。" => {
            "Backup confirmed; you can continue to set the local unlock password."
        }
        "慢" => "Slow",
        "我已安全备份，下一步" => "I've backed it up safely, Next",
        "手续费" => "Fee",
        "手续费上限" => "Max fee",
        "手续费单价 (gwei / gas)" => "Fee unit price (gwei / gas)",
        "手续费获取失败：{}" => "Failed to fetch fees: {}",
        "手续费费率" => "Fee rate",
        "手续费费率 (sat/vB)" => "Fee rate (sat/vB)",
        "手续费（{}）：{}" => "Fee ({}): {}",
        "扫描二维码或复制地址收款。该地址由您的助记词确定性派生，可长期重复使用。" => {
            "Scan the QR code or copy the address to receive. It is deterministically derived from your mnemonic and can be reused long-term."
        }
        "找零" => "Change",
        "找零资金会继续计入本地址余额，可直接再次花费。" => {
            "Change stays in this address's balance and can be spent again directly."
        }
        "找零返回当前收款地址（/0/0）" => "Change returns to the current receive address (/0/0)",
        "推荐费率尚未加载完成，请稍候重试或选择自定义费率" => {
            "Recommended fees are not loaded yet; wait and retry, or choose a custom fee rate"
        }
        "推荐费率获取失败：{}" => "Failed to fetch recommended fees: {}",
        "提取已签名交易失败：{}" => "Failed to extract signed transaction: {}",
        "支持 12 或 24 个英文单词。点击「校验并预览地址」后，请核对派生地址再设置密码导入。" => {
            "Supports 12 or 24 English words. Click \"Verify & Preview Addresses\", double-check the derived addresses, then set a password to import."
        }
        "收款地址" => "Recipient address",
        "收款地址格式无效" => "Invalid recipient address format",
        "数据与安全" => "Data & Security",
        "数据格式错误：{}" => "Invalid data format: {}",
        "数据目录" => "Data directory",
        "文件读写失败：{}" => "File I/O failed: {}",
        "无效的文件路径" => "Invalid file path",
        "无法在当前目录初始化数据目录（{}），改用 {}" => {
            "Could not initialize the data directory in the current folder ({}); using {} instead"
        }
        "无法定位应用数据目录（{}），改用 {}" => {
            "Could not locate the app data directory ({}); using {} instead"
        }
        "无法确定应用数据目录" => "Could not determine the app data directory",
        "无法解析地址：{}" => "Could not parse address: {}",
        "无法读取代币 decimals()，请确认这是标准 ERC-20 合约：{}" => {
            "Could not read token decimals(); make sure this is a standard ERC-20 contract: {}"
        }
        "无法读取代币 symbol()，请手动填写代币符号后重试" => {
            "Could not read token symbol(); enter the token symbol manually and retry"
        }
        "无法连接到服务，请检查网络后重试" => {
            "Could not connect to the service; check your network and try again"
        }
        "时间：{}" => "Time: {}",
        "暂无余额数据，请点击刷新。" => "No balance data yet; click Refresh.",
        "暂无发送记录" => "No send history yet",
        "最大" => "Max",
        "最大 Gas 价格" => "Max gas price",
        "最快" => "Fastest",
        "服务不可用：{}" => "Service unavailable: {}",
        "未知代币，请先刷新代币列表" => "Unknown token; refresh the token list first",
        "未确认 UTXO" => "Unconfirmed UTXO",
        "本地加密存储 · 密钥不上传" => "Encrypted locally · keys never uploaded",
        "本地加密的多链桌面钱包，支持 Bitcoin、EVM 与 Solana 网络的收款与付款。" => {
            "A locally encrypted multi-chain desktop wallet for receiving and sending on Bitcoin, EVM and Solana networks."
        }
        "本地发送记录" => "Local send history",
        "本地记录" => "Local records",
        "构建 PSBT 失败：{}" => "Failed to build PSBT: {}",
        "标准" => "Standard",
        "校验失败：{}" => "Validation failed: {}",
        "校验并预览地址" => "Verify & Preview Addresses",
        "正在从 mempool.space 加载 UTXO…" => "Loading UTXOs from mempool.space…",
        "正在估算 {} 交易手续费…" => "Estimating {} transaction fee…",
        "正在加密保存…" => "Encrypting & saving…",
        "正在广播交易…" => "Broadcasting transaction…",
        "正在派生地址…" => "Deriving addresses…",
        "正在签名并广播交易…" => "Signing & broadcasting transaction…",
        "正在获取 UTXO 并计算手续费…" => "Fetching UTXOs and calculating fees…",
        "正在解锁…" => "Unlocking…",
        "正在计算最大金额…" => "Calculating max amount…",
        "正在连接 RPC 节点并读取余额…" => "Connecting to the RPC node and reading balances…",
        "正在重新广播交易…" => "Rebroadcasting transaction…",
        "正在处理…" => "Working…",
        "水龙头 {} ↗" => "Faucet {} ↗",
        "没有可花费的 UTXO" => "No spendable UTXOs",
        "没有通过 chainId 校验的节点。" => "No nodes passed the chainId check.",
        "派生地址预览（请核对）" => "Derived address preview (verify)",
        "派生路径 m/{}'/{}'/0'/0/0 · 找零返回当前收款地址" => {
            "Derivation path m/{}'/{}'/0'/0/0 · change returns to the current receive address"
        }
        "派生路径错误：{}" => "Invalid derivation path: {}",
        "测试网" => "Testnet",
        "测试网 Testnet4" => "Testnet4",
        "测试网水龙头：" => "Testnet faucets:",
        "测速中…" => "Probing…",
        "测速完成，已选择最优节点：{}" => "Probing complete; selected the fastest node: {}",
        "添加代币" => "Add Token",
        "添加自定义 ERC-20 代币" => "Add Custom ERC-20 Token",
        "点击「刷新余额」加载资产。" => "Click \"Refresh Balance\" to load assets.",
        "版本" => "Version",
        "生成助记词" => "Generate Mnemonic",
        "生成的单词数与请求不符" => "Generated word count does not match the request",
        "确认" => "Confirm",
        "确认交易" => "Confirm Transaction",
        "确认删除本地密钥" => "Delete Local Key",
        "确认备份：请按位置输入对应的单词" => "Confirm backup: enter the word at each position",
        "确认密码" => "Confirm password",
        "确认签名并广播" => "Sign & Broadcast",
        "移除" => "Remove",
        "第 {} 个单词" => "Word #{}",
        "第 {} 个单词不正确，请核对助记词后重试" => {
            "Word #{} is incorrect; check the mnemonic and try again"
        }
        "签名失败（{} 个输入）" => "Signing failed ({} inputs)",
        "签名结果缺少输入签名" => "Signed result is missing input signatures",
        "管理 {} 中手动导入的代币。内置代币（如 USDT/USDC）无需添加，可在 EVM 面板的「添加代币」中导入新的合约。" => {
            "Manage manually imported tokens on {}. Built-in tokens (e.g. USDT/USDC) need no setup; import new contracts via Add Token in the EVM panel."
        }
        "缺少 redeem script" => "Missing redeem script",
        "网络" => "Network",
        "网络请求失败：{}" => "Network request failed: {}",
        "自动选择" => "Auto",
        "自定义" => "Custom",
        "自定义 ERC-20 代币" => "Custom ERC-20 Tokens",
        "自定义 RPC" => "Custom RPC",
        "自定义 RPC 不可用：{}。请在设置中更换或恢复自动选择" => {
            "Custom RPC unavailable: {}. Change it in Settings or restore automatic selection"
        }
        "自定义 RPC 地址（https://...）" => "Custom RPC URL (https://...)",
        "自定义 RPC 已验证并启用" => "Custom RPC verified and enabled",
        "自定义代币数量已达上限（每个网络最多 {} 个）" => {
            "Custom token limit reached (at most {} per network)"
        }
        "自定义覆盖" => "Custom override",
        "自定义费率 (sat/vB)" => "Custom fee rate (sat/vB)",
        "自定义费率必须是整数（sat/vB）" => "Custom fee rate must be an integer (sat/vB)",
        "节点候选来自 chainlist.org，仅保留 HTTPS 地址，通过 eth_chainId 精确校验后才能使用，并按延迟排序。当前网络：{}。" => {
            "Candidates come from chainlist.org; only HTTPS URLs are kept and used after exact eth_chainId verification, sorted by latency. Current network: {}."
        }
        "获取前序交易失败（HTTP {}）：{}" => "Failed to fetch previous transaction (HTTP {}): {}",
        "获取区块高度失败（HTTP {}）" => "Failed to fetch block height (HTTP {})",
        "获取手续费" => "Fetch Fees",
        "获取推荐费率" => "Fetch Recommended Fees",
        "虚拟大小" => "Virtual size",
        "解锁" => "Unlock",
        "解锁钱包" => "Unlock Wallet",
        "计算中…" => "Calculating…",
        "设置" => "Settings",
        "设置本地解锁密码" => "Set Local Unlock Password",
        "设置本地解锁密码（至少 8 位）" => "Set local unlock password (at least 8 characters)",
        "该交易已在网络中" => "Transaction is already in the network",
        "该代币已在当前网络列表中" => "Token is already in the list for this network",
        "请与助记词分开妥善备份，恢复钱包时需要一并输入。" => {
            "Back it up separately from the mnemonic; it is required together when restoring the wallet."
        }
        "请仔细核对收款地址与金额：链上交易广播后不可撤销。" => {
            "Double-check the recipient address and amount: broadcast on-chain transactions are irreversible."
        }
        "请先填写收款地址，再计算最大可发送金额" => {
            "Enter a recipient address before calculating the max amount"
        }
        "请先点击「校验并预览地址」确认助记词正确" => {
            "Click \"Verify & Preview Addresses\" first to confirm the mnemonic"
        }
        "请求超时，请检查网络后重试" => "Request timed out; check your network and try again",
        "请确认以上地址与您原钱包中显示的一致（若使用了 passphrase，地址也会不同）。" => {
            "Confirm the addresses above match those in your original wallet (with a passphrase, the addresses differ)."
        }
        "请输入 RPC 地址（以 https:// 开头）" => "Enter an RPC URL (starting with https://)",
        "请输入代币合约地址" => "Enter a token contract address",
        "请输入助记词" => "Enter a mnemonic",
        "请输入密码" => "Enter a password",
        "请输入收款地址" => "Enter a recipient address",
        "请输入金额" => "Enter an amount",
        "读取合约中…" => "Reading contract…",
        "读取失败" => "Read failed",
        "读取失败：{}" => "Read failed: {}",
        "读取并添加" => "Read & Add",
        "费率必须在 1–100000 sat/vB 之间" => "Fee rate must be between 1 and 100000 sat/vB",
        "费率必须大于 0 sat/vB" => "Fee rate must be greater than 0 sat/vB",
        "费用模式" => "Fee mode",
        "资产" => "Assets",
        "输入 / 预估虚拟大小" => "Inputs / estimated vsize",
        "输入 12 或 24 个英文助记词，以空格分隔" => {
            "Enter 12 or 24 English mnemonic words separated by spaces"
        }
        "输入助记词" => "Enter mnemonic",
        "输入单词" => "Enter word",
        "输入密码解锁钱包" => "Enter password to unlock wallet",
        "输入本地密码以解密助记词并解锁钱包。" => {
            "Enter your local password to decrypt the mnemonic and unlock the wallet."
        }
        "输入金额不足以支付输出与手续费" => "Input amount is insufficient to cover outputs and fee",
        "返回修改" => "Edit",
        "选中的 UTXO 地址类型不一致" => "Selected UTXOs have inconsistent address types",
        "选中的 UTXO 存在重复" => "Selected UTXOs contain duplicates",
        "重新广播" => "Rebroadcast",
        "重新拉取 chainlist 并测速" => "Re-fetch chainlist & Probe",
        "重置将删除本机加密密钥文件。您必须拥有助记词（及 passphrase）才能重新导入并恢复钱包。设置与发送记录会保留。" => {
            "Resetting deletes the local encrypted keystore. You must have the mnemonic (and passphrase) to re-import and restore the wallet. Settings and send history are kept."
        }
        "重试" => "Retry",
        "金额" => "Amount",
        "金额不能为负数" => "Amount cannot be negative",
        "金额只能包含数字和小数点" => "Amount may only contain digits and a decimal point",
        "金额必须大于 0" => "Amount must be greater than 0",
        "金额无效：{}" => "Invalid amount: {}",
        "金额格式无效" => "Invalid amount format",
        "金额过大" => "Amount too large",
        "金额过大，超出可表示范围" => "Amount too large, out of representable range",
        "钱包已锁定" => "Wallet is locked",
        "锁定钱包" => "Lock Wallet",
        "错误：{}" => "Error: {}",
        "随机数生成失败：{}" => "Random number generation failed: {}",
        "预估手续费" => "Estimated fee",
        "验证中…" => "Verifying…",
        "验证并使用" => "Verify & Use",
        "语言" => "Language",
        "界面语言" => "Interface language",
        // ---- Solana ----
        "SOL 余额不足以支付手续费上限（需要约 {} SOL，可用 {} SOL）" => {
            "Insufficient SOL to cover the max fee (about {} SOL needed, {} SOL available)"
        }
        "SPL 代币铸造地址（base58）" => "SPL token mint address (base58)",
        "Solana RPC 节点" => "Solana RPC node",
        "Solana RPC 节点 genesis hash 不匹配（期望 {}，实际 {}）" => {
            "Solana RPC node genesis hash mismatch (expected {}, got {})"
        }
        "Solana RPC 节点已通过 genesis hash 校验；可在「设置」中重新测速或填写自定义 RPC。" => {
            "The Solana RPC node passed the genesis-hash check; re-probe it or set a custom RPC in Settings."
        }
        "Solana RPC 返回无法解析：{}" => "Unreadable Solana RPC response: {}",
        "Solana RPC 返回的 genesis hash 无效" => "The Solana RPC returned an invalid genesis hash",
        "Solana RPC 错误：{}" => "Solana RPC error: {}",
        "Solana 余额响应无效" => "Invalid Solana balance response",
        "Solana 地址无效" => "Invalid Solana address",
        "Solana 地址（m/44'/501'/0'/0'）" => "Solana address (m/44'/501'/0'/0')",
        "Solana 收款地址" => "Solana receiving address",
        "Solana 自定义 RPC 地址（https://...）" => "Custom Solana RPC URL (https://...)",
        "Solana 节点来源" => "Solana node source",
        "Solana 主网" => "Solana Mainnet",
        "Solana Devnet 测试网" => "Solana Devnet Testnet",
        "交易在链上执行失败（Solana 交易错误），手续费已消耗" => {
            "Transaction failed on-chain (Solana transaction error); the fee was consumed"
        }
        "交易未在 Solana 网络中找到（区块哈希可能已过期，请重新发送）" => {
            "Transaction not found on Solana (its blockhash may have expired; please resend)"
        }
        "交易模拟失败：{}" => "Transaction simulation failed: {}",
        "交易程序地址缺失" => "Missing transaction program address",
        "交易签名账户数量超出限制" => "Transaction has too many signer accounts",
        "交易账户地址缺失" => "Missing transaction account address",
        "交易账户排序失败" => "Failed to order transaction accounts",
        "交易账户数量超出限制" => "Transaction has too many accounts",
        "代币 decimals 超出支持范围（0–18）" => "Token decimals out of the supported range (0–18)",
        "代币余额响应无效" => "Invalid token balance response",
        "代币铸造地址" => "Token mint address",
        "代币铸造地址不存在" => "Token mint address does not exist",
        "代币铸造地址应为 32 字节 base58 地址" => {
            "Token mint address must be a 32-byte base58 address"
        }
        "代币铸造地址无效" => "Invalid token mint address",
        "优先费价格" => "Priority fee price",
        "优先费价格 (µLamports / CU)" => "Priority fee price (µLamports / CU)",
        "区块哈希已过期，请重试" => "Blockhash has expired; please retry",
        "区块哈希格式无效" => "Invalid blockhash format",
        "可选：代币符号（铸造账户无元数据时手动填写）" => {
            "Optional: token symbol (fill in manually when the mint has no metadata)"
        }
        "同一助记词在 Solana 主网与 Devnet 上共用此地址（m/44'/501'/0'/0'，与 Phantom / Solflare 默认路径一致）。" => {
            "The same mnemonic yields this address on Solana mainnet and Devnet (m/44'/501'/0'/0', the Phantom/Solflare default path)."
        }
        "已移除自定义 SPL 代币" => "Removed custom SPL token",
        "广播返回了意外的响应：签名缺失" => "Unexpected broadcast response: missing signature",
        "当前网络暂无自定义 SPL 代币。" => "No custom SPL tokens on this network yet.",
        "将读取铸造账户的 decimals 与 Metaplex 元数据中的符号；若元数据缺失，请手动填写符号后重试。" => {
            "Reads decimals from the mint account and the symbol from Metaplex metadata; if the metadata is missing, enter the symbol manually and retry."
        }
        "接收方代币账户" => "Recipient token account",
        "无法获取最近的区块哈希" => "Failed to fetch the latest blockhash",
        "无法读取代币符号，请手动填写代币符号后重试" => {
            "Failed to read the token symbol; enter it manually and retry"
        }
        "暂无候选节点，点击「重新测速」" => "No candidate nodes yet; click \"Re-probe\"",
        "未知错误" => "Unknown error",
        "正在连接 Solana RPC 并读取余额…" => "Connecting to the Solana RPC and reading balances…",
        "没有通过 genesis hash 校验的节点。" => "No node passed the genesis-hash check.",
        "派生地址无效" => "Invalid derived address",
        "派生地址种子过长" => "Derivation seed is too long",
        "添加自定义 SPL 代币" => "Add Custom SPL Token",
        "点击「刷新余额」加载 Solana 资产。" => {
            "Click \"Refresh Balance\" to load Solana assets."
        }
        "自定义 SPL 代币" => "Custom SPL tokens",
        "节点候选为 Solana 公共 RPC，已通过 genesis hash 校验，并按延迟排序。当前网络：{}。" => {
            "Candidates are public Solana RPCs verified through the genesis hash and sorted by latency. Current network: {}."
        }
        "该地址不是 SPL Token 或 Token-2022 铸造账户" => {
            "That address is not an SPL Token or Token-2022 mint account"
        }
        "请输入代币铸造地址" => "Enter a token mint address",
        "读取铸造账户中…" => "Reading mint account…",
        "重新测速" => "Re-probe",
        "铸造 {}" => "Mint {}",
        "铸造账户数据过短" => "Mint account data is too short",
        "需创建（约 {} SOL 租金）" => "Will be created (about {} SOL rent)",
        "三档优先费来自当前 RPC 的最近区块；SPL 转账如需为收款方创建代币账户，会额外消耗约 {} SOL 租金。" => {
            "Tiers come from recent blocks on the current RPC; SPL transfers that must create the recipient's token account cost about {} SOL in rent."
        }
        "暂不支持 Token-2022 铸造的代币，请使用经典 SPL Token" => {
            "Token-2022 mints are not supported yet; use a classic SPL Token mint"
        }
        "设置页的网络选择仅影响本页；Solana 面板的网络请在面板顶部切换。" => {
            "The network chosen here only affects this page; switch the Solana panel's network at the top of that panel."
        }
        "正在测速或验证 RPC，请稍候" => "Probing or verifying the RPC, please wait",
        "管理 {} 中手动导入的 SPL 代币（按铸造地址）。USDT/USDC 等内置代币无需添加，可在 Solana 面板的「添加代币」中导入新的铸造地址。" => {
            "Manage SPL tokens imported manually for {} (by mint address). Built-in tokens such as USDT/USDC need no import; add new mints from the Solana panel's \"Add Token\"."
        }
        "必须是 https:// 地址（本地测试允许 http://localhost），且节点必须返回与所选网络一致的 genesis hash。" => {
            "Must be an https:// URL (http://localhost is allowed for local testing), and the node must return the genesis hash of the selected network."
        }
        "前往 Solana 面板" => "Go to Solana panel",
        "Solana 公共 RPC（主网 / Devnet），通过 getGenesisHash 校验网络与延迟。" => {
            "Public Solana RPCs (mainnet / Devnet), checked via getGenesisHash for network and latency."
        }
        _ => return None,
    };
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                rs_files(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }

    /// Collect every string literal passed directly to `t(...)` or `tf(...)`.
    fn literal_keys(src: &str) -> Vec<String> {
        let bytes = src.as_bytes();
        let mut keys = Vec::new();
        let mut i = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            // Skip string literals so their contents are not scanned.
            if b == b'"' {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                continue;
            }
            // Skip line comments.
            if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            let prev_is_ident =
                i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            let is_tf = bytes[i..].starts_with(b"tf(");
            let is_t = b == b't' && i + 1 < bytes.len() && bytes[i + 1] == b'(';
            if prev_is_ident || !(is_t || is_tf) {
                i += 1;
                continue;
            }
            let mut j = if is_tf { i + 3 } else { i + 2 };
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j >= bytes.len() || bytes[j] != b'"' {
                i += if is_tf { 3 } else { 2 };
                continue;
            }
            j += 1;
            let mut key = String::new();
            while j < bytes.len() && bytes[j] != b'"' {
                if bytes[j] == b'\\' && j + 1 < bytes.len() {
                    match bytes[j + 1] {
                        b'n' => key.push('\n'),
                        b't' => key.push('\t'),
                        b'r' => key.push('\r'),
                        b'"' => key.push('"'),
                        b'\\' => key.push('\\'),
                        other => {
                            key.push('\\');
                            key.push(other as char);
                        }
                    }
                    j += 2;
                } else {
                    let ch = src[j..].chars().next().expect("valid utf-8");
                    key.push(ch);
                    j += ch.len_utf8();
                }
            }
            keys.push(key);
            i = j + 1;
        }
        keys
    }

    /// Every literal key passed to `t()`/`tf()` in any workspace crate must
    /// have an English entry, so new UI text cannot silently fall back to
    /// Chinese in English mode.
    #[test]
    fn all_literal_keys_have_english_translations() {
        let crates_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates directory")
            .to_path_buf();
        let mut files = Vec::new();
        rs_files(&crates_dir, &mut files);
        assert!(
            !files.is_empty(),
            "no Rust sources found under {crates_dir:?}"
        );
        let mut checked = 0usize;
        for path in files {
            let src = std::fs::read_to_string(&path).expect("read Rust source");
            for key in literal_keys(&src) {
                checked += 1;
                assert!(
                    en(&key).is_some(),
                    "missing English translation for {key:?} used in {}",
                    path.display()
                );
            }
        }
        assert!(
            checked > 400,
            "expected to scan many literal keys, got {checked}"
        );
    }

    #[test]
    fn chinese_is_default_and_passthrough() {
        assert_eq!(Lang::from_setting(None), Lang::Zh);
        assert_eq!(Lang::from_setting(Some("unknown")), Lang::Zh);
        assert_eq!(translate_in(Lang::Zh, "刷新"), "刷新");
        assert_eq!(translate_in(Lang::Zh, "未翻译的文本"), "未翻译的文本");
        assert_eq!(Lang::from_code("EN"), Some(Lang::En));
        assert_eq!(Lang::from_code("zh-CN"), Some(Lang::Zh));
    }

    #[test]
    fn english_lookup_and_templates() {
        assert_eq!(translate_in(Lang::En, "刷新"), "Refresh");
        assert_eq!(translate_in(Lang::En, "未翻译的文本"), "未翻译的文本");
        assert_eq!(tf_in(Lang::En, "已复制{}", &["address"]), "Copied address");
        assert_eq!(tf_in(Lang::Zh, "已复制{}", &["地址"]), "已复制地址");
        assert_eq!(
            tf_in(
                Lang::En,
                "已确认余额 {} sat，需要约 {} sat（含手续费）",
                &["1000", "2000"]
            ),
            "Confirmed balance 1000 sat, need about 2000 sat (including fee)"
        );
        // Placeholders keep their order in the translated template.
        assert_eq!(
            tf_in(
                Lang::En,
                "RPC 节点 chainId 不匹配（期望 {}，实际 {}）",
                &["1", "2"]
            ),
            "RPC node chainId mismatch (expected 1, got 2)"
        );
    }
}
