# 质量门与 Lint 体系

优先采用成熟开源工具声明式承载规则，非必要不自研；仅将开源工具无法表达的 workspace 架构边界保留在极薄的 `forge-lints` 中，并通过 Cargo 原生别名统一全平台执行入口。

## 运行方式

全套质量门（提交前必跑，十一项检查全部通过才退出 0；跑完自动回收 `target/<profile>/build/*/*/out/` 下残留的测试二进制 PDB，回收失败仅告警不影响门禁结果）：

```text
cargo gate
```

任务卡内只验改动影响的范围：`cargo gate --changed`（相对 `HEAD` 的改动，含未跟踪文件）、`cargo gate --changed=<rev>`（相对指定提交）或 `cargo gate -p <crate>...`（显式指定），完整参数说明见 `cargo gate -h`，各子命令均支持 `-h`。多会话共用工作区时树里常有不属于本任务的改动，`--changed` 会回退全量，任务卡内优先用 `-p`。范围 = 改动所在的 workspace 成员 ∪ 其全部反向依赖，只收窄 6/7/8/11 四项编译与测试，其余七项始终全量；任一改动路径落在 workspace 成员之外（根 `Cargo.toml`、`lints/`、`vendor/`、`deny.toml` 等）或无改动时回退全工作区。任务循环全部完成后、进入收口评审前须跑一次不带参数的全量 `cargo gate`。

仅跑架构依赖边界快检可用 `cargo lint`，仅跑注释密度快检可用 `cargo run -p forge-lints -- comments`，仅校验一条提交信息可用 `cargo run -p forge-lints -- commit-msg <msgfile>`（由 `githooks/commit-msg` 钩子在本地提交时自动调用，见 `githooks/README.md`）。

首次在新开发机初始化开发期 CLI 工具（全平台支持，不进入任何产品 crate 依赖）：

```text
cargo install --locked ast-grep cargo-deny cargo-machete cargo-hack
```

任何必需工具缺失时，`cargo gate` 按 fail-closed 报错并直接打印对应的一键安装命令。

### 结果读取协议

- **结果只看末行标记**：`cargo gate` 的最后一行以 `GATE RESULT: PASSED` 或 `GATE RESULT: FAILED` 开头（stdout）。输出经管道截取时 `$LASTEXITCODE` 不可靠，脚本与 agent 一律 grep 该标记，不读退出码。
- **红的回执是一段多行清单**，紧跟在逐项结果之后、末行之前，一行一条：

  ```text
  GATE FAILED: 1/12 项未通过
  只复跑（廉价项在前，修一项跑一项）：
      cargo run -p forge-lints -- comments
  未执行（前序失败即停，修复后整套复跑时再验）：
      6/11 cargo clippy（静态检查）
      7/11 cargo doc（文档与断链检查）
      …
  修完各失败项后用同样的参数复跑 `cargo gate` 确认全绿
  GATE RESULT: FAILED
  ```

  取回执时从 `GATE FAILED` 那行读到末行（写法见 `docs/conventions/windows.md`）。只复跑清单里的命令，不整套重跑。
- **前序失败即停**：步骤按成本分两组——轻量项（1–7：不编译改动闭包，秒级）与重量项（8–12：都要编译改动闭包）。轻量项之间互不阻断、全部跑完；任一轻量项红则所有重量项不执行；重量项内部首败即停。被跳过的步骤在逐项结果里打 `SKIP  <步骤>`，不计入失败数；跳过原因决定何时再验（见下两条）。
- **feature 组合检查按条件执行**：`cargo hack`（10）只在改动触及 feature 面时跑——任一 `Cargo.toml` 变动，或改动的 `.rs` 里出现 `cfg(feature` / `cfg!(feature`；否则标 `SKIP`，回执写「本次改动不涉及依赖与 feature，下次条件满足时再验」。`--changed` 模式才做此判断，`-p` 与无参数全量模式照跑；无参数全量门（整批收口、合并点）一定会验到它。
- **文档测试按条件执行**：`cargo test --doc`（第 11 项第二次调用）只在文档里有代码示例时跑——扫 `crates/*/` 与 `lints/` 下 `.rs` 的 `///` / `//!` 行，含代码围栏才算有；一个都没有就标 `SKIP`，回执写「工作区无文档示例，出现示例时再验」（没有示例时该步只是把每个 crate 再编译一遍去跑 0 个用例）。文档本身的质量由 `cargo doc -D warnings` 守，不受影响。
- **未执行有三种原因**，回执按原因分组列出：`前序失败即停`（需要修）、`本次改动不涉及依赖与 feature` 与 `工作区无文档示例`（不需要修：前者在下次改动触及 feature 面或无参数全量门时再验，后者在工作区出现文档示例时再验）。
- 任务卡内只验改动范围：`cargo gate --changed`（反向依赖闭包，含消费本改动的下游 crate 的 golden 与快照）；手点 `-p` 只在确知无下游消费时用。

## 十一项质量门职责分工

| 序号 | 检查项 | 配置文件 / 位置 | 守什么 |
|---|---|---|---|
| 1 | `forge-lints` | `lints/src/lib.rs` | 基于 `cargo metadata` 检查内部依赖白名单、受控外部库（`rmcp`/`rusqlite`/`tokio`/`clap`）按 crate 隔离、正式 `[dependencies]` 禁引入测试专用库与测试专用 feature、所有工作区成员继承 `[lints] workspace = true`、`version-literal-sync`（`forge-mcp` 的 `tool_handler(version = "…")` 字面量必须等于其 crate 版本；rmcp 宏只收字面量，字面量缺席按 fail-closed 报错——版本递增只改根 `Cargo.toml` 并单独成提交） |
| 2 | `ast-grep test` | `sgconfig.yml`、`lints/rule-tests/*.yml` | 验证每条源码 AST 规则「该报的能报、不该报的不报」 |
| 5 | `cargo fmt` | `rustfmt.toml` | Rust 2024 风格与统一 LF 行尾。**先自动格式化再核对**：门禁先跑 `cargo fmt --all`，把被改动的文件列出来提醒一并提交，格式问题不在检查时才暴露；rustfmt 报语法错误时该步失败 |
| 6 | `cargo deny` | `deny.toml` | 安全公告（RustSec）、开源许可证白名单、工作区依赖复用与未用检查、来源白名单 |
| 7 | `cargo machete` | 各 crate `Cargo.toml` | 检测未使用的依赖（骨架预留依赖需在 `[package.metadata.cargo-machete]` 显式声明，接入后移除） |
| 8 | `cargo clippy` | `Cargo.toml`、`clippy.toml` | 编译与 pedantic 检查、防上帝函数（行数 ≤ 100 / 认知复杂度 ≤ 20 / 嵌套 ≤ 5 / 参数 ≤ 7）、全套命名规范（`non_ascii_idents`/`nonstandard_style`/`upper_case_acronyms`/`wrong_self_convention`/`renamed_function_params`/`redundant_test_prefix`/`disallowed_names` 等）、正式路径与测试防假绿（`cfg_not_test`/`assertions_on_result_states`/`assertions_on_constants`）、API 规范（`missing_debug_implementations`/`unreachable_pub`）、禁 `unsafe`/`unwrap`/`expect`/`panic`/`todo`/`unimplemented`/`exit`、禁 `std::io::stdout` 与 `tokio::io::stdout`、强制 `#[expect(..., reason = "...")]` |
| 9 | `cargo doc` | `Cargo.toml` `[workspace.lints.rustdoc]` | 禁止文档断链与裸 URL |
| 10 | `cargo hack` | 各 crate `[features]` | 验证 `--feature-powerset` 下每个 feature 组合均可编译；`--changed` 模式下改动不触及 feature 面时跳过（见「结果读取协议」） |
| 11 | `cargo test` | 全工作区 | 按范围（默认全工作区）以 `--all-features` 分两次调用运行全部单测、集成测试（`--tests`）与文档测试（`--doc`）；不在同一次调用里混跑，因为同选多个包时 doctest 的依赖产物变体会解析错位（`-p forge-agents -p forge-lints` 即复现 E0463） |

## 源码规则登记：`forge-agent-single-source`

三个 agent 应用（Claude Code / Antigravity / Codex）的差异只允许出现在 `crates/forge-agents/src/agents/<应用>.rs` 的纯数据定义里；其余源码一律经 `forge-agents` 统一 API 按格式/行为枚举分派，不按应用分派。规则文件 `lints/rules/forge-agent-single-source.yml`（五个 id，同主题共文件），正反用例在 `lints/rule-tests/forge-agent-single-source-test.yml`。

- **扫描范围**：`crates/*/src/**/*.rs` 非测试源码；豁免 `crates/forge-agents/src/agents/**`（纯数据文件本体）与全部测试文件（内联 `#[cfg(test)] mod tests` 经豁免链排除，`crates/*/tests/` 与 `**/tests.rs` 经 `ignores` 路径级排除）。forge-dispatch 的 `DispatchTool::{Claude, Agy}` 表达派发入参形状，属既有裁决范围外，不在守卫面内。`crates/forge-agents/src/capabilities/**`（能力域自持 API）与 `crates/forge-agents/src/digest.rs`（中立叶子摘要助手）按路径豁免，不适用子规则 g 的首参约定（digest.rs 的豁免于 2026-12-19 经用户追认）。
- **子规则 a**（独立 id `forge-agent-single-source-enum-redefine`）：禁止在既有定义点之外定义含应用名变体（`Claude`/`ClaudeCode`/`Antigravity`/`Agy`/`Codex`）的 agent/host 枚举；`Agent` / `AgentArg` / 会话身份 `Agent` 三个既有定义点按**文件路径**豁免（`crates/forge-agents/src/definition.rs`、`crates/forge-cli/src/install/args.rs`、`crates/forge-dispatch/src/session_identity.rs`——调度域不依赖 forge-agents，自持同名轻量枚举），其它文件里的同名或换名重定义一律报错。
- **子规则 b**：禁止 `.claude` / `.gemini` / `.codex` 应用配置目录片段字面量（须以 `.` 开头才命中；`.agents` 等非清单路径不命中）。
- **子规则 c**（独立 id `forge-agent-single-source-prefix-literal`）：禁止 `claude-code:` / `agy:` / `codex:` 会话前缀字面量（须以冒号结尾才命中；裸应用名词面量不命中）。前缀字面量作为「表」唯一合法出现点是 `crates/forge-dispatch/src/session_identity.rs`（该文件头标记注释与规则 note 互引），按路径豁免登记于该规则的 `ignores`。
- **子规则 d**：禁止 `Agent::$V` 变体作 `match` 匹配臂。
- **子规则 e**：禁止 `Agent::$V` 参与等值/不等比较（`==` 与 `!=` 双向）。
- **子规则 f**：`crates/forge-agents/src/agents/**` 纯数据文件内禁止任何 `fn`。
- **子规则 g**：`crates/forge-agents` 公开函数首参必须是 `Agent` 或 `&AgentDefinition`；按函数名白名单豁免 `RelPath::resolve`（数据类型自身解析方法）。
- **函数级豁免与同名误放行面**：`fn definition`（forge-agents definition.rs 的 `Agent::definition`）是约束圈定的唯一合法变体名查表点，按函数名豁免；代价是该函数名下若新增非查表的 `Agent::$V` 匹配/比较，守卫同样不报——豁免不得复用扩散到其他文件或同名函数，此面靠 review 收口。`From<AgentArg> for Agent` 一处豁免同理。
- **已知残余（守卫不覆盖，靠 review 约定收口）**：`matches!(agent, Agent::Codex)` 宏调用、`use …::Agent::*` 后的裸变体臂、`crate::Agent::` / `foo::Agent::` 限定路径三类写法，d/e 均不命中；残余样本固化在 rule-test 的 valid 用例中。若真实代码出现并造成实质漏报风险，再评估 regex 兜底并在本节登记其误报面。

## 检查项登记：`commit-msg`（提交信息归属键）

forge-lints 的 `commit-msg <msgfile>` 子命令对提交信息首行做归属键校验：`<type>(<owner>)!: <subject>` 或任务卡简写 `<slug>/<local_id>: <subject>`；type 固定枚举，owner 六类（文档域保留字、工程事务保留字、crate、spec、任务卡、Spike）按固定判定顺序逐段校验，`Revert "`、`Merge `、`fixup! `、`squash! `、`amend! `前缀放行，其余拒绝（fail-closed）。正反用例在 `lints/tests/`，随 `cargo gate` 跑（不依赖 sh）。钩子薄壳在 `githooks/commit-msg`，配置与规范全文见 `githooks/README.md`；`githooks/` 与本子命令列入根 `AGENTS.md` 受保护清单。

## 告警与豁免规范

- 所有自定义诊断（`forge-lints`、`ast-grep`、`cargo-deny`）均包含精确位置、规则 ID、原因说明与可执行修复指引，与 `rustc`/`clippy` 格式一致。
- 确需豁免 Clippy/rustc 告警时，一律使用 `#[expect(lint_name, reason = "...")]`，禁用裸 `#[allow(...)]`；当豁免不再需要时编译器会自动提示清理。
- 单元测试（`#[cfg(test)] mod tests`）自动复用 `clippy.toml` 的 `allow-*-in-tests`；集成测试文件（`tests/*.rs`）中的顶层辅助函数/实现块标上 `#[cfg(test)]` 即可获得同等豁免，不再手写整文件 `#![allow(..., clippy::pedantic)]`。

## 新增规则与新 crate

- **新增 workspace crate**：先在 `lints/src/lib.rs` 的 `internal_allowed()` 登记其允许的内部依赖，并在其 `Cargo.toml` 中添加 `[lints] workspace = true`。
- **新增源码级规则**：在 `lints/rules/` 下新增 `ast-grep` YAML 规则（必填 `message` 与可操作 `note`），并在 `lints/rule-tests/` 下新增同名正反用例，跑 `cargo gate` 验证。
- **修改边界规则**：更新 `lints/src/lib.rs` 并同步在 `lints/tests/self_test.rs` 补充正反用例，跑 `cargo test -p forge-lints` 验证。
- **依赖边调整**：crate 级内部依赖边以 `internal_allowed()` 为唯一事实源；forge-ui 现行登记允许依赖 forge-agents / forge-mcp / forge-infra / forge-project / forge-spec / forge-task / forge-dispatch（登记在先、依赖在后，未实际依赖不报错）。

## 无法机械判定的评审重点

无法由 `cargo gate` 机械判定的事后核验项统一维护在根 `AGENTS.md` 的「评审重点」小节。
