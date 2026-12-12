# 质量门与 Lint 体系

优先采用成熟开源工具声明式承载规则，非必要不自研；仅将开源工具无法表达的 workspace 架构边界保留在极薄的 `forge-lints` 中，并通过 Cargo 原生别名统一全平台执行入口。

## 运行方式

全套质量门（提交前必跑，十一项检查全部通过才退出 0）：

```text
cargo gate
```

仅跑架构依赖边界快检可用 `cargo lint`，仅跑注释密度快检可用 `cargo run -p forge-lints -- comments`。

首次在新开发机初始化开发期 CLI 工具（全平台支持，不进入任何产品 crate 依赖）：

```text
cargo install --locked ast-grep cargo-deny cargo-machete cargo-hack
```

任何必需工具缺失时，`cargo gate` 按 fail-closed 报错并直接打印对应的一键安装命令。

## 十一项质量门职责分工

| 序号 | 检查项 | 配置文件 / 位置 | 守什么 |
|---|---|---|---|
| 1 | `forge-lints` | `lints/src/lib.rs` | 基于 `cargo metadata` 检查内部依赖白名单、受控外部库（`rmcp`/`rusqlite`/`tokio`/`clap`）按 crate 隔离、正式 `[dependencies]` 禁引入测试专用库与测试专用 feature、所有工作区成员继承 `[lints] workspace = true` |
| 2 | `ast-grep test` | `sgconfig.yml`、`lints/rule-tests/*.yml` | 验证每条源码 AST 规则「该报的能报、不该报的不报」 |
| 3 | `ast-grep scan` | `lints/rules/*.yml` | AST 级扫描：注释禁任务号/bug 编号/文件行号、错误码 `ERR_*` 全大写、`forge-infra` 禁引规格域、`forge-db` 只有数据库、`forge-mcp` 禁豁免 stdout lint、正式源码禁读测试环境变量/禁定义显式测试替身/禁测试开关后门（开关字段/参数/方法/变体/`cfg!(test)`/函数内 `#[cfg(test)]`）/禁裸放 `#[test]` 函数、测试禁弱断言（`is_ok`/`is_err`/`is_some`/`!is_empty`/`len() > 0`）、单元与集成测试禁触达真实数据库与生产环境（真实库路径片段、生产缝 `SystemProbe`/`SystemRunner`/`FsCanonicalize`/`SystemClock`、直读 `FORGE_HOME`/`DSH_HOME`/`APPDATA`/`HOME`；例外文件 `crates/*/tests/real_*.rs` 里的每个测试必须带 `#[ignore]`） |
| 4 | `comment-density` | `lints/src/comment_density.rs` | 基于 `ast-grep`（`tree-sitter-rust`）统计纯注释行占比：每个 `.rs` 文件纯注释行（含 `//`、`///`、`//!`、`/* */`，带代码尾随注释不计）不得超过 `max(1 行, 非空行 5%)` |
| 5 | `cargo fmt` | `rustfmt.toml` | Rust 2024 风格与统一 LF 行尾 |
| 6 | `cargo clippy` | `Cargo.toml`、`clippy.toml` | 编译与 pedantic 检查、防上帝函数（行数 ≤ 100 / 认知复杂度 ≤ 20 / 嵌套 ≤ 5 / 参数 ≤ 7）、全套命名规范（`non_ascii_idents`/`nonstandard_style`/`upper_case_acronyms`/`wrong_self_convention`/`renamed_function_params`/`redundant_test_prefix`/`disallowed_names` 等）、正式路径与测试防假绿（`cfg_not_test`/`assertions_on_result_states`/`assertions_on_constants`）、API 规范（`missing_debug_implementations`/`unreachable_pub`）、禁 `unsafe`/`unwrap`/`expect`/`panic`/`todo`/`unimplemented`/`exit`、禁 `std::io::stdout` 与 `tokio::io::stdout`、强制 `#[expect(..., reason = "...")]` |
| 7 | `cargo doc` | `Cargo.toml` `[workspace.lints.rustdoc]` | 禁止文档断链与裸 URL |
| 8 | `cargo hack` | 各 crate `[features]` | 验证 `--feature-powerset` 下每个 feature 组合均可编译 |
| 9 | `cargo deny` | `deny.toml` | 安全公告（RustSec）、开源许可证白名单、工作区依赖复用与未用检查、来源白名单 |
| 10 | `cargo machete` | 各 crate `Cargo.toml` | 检测未使用的依赖（骨架预留依赖需在 `[package.metadata.cargo-machete]` 显式声明，接入后移除） |
| 11 | `cargo test` | 全工作区 | 运行 `--workspace --all-features` 全部单测、集成测试与文档测试 |

## 告警与豁免规范

- 所有自定义诊断（`forge-lints`、`ast-grep`、`cargo-deny`）均包含精确位置、规则 ID、原因说明与可执行修复指引，与 `rustc`/`clippy` 格式一致。
- 确需豁免 Clippy/rustc 告警时，一律使用 `#[expect(lint_name, reason = "...")]`，禁用裸 `#[allow(...)]`；当豁免不再需要时编译器会自动提示清理。
- 单元测试（`#[cfg(test)] mod tests`）自动复用 `clippy.toml` 的 `allow-*-in-tests`；集成测试文件（`tests/*.rs`）中的顶层辅助函数/实现块标上 `#[cfg(test)]` 即可获得同等豁免，不再手写整文件 `#![allow(..., clippy::pedantic)]`。

## 新增规则与新 crate

- **新增 workspace crate**：先在 `lints/src/lib.rs` 的 `internal_allowed()` 登记其允许的内部依赖，并在其 `Cargo.toml` 中添加 `[lints] workspace = true`。
- **新增源码级规则**：在 `lints/rules/` 下新增 `ast-grep` YAML 规则（必填 `message` 与可操作 `note`），并在 `lints/rule-tests/` 下新增同名正反用例，跑 `cargo gate` 验证。
- **修改边界规则**：更新 `lints/src/lib.rs` 并同步在 `lints/tests/self_test.rs` 补充正反用例，跑 `cargo test -p forge-lints` 验证。

## 无法机械判定的评审重点

无法由 `cargo gate` 机械判定的七类评审必查项统一维护在根 `AGENTS.md` 的「评审重点（无法机械检查的事项）」小节。
