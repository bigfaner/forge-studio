# 设计：Agent 应用定义单源

> Spec：[../spec.md](../spec.md)（已批准，tiers = function + chore）。本文汇总两份专家产出：架构见 [architecture.md](architecture.md)，测试见 [test-strategy.md](test-strategy.md)；用法示意见 [declarative-usage.md](declarative-usage.md)。各节的展开以对应文档为准，此处只给结论与对齐关系。

## 1. 结构

```mermaid
flowchart LR
    GUI["GUI（未来）"] --> K
    CLI["forge-cli<br/>clap 解析 · 子命令装配<br/>install 编排 · hook 入口"] --> K
    MCP["forge-mcp<br/>专家探测"] --> K
    subgraph K["forge-agents（新 crate，agent 应用域内核）"]
        D["Agent + AgentDefinition<br/>identity · install · hook"]
        F["三个格式枚举<br/>ExpertFormat · McpFormat · HookEnvelope"]
        I["读定义的解释器<br/>hooks 读写 · 资产渲染 · 归一 · 信封 · 探测形态"]
    end
    K --> INFRA["forge-infra"]
```

- `forge-agents` 独立成 crate 的依据是「两个以上跨层消费者」：GUI、CLI、MCP 三方都要用，塞进任何一方都会让另两方依赖错东西。它只依赖 forge-infra，不依赖 forge-spec、forge-task、forge-dispatch。
- `AgentDefinition` 顶层恰为 `identity`、`install`、`hook` 三个子结构；`definition()` 返回 `&'static AgentDefinition`，与 `forge-infra::tiers` 的 const 风格一致；字段全部是 `&'static` 数据或枚举值。
- 落点 `Layout` 按每应用 × 每范围各一条字面量，`skill_dir`、`agents_dir`、`hooks_file` 必选非 `Option`。
- 三个格式枚举以格式为臂、臂携带该格式的规则常量：`ExpertFormat::{Markdown, Toml}`、`McpFormat::{Registry, JsonEntry, JsonEntryWithEagerTools, Toml}`、`HookEnvelope::{HookSpecific, Decision}`。
- forge-cli 的 clap 枚举改名 `AgentArg`，对它的 `match` 只在 `From<AgentArg> for Agent` 与 `as_str`；forge-mcp 的 `ProbeHost` 类型与签名保留，内部经 forge-agents 的前缀表映射，不出现 `Agent::` 匹配。
- 内部分三层：对外只有一套 API（公开函数首参为 `Agent` 或 `&AgentDefinition`）；通用解释器只按格式与行为枚举分臂，不含应用名；每个应用的特有信息只在 `src/agents/<应用>.rs` 一个文件，纯数据、不含函数。守卫覆盖 forge-agents 自身，只豁免应用文件与 `definition.rs` 查表。
- spec 第 2 节差异全集 24 行逐行的「现处 → 定义字段 → 消费解释器」归属表见 [architecture.md §3.8](architecture.md)。

## 2. forge-agents 与 forge-cli 的切分线

| 进 forge-agents | 留 forge-cli |
|---|---|
| 定义数据、三个格式枚举、行为枚举 | clap 解析、`AgentArg` |
| hooks 配置读写（按 `HooksShape` 分派） | install 编排 `run_with_reporter*`、备份、清单 |
| 资产渲染（占位符、专家档案、技能文件） | `Kernel` 装配、开库、对 `forge_dispatch` 内核切片的调用 |
| hook 归一（字段名表、worker 判定、必填表、工具调用形状） | `stop_reason`：回执正文由 `forge_mcp::render` 渲染，forge-agents 的信封只收字符串 |
| 信封渲染（按 `HookEnvelope` 分派） | 启动器、子进程纪律 |
| 专家探测的目录与文件形态 | forge-mcp 的 `ExpertProbe` trait 与 `HostAgentDirProbe` 装配 |

forge-agents 产出宿主无关的输入输出值，forge-cli 负责与调度内核对接。安装编排与启动器的迁入留后续 spec，GUI 接入时做。

## 3. 逐字节不变的机制

- **JSON 键序**：工作区未启用 `serde_json/preserve_order`，`Map` 为 `BTreeMap`，键集合不变则输出字节不变；迁移不增删任何键。
- **金样**：在改动前提交上用真实 `forge install` 产出三应用 × 两范围六份目录树，夹具附来源提交；比对为整目录 walk，文件集合相等且每文件字节相等，exe 绝对路径两侧统一替换为占位符。
- **信封矩阵**：2 格式 × 4 入口 × 6 输出形状共 48 格，`render(...).map(|v| v.to_string())` 与改动前固化的字符串基线逐字符比较，`None` 格显式断言。
- **卸载**：输入与期望夹具均由改动前实现产出，卸载后整文件逐字节比对。

## 4. 对齐 Goals / AC

| Goal | AC 数 | 设计承载 | 验证承载 |
|---|---|---|---|
| 1 声明式应用定义 | 14 | architecture §1 模块划分与类型清单 | forge-agents 内联单元 pin；无领域依赖由白名单自测证明 |
| 2 解释器改读定义，行为逐字节不变 | 30 | architecture §3 分派点、§3.9 公开面清单 | 金样、提示行序列、卸载夹具留 forge-cli；信封矩阵随 render 迁 forge-agents；`--agent` 黑盒、专家探测 |
| 3 机械守卫 | 20 | architecture §5：七条子规则 + 统一豁免链；覆盖 forge-agents 自身 | `lints/rule-tests/` 正反用例、`cargo test -p forge-lints`、`cargo gate` |
| 4 架构文档同步 | 2 | architecture.md 模块清单补 forge-agents、分层图、独立成包判据 | 评审核验 |

## 5. 实施顺序

步 0 **先取证**：金样、信封基线、卸载夹具必须在改动前实现上产出，是拆解时的第一张任务。步 1 建 crate、登记白名单、挂 `[lints] workspace = true`。之后定义模块 → `AgentArg` 改名与 `From` → install 侧改读 → hook 侧改读 → forge-mcp 探测 → 守卫规则与回扫 → 注释改名 → 版本 PATCH 独立提交 → 架构文档。每步之后 `cargo gate` 全绿。

既有测试的迁法：`hook/render.rs` 里依赖 `forge_dispatch`/`forge_mcp` 的 `stop_reason` 回执用例随函数留 forge-cli，只迁纯信封用例；`#[path = "../src/install/mod.rs"]` 这类直挂源码的 15 处挂载点，驱动 `install::run` 的留在 forge-cli 不动，只做取用路径的机械替换；只驱动渲染与归一的（`experts.rs`、`skills.rs`、`method_text.rs`、`hook_codex.rs` 进程内支路）迁为 forge-agents 的测试并改 `use`。快照夹具零改动，断言逐字不动。

## 6. 守卫规则

`lints/rules/forge-agent-single-source.yml`，扫 `crates/*/src/**/*.rs`（含 forge-agents 自身），豁免 `crates/forge-agents/src/agents/**`、`tests.rs`、内联 `mod tests`、`From<AgentArg>` 与 `as_str`、`impl ProbeHost`、`definition.rs` 的 `fn definition` 与 `fn from_session_prefix`。子规则：应用名变体的枚举定义、应用配置目录字面量、会话前缀字面量、`Agent::` 变体作匹配臂、`Agent::` 变体作等值或不等比较、`src/agents/**` 禁止函数定义、公开函数首参为 `Agent` 或 `&AgentDefinition`。守卫对 `matches!`、裸变体、`crate::Agent::` 限定路径三类写法是已知残余，靠评审约定收口，regex 兜底作退路。

预计不稳的点及退路：枚举定义子规则的正则若误伤无关枚举，收窄为精确枚举名并登记 README 白名单；`impl` 与函数级豁免若因格式化失效，退为文件级豁免；`src/agents/**` 禁函数与首参约定两条规则若 ast-grep 锚法不稳，退为评审约定并写明原因。

## 7. 术语改名

`crates/**/src/**/*.rs` 下 18 个文件约 40 处注释「宿主」改「agent 应用」（`host.rs` 删除后实改 17 个）。字符串字面量一律不动，回执、提示、简报正文属对外行为，逐字节不变优先。

## 8. 测试预算

新增约 13 单元、15 进程内集成、14 ast-grep rule-test 与白名单自测、2 黑盒；e2e 零新增。注入缝只用既有 `CommandRunner` port、`ExpertProbe` trait、`run_with_reporter_at` 的时间入参，正式路径零测试开关。逐条 AC 的落层与可红性见 [test-strategy.md §1、§6](test-strategy.md)。

## 9. 已收口的事项

- 独立成包的判据：有自己的状态或持久化，或有两个以上跨层消费者，才独立成 crate；随本 spec 写进 architecture.md。
- 信封枚举命名按「变体名不含应用名」取 `HookSpecific` / `Decision`。
- Codex 项目级提示为两条仅项目级出现的提示。
- 卸载「逐字节保留」的口径：以改动前实现产出的期望夹具整文件比对承载。
- 必填字段校验的差异由定义里的必填字段表承载，无表即不校验；`validate` 的触发随 `HooksShape` 走。

## 10. 待实现时定形

- 守卫子规则的豁免链以 `ast-grep test` 实测为准。
- 金样捕获的环境细节（stub `claude` 脚本、tempdir 布局）在步 0 任务里落实。
- `hook/mod.rs` 内联测试按归一面随归一模块迁，以 architect 的拆分为准。

## 后记

本文按验收时的边界写就，正本不改写。会话身份边界已由 session-identity-boundary 调整：agent 定义的身份只剩 `cli_name`（`crates/forge-agents/src/definition.rs` 的 `Identity`），不再含 `session_prefix`；会话前缀表移至 forge-dispatch 的 `session_identity`（`executor_of` / `executor_label` / `qualify`，`crates/forge-dispatch/src/session_identity.rs`）；forge-mcp 不再保留 `ProbeHost` 与 `from_session_prefix`/`agent_index`，专家探针经 `ExpertProbe` trait 由装配层注入（生产实现在 `crates/forge-cli/src/expert_probe.rs`）。正文相关陈述以当前代码为准。
