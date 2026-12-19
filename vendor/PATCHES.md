# 第三方 crate 补丁说明

`gpui` 0.3.0 及其宏 crate 在发布时使用了尚未在稳定版 Rust（本仓库使用 1.99.0 stable）稳定的 std API。
以下目录复制自 crates.io（rsproxy 镜像）同版本源码，仅做使编译通过的最小修改，并在根目录
`Cargo.toml` 的 `[patch.crates-io]` 中生效：

- `gpui-macros` 0.3.0：`src/derive_inspector_reflection.rs` 中 `str::trim_prefix(' ')` → `str::strip_prefix(' ').unwrap_or(&line)`。
- `gpui-pre-macros` 0.3.16：同上。
- `gpui` 0.3.0：`src/app.rs` 中 `std::mem::DropGuard`（未稳定）替换为等价的本地 `DropGuard` 结构体实现，并调整 `GpuiBorrow` 的 `Borrow`/`BorrowMut`/`Deref`/`DerefMut` 访问方式。

除此之外未修改任何逻辑与界面行为。升级 GPUI 版本后可删除这些补丁。
