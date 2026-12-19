# GPWallet

使用 Rust + GPUI 开发的本地加密多链桌面钱包（Windows 优先），支持 **Bitcoin** 与 **EVM（ETH / BSC）** 的收款与付款。界面支持中文（默认）与英文。

[English README](README.md)

## 功能

- **助记词钱包**：`safe-mnemonic` 生成 12 / 24 词助记词，支持可选 BIP39 passphrase（第 25 词）；支持导入助记词（校验 checksum 并预览派生地址）。
- **本地加密存储**：Argon2id (64 MiB, t=3, p=1) + AES-256-GCM 加密保存助记词与 passphrase 于 `keystore.json`；密码不落盘；锁定后清空内存中的密钥材料。
- **Bitcoin**：
  - 主网与 Testnet4；
  - 同一助记词派生 4 种地址：P2PKH（m/44'）、P2SH-P2WPKH（m/49'）、P2WPKH（m/84'）、P2TR / BIP86（m/86'），测试网使用 coin type 1'；
  - UTXO、推荐费率与广播全部通过 mempool.space；三档手续费单价（最快 / 半小时 / 1 小时）+ 自定义 sat/vB；仅花费已确认 UTXO；最大优先选币、10% 虚拟大小余量、dust 找零并入手续费、RBF 序列号；
  - PSBT 本地签名（ECDSA / Schnorr key-path）；
  - 找零返回当前地址类型的收款地址（`/0/0`）；此前遗留在旧找零分支（`/1/0`）上的 UTXO 仍计入余额并可正常花费。
- **EVM**：
  - Ethereum 主网 / Sepolia、BNB Smart Chain 主网 / BSC 测试网，共用 `m/44'/60'/0'/0/0` 地址；
  - RPC 节点来自 chainlist.org（24 小时缓存），仅保留 HTTPS 候选，按 `eth_chainId` 校验后并发测速择优；内置兜底节点；支持自定义 RPC 覆盖并强制校验 chainId；
  - 原生币 + 内置代币（ETH USDT/USDC、BSC USDT/USDC、Sepolia USDC）+ 自定义 ERC-20 导入（自动读取 `symbol()` / `decimals()`）；
  - EIP-1559 优先，BSC 等场景自动回退 legacy；三档手续费单价（慢 / 标准 / 快，单位 gwei/gas）由当前 RPC 推导（EIP-1559 链取 `eth_feeHistory` 奖励分位，legacy 链基于 `eth_gasPrice`）；本地签名、nonce 串行化、广播后记录 pending。
- **发送记录**：仅记录本机发起的发送交易（`history.json`），自动刷新 BTC 确认数与 EVM 回执状态。
- **界面**：深色主题，GPUI 0.3（通过 `gpui-kit 1.0.0`）；默认窗口 1220×800，内容超出高度时显示垂直滚动条；Release 构建使用 Windows GUI 子系统，启动不弹出控制台窗口。
- **国际化**：支持中文（默认）与英文界面，可在解锁/欢迎页右上角、顶栏或「设置」页切换语言；选择保存在 `settings.json` 的 `language` 字段中，重启后保持。

## 构建与运行

```bash
cargo run -p wallet-app --release
# 或调试构建
cargo run -p wallet-app
```

数据目录：`%APPDATA%\gpwallet\gpWallet`（Windows）（`keystore.json`、`settings.json`、`history.json`）。

## 测试

```bash
# 离线单测（助记词、派生向量、keystore、BTC 选币与 4 种脚本类型签名验签、EVM 金额/calldata/chainlist、服务层生命周期等）
cargo test -p wallet-core
cargo test -p wallet-app

# 只读实网冒烟（mempool.space、chainlist.org、Sepolia / BSC 测试网 RPC）
cargo test -p wallet-core --test live_smoke -- --ignored --nocapture
```

## 工程结构

```
crates/
  wallet-core/   核心库（无 UI 依赖）
    src/btc/      地址/网络、mempool.space 客户端、选币、PSBT 构建与签名
    src/evm/      链配置、chainlist 发现与测速、RPC 封装、代币、交易签名
    src/service/  WalletService 门面：独立 tokio 运行时 + oneshot 桥接 GPUI
    src/config.rs, history.rs, keystore.rs, mnemonic.rs, hd.rs ...
  wallet-app/    GPUI 桌面界面
    src/app.rs    根 Entity、状态、异步任务与轮询
    src/views/    onboarding / btc / evm / send / history / settings / shell
    src/widgets.rs, theme.rs
vendor/
  safe-mnemonic/     https://github.com/mutalisk999/safe-mnemonic-rs（固定 commit，未修改）
  gpui/, gpui-macros/, gpui-pre-macros/   稳定版工具链编译补丁
```

## 第三方补丁

`vendor/gpui`、`vendor/gpui-macros`、`vendor/gpui-pre-macros` 是对 crates.io 上同版本源码的最小补丁（通过 `[patch.crates-io]` 生效），用于在稳定版 Rust 工具链上编译（替换了 `std::mem::DropGuard`、`str::trim_prefix` 等尚未稳定的 API）。详见 `vendor/PATCHES.md`。

## 安全说明

- 助记词、passphrase、种子、私钥仅在核心库的零化内存中；UI 仅持有 DTO 与备份页展示用的临时字符串。
- 错误信息与日志不包含任何密钥材料；密码错误与认证失败统一提示（文件格式损坏单独提示）。
- 发送失败重试时复用同一笔已签名交易（相同 txid），避免重复转账；广播结果不明确时先查询链上状态再决定是否重试。
- 发送交易前总是先展示确认页（网络、地址、金额、手续费）；链上交易不可撤销，请务必核对收款地址。
