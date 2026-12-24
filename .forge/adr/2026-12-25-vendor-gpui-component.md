# 整包 vendor gpui-component 承载对话框拖动补丁

- 状态：已采纳（2026-12-25，用户裁决）
- 关联：bug-paydown-4/10.1、缺陷 31457423、`vendor/gpui-component/FORGE-PATCHES.md`、探针 `.forge/probes/gpui-kit-dialog-drag/findings.md`

## 背景

裁决 20 要求所有对话框可拖动、可拖边缘改宽。上游 `gpui-component 1.0.0`（经 `gpui-kit =1.0.0` 门面消费）的 `Dialog` 是 `RenderOnce`，拖动状态无处安放，产品层只能逐框接线。项目已有 vendor + `FORGE-PATCHES.md` 的先例（`vendor/mermaid-rs-renderer`）。

## 决策

把 `gpui-component 1.0.0` 整包 vendor 到 `vendor/gpui-component`，根 `Cargo.toml` 以 path 依赖指向它，补丁只落在 `src/dialog/`（`surface.rs` 新增、`dialog.rs` 渲染挂钩、`root.rs` 清理），由 `enable_dialog_surfaces` 全局开关控制，关闭时零行为变化。

## 理由

- 上游无水平偏移与拖动钩子，`[patch.crates-io]` 指向最小副本仍要维护一份完整可编译的 crate 清单，副本面并不比整包小，却少了与上游逐文件对照的可能。
- 整包副本可按上游版本直接 diff，升级时补丁重放范围清晰；`FORGE-PATCHES.md` 逐条记录位置、改动与原因。
- 代价：仓库多约 16 万行第三方代码，升级需手工合并补丁；换来所有对话框零逐框接线即可继承拖动与改宽。

## 影响

- 依赖锁定在 vendor 副本；升级 gpui-component 须同步重放 `FORGE-PATCHES.md` 全部条目并跑对话框走查。
- 改动 vendor 副本须同时在 `FORGE-PATCHES.md` 登记，未登记的改动视为漂移。
- 走查与集成测试包 `Root` 的场景（`node_dialog.rs`、`list_capacity.rs`）是补丁行为的既有参照。
