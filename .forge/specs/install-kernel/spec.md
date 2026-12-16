# 安装内核归位：资产目录独立，安装与卸载解释器搬进 forge-agents

```yaml
spec: install-kernel
parent: forge-studio
created: 2026-12
status: 待评审（第一轮设计评审意见已吸收）
阻塞: studio-shell-skills-experts（Agent 集成页依赖本 spec 的公开入口）
参照: .forge/docs/architecture.md §forge-agents；specs/host-descriptions（定义已单源）
```

## 用例图

```mermaid
flowchart LR
    CLI["forge install / uninstall<br/>（命令行）"] --> P["forge_agents::install::run<br/>公开入口"]
    UI["forge-studio<br/>（界面）"] --> P
    P --> I["解释器：编排 + 各落点写入<br/>（私有模块）"]
    I --> D["各 Agent 用户级 / 项目级落点"]
    A["仓库根 assets/<br/>skills · experts · prompts"] -->|include_str!| L["forge_agents 公开清单 const"]
    L --> I
    T["各 crate 的测试"] --> L
```

## 用户旅程

1. 开发者在命令行跑 `forge install --agent codex`：用法、输出与退出码与现在完全一样。
2. 开发者打开 Studio 的 Agent 集成页，点「安装到此 Agent」：走与命令行同一个入口，落盘结果一致。
3. 新增或修改一份技能正本：只改仓库根 `assets/skills/` 下的文件，CLI 与界面同时生效。

## 方案

- **资产目录**：正本从 `crates/forge-cli/assets/` 迁到仓库根 `assets/{skills,experts,prompts}/`，crate 中立；`git mv` 保留历史。工作区不发包，crate 目录外的资产不随 package 打包这一点当前不构成问题。
- **内嵌清单单源**：技能清单、专家清单、托管块正本在 `forge-agents` 以 `const` 定义一次并公开；`forge-cli`、`forge-ui` 与各 crate 的测试都从这里取。`forge hook` 专用的 worker-core 提示词清单留在 CLI，只有一处定义，不构成双源。
- **解释器归层**：`forge install / uninstall` 的编排（`run_with_reporter_at`）与各落点写入模块（托管块、技能与项目级备份、专家、hooks、MCP 登记 JSON/TOML、权限、注册表）搬入 `forge-agents`；clap 参数（`args.rs`）留在 CLI。
- **入口形状**：以 `pub mod install` 呈现，入口形如 `forge_agents::install::run`，不与门面已公开的 `hooks_config::{install, uninstall}` 撞名。搬入的落点模块保持私有、内部函数用 `pub(crate)`——lint 子规则 g 要求 forge-agents 公开函数首参必须是 `Agent` 或 `&AgentDefinition`，只有入口满足。
- **作用域换轨**：作用域用 forge-agents 已公开的 `layout::Scope`；CLI 的 clap `Scope` 在入口处转换，不搬进 forge-agents。
- **环境输入注入**：时钟、命令执行器、可执行文件路径经参数传入；正式路径无测试开关。可执行文件路径取值失败的错误文案与现状一致，由测试钉住。
- **守护测试同步**：`forge-agents/src/lib.rs` 的 `interpreter_sources_are_app_variant_free` 硬编码了扫描文件清单，搬入的文件要加进清单，否则守护失效。
- **依赖变化**：`forge-agents` 新增 `chrono`；预留的 `forge-infra` 依赖被 `CommandRunner` 真实使用后核销 `cargo-machete` 登记。`forge-cli` 移除不再使用的 `toml_edit`；`chrono` 保留（CLI 用它构造 `InstallRequest.now_utc` 的时钟，类型为 `chrono::DateTime<Utc>`）；`serde_json` 仍被 hook 与 worktree 使用、保留。
- **文档同步**：`architecture.md` 现行把「安装与卸载」划给二进制入口层，归层后同步改写，使文档与代码一致。

## 改动范围

| 触点 | 动作 |
|---|---|
| `assets/{skills,experts,prompts}/` | 新位置，`git mv` 自 `crates/forge-cli/assets/` |
| `crates/forge-agents/src/install/`（新增） | 搬入 `block`、`expert`、`skill`、`hooks`、`mcpjson`、`mcptoml`、`permissions`、`registry`、`render` 与编排；模块私有，入口 `run` 公开 |
| `crates/forge-agents/src/lib.rs` | 公开 `install` 模块与清单 const；守护测试的扫描清单补入新文件 |
| `crates/forge-agents/Cargo.toml` | 加 `chrono`，核销 `cargo-machete` 预留 |
| `crates/forge-agents/tests/{experts,method_text,skills}.rs` | `include_str!` 改读公开清单 const，断言不动 |
| `crates/forge-cli/src/install/` | 只剩 `args.rs`、`Scope` 转换与输出装配 |
| `crates/forge-cli/src/hook/mod.rs` | `WORKER_CORE` 的 `include_str!` 路径改指仓库根 `assets/` |
| `crates/forge-cli/Cargo.toml` | 移除 `toml_edit`，保留 `chrono` 与 `serde_json` |
| `crates/forge-cli/tests/install_*.rs`、`uninstall_*.rs` | 进程内装配类只改调用签名，正本改读公开清单 const，断言不动；assert_cmd 类不动 |
| `.forge/docs/architecture.md` | 二进制入口职责删「安装与卸载编排」；forge-agents 模块清单补 install 解释器；forge-cli 模块清单同步 |
| `lints/src/lib.rs` | 仅当依赖白名单需要调整时改 |

## tiers 交付档位

- `internal-api`：`forge_agents::install::run` 入口，进程内组装真实模块验证。
- `public-api`：`forge` 命令行用法与输出不变，由既有端到端测试守住。
- `function`：编排逻辑与清单，单元与替身测试。
- `chore`：目录迁移与依赖登记。
- `docs`：architecture.md 同步。

## Goals

1. G1 资产目录与内嵌清单单源
   - AC: 技能、专家与提示词正本迁到仓库根 assets/skills、assets/experts、assets/prompts，crates/forge-cli/assets 目录不再存在，文件内容逐字节不变（chore）
   - AC: 内嵌清单（技能清单、专家清单、托管块正本）在 forge-agents 定义一次并以 const 公开；forge-cli、forge-ui 与各 crate 的测试都从公开清单取，不再各自 include_str! 正本文件（function）
2. G2 安装与卸载解释器进 forge-agents
   - AC: forge install 与 forge uninstall 的编排及各落点写入（托管块、技能与项目级冲突备份、专家档案、hooks、MCP 登记、权限）从 forge-cli 搬入 forge-agents，以 pub mod install 呈现、入口形如 forge_agents::install::run，首参为 Agent 或 &AgentDefinition，不依赖 clap；搬入的落点模块保持私有、内部函数不公开（internal-api）
   - AC: forge-cli 的 install/uninstall 子命令只剩参数解析与输出装配，命令行用法、退出码与输出文本不变（public-api）
   - AC: 调用方只依赖 forge-agents 的公开入口即可对任一 Agent 完成用户级与项目级的安装与卸载，并拿到逐行报告（internal-api）
   - AC: 作用域使用 forge-agents 公开的 Scope，CLI 的 clap Scope 在入口处转换；可执行文件路径取值失败时的错误文案与现状一致并被测试钉住（internal-api）
3. G3 行为不变与质量门
   - AC: cargo gate 全绿；forge-agents 的 cargo-machete 预留依赖 forge-infra 已被真实使用并核销登记；forge-cli 移除不再使用的 toml_edit，保留 serde_json 与 chrono（chrono 仍被 CLI 构造 InstallRequest.now_utc 的时钟使用）（chore）
   - AC: 命令行黑盒端到端测试（assert_cmd 类）与 golden 输出断言不经修改全绿；进程内装配的安装卸载测试只允许改装配（调用签名、include 路径），不改任何断言（public-api）
   - AC: 时钟等环境输入经参数注入，正式路径无测试开关或环境变量后门；新增的编排逻辑有以临时目录与替身命令执行器装配的集成测试（function）
   - AC: .forge/docs/architecture.md 同步新归层：二进制入口的职责不再含安装与卸载编排，forge-agents 模块清单补 install 解释器，forge-cli 模块清单同步删改（docs）
