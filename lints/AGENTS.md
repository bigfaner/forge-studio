# lints/AGENTS.md

面向在 `lints/` 及仓库根 lint 配置工作的 agent：约定 lint 的技术选型原则与新增/调整规则的标准流程。十一项质量门的日常运行与职责清单见 `lints/README.md`。

## 一、技术选型原则

新规则按以下优先级自上而下归位，能由成熟开源工具承载的不自研：

```mermaid
flowchart TD
    S["新增机械检查需求"] --> Q1{"Rust 官方内置能否承载？<br/>rustc / clippy / rustdoc / rustfmt"}
    Q1 -->|是| A1["落 Cargo.toml / clippy.toml / rustfmt.toml"]
    Q1 -->|否| Q2{"已接入的开源工具能否承载？"}
    Q2 -->|依赖安全/许可/多版本/复用| A2["落 deny.toml（cargo-deny）"]
    Q2 -->|死依赖 / feature 组合| A3["由 cargo-machete / cargo-hack 承载"]
    Q2 -->|源码语法 / 注释 / 字面量| A4["落 lints/rules/*.yml（ast-grep）"]
    Q2 -->|否| Q3{"存在一线成熟且跨平台的开源工具？"}
    Q3 -->|是| A5["评审后接入（须支持 Win/Mac/Linux，拒绝早期玩具与 nightly 绑定）"]
    Q3 -->|否| Q4{"能否机械判定？"}
    Q4 -->|是| A6["落极薄 lints/src/lib.rs（基于 cargo metadata 等稳定接口）"]
    Q4 -->|否| A7["落文字评审约定，并写明无法机械判定的原因"]
```

五条硬原则：

- **成熟开源优先，非必要不自研**：官方工具链与一线开源工具（`clippy`、`rustfmt`、`rustdoc`、`cargo-deny`、`cargo-machete`、`cargo-hack`、`ast-grep`）优先；不引入 `0.1.x` 早期小众工具，不引入绑定 nightly rustc 内部 API 的重型插件（如 `dylint`）。
- **零非必要依赖，全平台可编译可开发**：开发期 lint CLI 不得进入产品 crate 依赖树；不引入依赖特定 shell 或额外任务运行器（如 `just` / `make`）的脚本层，统一经 `.cargo/config.toml` 别名与 `lints/src/main.rs`（纯 Rust `Command`）跨平台编排；新接入的外部 CLI 必须支持 Windows / macOS / Linux 且可通过 `cargo install --locked` 安装。
- **告警对人与 Agent 友好**：每条报错必须同时携带「精确位置（`file:line` 或清单路径）+ 规则 ID + 违反原因 + 可执行修复指引」，输出格式与 `rustc`/`clippy` 同形；缺失必需 CLI 时按 fail-closed 报错并直接给出安装命令。
- **零手写解析器，遇错 fail-closed**：源码规则一律走 `ast-grep` 的 tree-sitter AST 节点，不写行级字符串扫描；依赖图一律读 `cargo metadata --no-deps --format-version 1` JSON，不手写依赖段 TOML 解析；读盘或命令执行失败直接报错，绝不静默跳过。
- **豁免带理由且可自动收口**：豁免编译器/Clippy 告警统一使用 `#[expect(..., reason = "...")]`，禁用裸 `#[allow]`；测试代码复用 `clippy.toml` 的 `allow-*-in-tests`（集成测试顶层辅助代码加 `#[cfg(test)]`），禁止整文件屏蔽 `clippy::pedantic`。

## 二、添加或调整 Lint 的流程

1. **定层去重**
   - 按上方决策树选定最靠前的承载层，核对是否已由 `clippy`、`cargo-deny` 或现有规则覆盖，避免重复检查。
   - 若涉及工具链内置 lint，先在锁定版本（`rust-toolchain.toml`）下通过 `rustc -W help` / `clippy-driver -W help` 核实名称有效，不凭记忆填写。

2. **按承载层落位**
   - **官方内置层**：修改根 `Cargo.toml`（`[workspace.lints]`）、`clippy.toml` 或 `rustfmt.toml`；若规则与中文文档注释等项目事实冲突（如 `doc_markdown`），在工作区层显式裁决而非放任局部屏蔽。
   - **依赖治理层**：更新根 `deny.toml`（任何 `ignore` 必须附带 `reason`）；骨架期预留依赖仅允许在对应 crate 的 `[package.metadata.cargo-machete]` 显式登记，接入后立即移除。
   - **源码 AST 层（`ast-grep`）**：
     - 在 `lints/rules/<rule-id>.yml` 新增规则，必填 `id`、`language: Rust`、`severity: error`、`files`、`message`、`note`（写清改法）与 AST `rule`。
     - `regex` 须兼容 Rust `regex` 语法（无 lookaround，且避免全局 `(?i)` 误染区分大小写的字符类）。
     - 同步在 `lints/rule-tests/<rule-id>-test.yml` 编写 `valid`（不该报的）与 `invalid`（该报的）正反用例。
   - **架构边界层（`lints/src/lib.rs`）**：
     - 新增 workspace crate 时，先在 `internal_allowed()` 登记允许依赖并在其 `Cargo.toml` 添加 `[lints] workspace = true`。
     - 新增边界检查须返回标准 `Diagnostic`（填全 `rule`、`location`、`message`、`note`、`help`），并同步在 `lints/tests/self_test.rs` 增加正反用例。
   - **质量门编排层（`lints/src/main.rs`）**：仅当引入新开源检查工具时追加步骤，声明 `ToolRequirement`、复现命令与修复指引。

3. **跑规则自测**
   - 源码规则运行 `ast-grep test --skip-snapshot-tests`。
   - 架构边界规则运行 `cargo test -p forge-lints`。
   - 确认正反用例全部通过，特别核查注释、字符串字面量、词边界与多 target 场景无误报。

4. **全量回扫并收口存量**
   - 运行 `cargo gate` 覆盖全工作区十一项质量门。
   - 核查对已有代码、多 feature 组合（`cargo hack`）与 `rustdoc` 的影响，按最小改动适配存量或微调规则边界，确保全绿。

5. **同步文档**
   - 若新增了外部 CLI 或调整了门禁步骤，同步更新 `lints/README.md` 与根 `AGENTS.md`，保持命令入口与规则说明单一事实源。
