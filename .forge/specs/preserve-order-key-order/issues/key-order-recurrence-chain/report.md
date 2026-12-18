# JSON 键序敏感断言复发链排查报告

## 链

```mermaid
flowchart LR
    A["8c27c088 根<br/>envelope_matrix 基线"] --> B["726c000c"] --> C["1f82bef2<br/>uninstall_mixed 字节比对"]
```

## 共同根因

forge-ui 引入 gpui-kit 后，`serde_json` 的 `preserve_order` feature 在工作区统一生效。JSON 产物的键序随构建包集合变化：

- `cargo test -p <crate>` 单独构建 → 字典序
- `cargo test --workspace` 统一构建 → 插入序

三处断言都把「键序」当成被测内容（渲染文本与字面量比对、产物与夹具逐字节比对），而语义值完全一致，于是在一种构建方式下必红。

## 家族修法

断言两侧一律解析为 `serde_json::Value` 后按值比较，键序不参与判定；基线与夹具的格数、字段值不减不改。

- 8c27c088 → `317fa9b`：`crates/forge-agents/tests/envelope_matrix.rs`
- 1f82bef2 → `0e1d1e4`：`crates/forge-cli/tests/uninstall_mixed.rs`，解析失败时才退回字节比较并给出明确标签

## 可红性

篡改基线或夹具任一字段值，值比较必红；只换键序，两种构建方式均绿。

## 现状

`uninstall_mixed` 的修复于 2026-12-17 落地但台账未回填，2026-12-19 补回填。
