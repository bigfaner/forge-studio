# 架构设计：forge-agents 单源定义与解释器

> Spec：[../spec.md](../spec.md)（已批准）。用法示意：[declarative-usage.md](declarative-usage.md)。
> 本文只写目标形态。所有代码片段为**示意**，以实现时的编译结果为准；已定裁决不重开。

## 0. 总体结构

```mermaid
flowchart LR
    subgraph agents["forge-agents（agent 应用域内核，新增）"]
        D["应用特有信息层<br/>src/agents/{claude_code,antigravity,codex}.rs<br/>每应用一条纯数据 pub const，无函数"]
        I["通用解释器层<br/>definition.rs 查表 + hooks 配置读写 / 资产渲染 /<br/>hook 归一 / 信封渲染 / 专家探测形态<br/>只按格式枚举与行为枚举分臂"]
        A["统一 API 层（lib.rs 门面）<br/>公开函数入参只有 Agent / &AgentDefinition<br/>调用方永不按应用名分支"]
        D --> I
        I --> A
    end
    subgraph cli["forge-cli（解析、装配与 IO，改）"]
        C1["clap 解析 + 子命令装配"]
        C2["install 编排：备份 / 清单 / 文件写入"]
        C3["hook 入口：Kernel 装配、开库、<br/>forge_dispatch 内核切片调用"]
    end
    subgraph mcp["forge-mcp（改）"]
        M1["ProbeHost::from_session_id<br/>探测读 forge-agents"]
    end
    INFRA["forge-infra（CommandRunner 等测试缝、路径）"]
    C1 --> A
    C2 --> A
    C3 --> A
    M1 --> A
    agents --> INFRA
```

依赖方向：forge-cli、forge-mcp → forge-agents → forge-infra；forge-agents 依赖 forge-infra（`CommandRunner` 等测试缝、路径），不依赖 forge-spec / forge-task / forge-dispatch，也不反向依赖消费方。白名单在 `lints/src/lib.rs` 登记三项：forge-agents 允许依赖 forge-infra；forge-cli、forge-mcp 允许依赖 forge-agents。

**forge-agents 内部三层与三条硬约束**（裁决已定）：

1. **对外只有一套 API**：公开函数入参为 `Agent` 或 `&AgentDefinition`，调用方永不按应用名分支；`lib.rs` 只做 `pub use` 门面。
2. **通用解释器只按枚举分臂**：`ExpertFormat::{Markdown(MarkdownRules), Toml(TomlRules)}`、`McpFormat::{Registry, JsonEntry, JsonEntryWithEagerTools, Toml}`、`HookEnvelope::{HookSpecific, Decision}` 与行为枚举（§1.4），代码里不含应用名。
3. **应用特有信息单文件纯数据**：每个应用的全部特有信息只在 `src/agents/<应用>.rs` 一个文件里，是一条 `const`，不含任何函数；除 `src/agents/**` 下的文件与 `definition.rs` 里 `definition()` 的查表外，crate 内任何地方不出现 `ClaudeCode`/`Antigravity`/`Codex` 变体名（守卫见 §5）。

格式差异仍分三层：选哪个格式在定义、格式内可变点随枚举值走的数据、格式读写是按枚举臂分派的解释器函数（见 declarative-usage.md §5）。

**切分线：forge-agents 产出宿主无关的输入/输出值，forge-cli 负责与调度内核对接。** 具体归属：

- **进 forge-agents 的解释器**：hooks 配置读写（条目表装配、卸载空键）、资产渲染（expert/skill/指令文件）、hook 归一（字段名表、worker 判定、必填表、工具调用形状分类）、信封渲染（按 `definition.hook.envelope` 臂产出 JSON 值）、专家探测用的目录与文件形态（`RelPath` 解析、`expert_file` 命名）。这些只读定义、产出纯值，未来 GUI 直接复用。
- **留在 forge-cli 的部分**：`Kernel` 装配与开库、hook 入口里对 `forge_dispatch` 内核切片的调用（`pre_tool_use_dispatch`、`worker_start*`、`worker_stop`、`hook_stop`，hook/mod.rs:221-443）——它们依赖 forge-dispatch，不能进 forge-agents；install 编排（`run_with_reporter*`、备份、清单）本 spec 不迁，见未决事项 4。
- **信封渲染的依赖解除**：现 hook/render.rs:7-8 依赖 `forge_dispatch::claim::ClaimReceipt` 与 `forge_mcp::render::render_claim_receipt`。可行切法：forge-agents 的信封渲染只接收已归一的 `HookOutcome` 值（Pass / Deny / RewriteInput / Inject / Diagnostics / StopReason 字符串），只产出 JSON 信封；**`stop_reason` 的回执渲染**（`render_claim_receipt(receipt, experts, ctx)`，render.rs:29-33）依赖调度内核与探测上下文，留在 forge-cli——内核侧先渲染成字符串填进 `StopReason`，forge-agents 只负责把它放进信封。forge-agents 因此只需 serde_json，无需 forge-dispatch / forge-mcp 依赖。
- **安装编排与启动器**：`install/mod.rs` 的 `run_with_reporter*`、备份、清单，以及启动器迁入 forge-agents，留后续 spec，本 spec 不做。

## 1. `forge-agents` 模块划分与类型清单

落点：`crates/forge-agents/src/`（新 crate）。模块划分：

| 模块 | 职责 |
|---|---|
| `lib.rs` | crate 门面：`pub use` 统一 API（definition.rs 条目 + 解释器入口），workspace 依赖声明（仅 forge-infra） |
| `definition.rs` | `Agent` 枚举、`AgentDefinition` 顶层结构与子结构类型、`AGENTS`、`definition()` 查表、`from_session_prefix` 反查 |
| `agents/mod.rs` | 汇集三个应用模块：`pub use` 各应用 `const`，供 `definition.rs` 查表引用 |
| `agents/claude_code.rs` | Claude Code 特有信息：一条 `pub const CLAUDE_CODE: AgentDefinition`，**纯数据，无函数** |
| `agents/antigravity.rs` | Antigravity 特有信息：一条 `pub const ANTIGRAVITY: AgentDefinition`，纯数据，无函数 |
| `agents/codex.rs` | Codex 特有信息：一条 `pub const CODEX: AgentDefinition`，纯数据，无函数 |
| `layout.rs` | `Scope`、`Layout`、`RelPath` 及落点解析 |
| `format.rs` | 三个格式枚举与携带的规则结构体（`ExpertFormat`/`McpFormat`/`HookEnvelope` 等） |
| `hooks_config.rs` | hooks 配置读写的解释器：条目表装配、`HooksShape` 分派、卸载空键（对应现 install/hooks.rs） |
| `render.rs` | 资产渲染解释器：expert/skill/指令文件渲染与专家文件形态（对应现 install/{render,expert,skill}.rs 的纯函数） |
| `normalize.rs` | hook 输入归一：必填校验、字段名表、worker 判定、工具调用形状分类（对应现 hook/normalize.rs） |
| `envelope.rs` | 信封渲染：按 `HookEnvelope` 臂产出 JSON 值，只接收已渲染好的字符串/`HookOutcome` 值（对应现 hook/render.rs 的纯函数部分） |
| `probe.rs` | 专家探测的目录与文件形态：agents_dir 解析、`is_expert_file_installed` 的形态判定（供 forge-mcp 消费） |

变体名的出现范围由约束 3 圈定（§0）：`ClaudeCode`/`Antigravity`/`Codex` 只出现在 `src/agents/**` 与 `definition.rs` 的查表处；解释器模块一律只见枚举与结构体字段。`from_session_prefix` 虽含 `AGENTS.iter().find`，但它**不匹配 `Agent::` 变体**——遍历查 `identity.session_prefix` 字段（守卫 d/e 锚 `Agent::$V` 匹配臂与等值比较，字段读取不命中），且前缀字面量都在 `src/agents/**` 内，故属合法形态，只需在守卫豁免链登记函数名防误伤（§5）。

与 `forge-infra::tiers` 的 const 风格对齐方式：

- 大结构不派生 `Copy`，`definition()` 返回 `&'static AgentDefinition`（对齐 `tier_meaning` 的 `&'static TierMeaning`，tiers/mod.rs:104-107）。
- 全部字段为 `&'static str` / `&'static [&'static str]` / `Option<&'static str>` / 枚举值，没有运行期分配的数据。
- 每应用一条 `pub const`；对外另给 `pub const AGENTS: [Agent; 3]` 供遍历（对齐 `DELIVERY_TIERS`，tiers/mod.rs:54-61）。
- 顺序敏感的表用注释声明与变体声明一致（对齐 tiers/mod.rs:70 的下标索引注释）。

### 1.1 枚举与入口

```rust
// 示意 —— src/agents/claude_code.rs（antigravity.rs / codex.rs 同构）
//! 纯数据文件：只允许一条 pub const 与其字段字面量，禁止 fn（守卫 §5 子规则 f）。
use crate::{AgentDefinition, McpFormat, HookEnvelope, /* … */ };

pub const CLAUDE_CODE: AgentDefinition = AgentDefinition {
    identity: Identity { cli_name: "claude", session_prefix: "claude-code:" },
    install: InstallDefinition { /* … 全部字面量 */ },
    hook: HookDefinition { /* … 全部字面量 */ },
};
```

```rust
// 示意 —— src/definition.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Agent { ClaudeCode, Antigravity, Codex }

pub const AGENTS: [Agent; 3] = [Agent::ClaudeCode, Agent::Antigravity, Agent::Codex];

mod agents;   // src/agents/**：变体名出现范围的唯一豁免（除本查表）

impl Agent {
    /// 查表：Agent 变体名在本文件豁免范围内出现的唯二位置之一。
    #[must_use]
    pub const fn definition(self) -> &'static AgentDefinition {
        use agents::{ANTIGRAVITY, CLAUDE_CODE, CODEX};
        match self {
            Self::ClaudeCode => &CLAUDE_CODE,
            Self::Antigravity => &ANTIGRAVITY,
            Self::Codex => &CODEX,
        }
    }
}

/// 前缀反查：按 AGENTS 顺序逐条读 `identity.session_prefix` 前缀；未命中返回 None
/// （与 claim_tools.rs:34-44 现行为一致）。不匹配 Agent 变体，属查表豁免形态（§1 表后说明）。
#[must_use]
pub fn from_session_prefix(session_id: &str) -> Option<Agent> {
    AGENTS.iter().copied().find(|a| session_id.starts_with(a.definition().identity.session_prefix))
}

#[must_use]
pub const fn agent_index(agent: Agent) -> usize { agent as usize }  // 供 ProbeHost 映射，见 §3.7
```

三条 `const` 各自落在 `src/agents/<应用>.rs`，命名 `CLAUDE_CODE`、`ANTIGRAVITY`、`CODEX`（变体名的 SCREAMING_SNAKE，与 `TIER_MEANINGS` 同风格）。

### 1.2 顶层结构：按事物分三组

`AgentDefinition` 顶层字段**恰好三个**（AC：顶层字段仅为身份、安装、hook 三个子结构）。分组按事物本身，不按消费者；专家探测不是独立事物，它读 `identity` 与 `install`：

```rust
// 示意
pub struct AgentDefinition {
    pub identity: Identity,          // 这个应用是谁
    pub install: InstallDefinition,  // 装到哪、装什么
    pub hook: HookDefinition,        // hook 怎么接
}

pub struct Identity {
    pub cli_name: &'static str,       // `--agent` 取值；事件台账标签同用此值（现 hook/mod.rs:456-462 的 agent_label）
    pub session_prefix: &'static str, // 三应用互不相同（AC）；探测反查与 hook 归一都读它
}

pub struct InstallDefinition {
    pub user: Layout,
    pub project: Layout,
    pub expert: ExpertFormat,              // 专家档案格式
    pub expert_file: ExpertFileLayout,     // 专家文件形态；探测也读它
    pub expert_tool_map: ExpertToolMap,    // 专家工具名映射表
    pub tools: ToolNames,                  // 工具名前缀 / 提问 / 派发工具名
    pub hints: &'static [(HintScope, &'static str)],  // 提示清单，按范围标记
}

pub enum HintScope { Always, ProjectOnly }

pub struct HookDefinition {
    pub install: HookInstall,                 // 条目表、顶层键形状、卸载空键
    pub input: HookInput,                     // 字段名表、worker 判定、必填表、工具调用形状
    pub envelope: HookEnvelope,               // 信封格式（携带模板常量）
    pub worker_start: WorkerStartAssembly,
    pub session_params: SessionParamMerge,
}

pub struct ExpertFileLayout {
    pub extension: &'static str,        // "md" / "toml"
    pub nested_file: Option<&'static str>,  // Antigravity Some("agent.md")，其余 None
}
```

> 注：不存在 `ProbeDefinition`。`session_prefix` 与 `expert_file` 各只有一处定义，探测解释器（§3.7）跨组读取 `identity.session_prefix` 与 `install.expert_file`。
### 1.3 落点 Layout：每应用 × 每范围各一条，必选非 Option

```rust
// 示意
pub enum Scope { User, Project }   // forge-agents 侧词表；forge-cli 的 clap Scope 经 From 转换

pub struct Layout {
    pub mcp: McpConfig,                 // 格式 + 重复策略；格式随范围变（Claude 用户级 Registry、项目级 JsonEntry）
    pub mcp_file: Option<RelPath>,      // 格式为 Registry 时为 None，其余必填
    pub agents_md: Option<RelPath>,     // 承载信条托管块的指令文件
    pub skill_dir: RelPath,             // 必选非 Option
    pub agents_dir: RelPath,            // 必选非 Option
    pub permissions: Option<RelPath>,   // 权限文件（仅 Antigravity 用户级），对应现 settings_file
    pub hooks_file: RelPath,            // 必选非 Option
}

pub struct RelPath(pub &'static str);   // '/' 分隔的相对路径段
impl RelPath {
    pub fn resolve(&self, root: &Path) -> PathBuf { root.join(self.0.replace('/', std::path::MAIN_SEPARATOR_STR)) }
}
```

每条 const 里 `user` 与 `project` 是**两条独立字面量**，不做前缀插值；数据逐一抄自现 `host::layout` 的六个 match 臂（install/host.rs:31-98），包括 Codex 项目级技能目录指向 `.agents/skills`（host.rs:92）这类不对称点。

### 1.4 行为枚举（裁决已定七项）

```rust
// 示意
pub enum WorkerDetection { AgentIdPresent, RootDiffersFromConversation }
pub enum WorkerStartAssembly { Plain, Merged }               // Merged → worker_start_merged
pub enum SessionParamMerge { IntoInput, ReplaceInput }       // 平铺并入 ∣ 整体重写
pub enum DuplicatePolicy { Skip, Overwrite }
pub enum HooksShape { HooksKey, TopLevelKey(&'static str) }  // "hooks" ∣ "forge-studio"
pub enum ToolCallShape {
    Flat { dispatch_tools: &'static [&'static str] },        // Claude: ["Agent","Task"]；Codex: []
    Nested { mcp: CallToolFields, dispatch_tools: &'static [&'static str] },  // Agy: ["invoke_subagent"]
}
pub struct McpConfig { pub format: McpFormat, pub duplicate: DuplicatePolicy }

pub struct CallToolFields {   // MCP 调用识别的「服务器名/工具名/参数三字段」行
    pub container: &'static str,     // "toolCall"
    pub name: &'static str,          // "name"
    pub args: &'static str,          // "args"
    pub server: &'static str,        // "ServerName"
    pub server_name: &'static str,   // "forge"
    pub tool: &'static str,          // "ToolName"
    pub arguments: &'static str,     // "Arguments"
    pub eager_prefix: &'static str,  // "mcp_forge_"：调用名前缀识别
}
```

派发支路映射：`ToolCallShape::Flat` → `DispatchTool::Claude`，`Nested` → `DispatchTool::Agy`。`DispatchTool` 本身不动（裁决 9）；Codex 的 `dispatch_tools` 为空，平铺支路里派发识别自然不命中。`ToolNames`：

```rust
// 示意
pub struct ToolNames {
    pub mcp_prefix: &'static str,   // "mcp__forge__" ∣ "mcp_forge_"，兼作 {{tool:x}} 渲染前缀（现 render.rs:40-45）
    pub ask: &'static str,          // AskUserQuestion / ask_question / request_user_input（render.rs:47-53）
    pub dispatch: &'static str,     // Task / invoke_subagent / spawn_agent（render.rs:55-61）
}
```

### 1.5 hook 条目与必填表

```rust
// 示意
pub struct HookInstall {
    pub shape: HooksShape,
    pub entries: &'static [(HookEvent, Option<&'static str>, HookEntry)],  // 应用事件名 × 匹配器 × 入口
    pub keep_empty_hooks_on_uninstall: bool,   // Codex true（AC：保留空对象），Claude false，Agy 走 TopLevelKey 整键摘除
}
pub enum HookEvent { PreToolUse, SubagentStart, SubagentStop, SessionStart, Stop }  // 应用事件名词表
pub enum HookEntry { PreToolUse, WorkerStart, WorkerStop, Stop }                     // 四入口枚举（AC：条目表入口都在其内）

pub struct HookInput {
    pub session_id: &'static str,                 // "session_id" ∣ "conversationId"
    pub root_session_id: Option<&'static str>,    // Some("rootConversationId") 仅 Agy
    pub agent_type: Option<&'static str>,         // Some("TypeName") 仅 Agy，None 表示用 "agent_id"/"agent_type" 常量
    pub worker: WorkerDetection,
    pub required: &'static [(HookEntry, &'static [&'static str])],
}
```

`agent_id` 三应用统一为 `"agent_id"`，不是差异，不进定义（解释器内常量）。`tool_call: ToolCallShape` 挂在 `HookInput` 上。

## 2. 三个格式枚举与信封逐字节一致

### 2.1 枚举定义

```rust
// 示意
pub enum ExpertFormat {
    Markdown(MarkdownRules),
    Toml(TomlRules),
}
pub struct MarkdownRules {
    pub tools_inline: bool,                       // Claude: true（"tools: A, B"）；Agy: false（块列）
    pub extra_fields: &'static [(&'static str, &'static str)],  // Agy: subagent/mainAgent/model/commandExecutionPolicy 四行
}
pub struct TomlRules {
    pub readonly_sandbox_mode: &'static str,      // "read-only"
    pub marker: &'static str,                     // "# forge-studio:expert"（现 expert.rs:9）
}
// Markdown 臂的归属标记为常量 HTML 注释（现 expert.rs:8），解释器按臂选定。

pub enum McpFormat { Registry, JsonEntry, JsonEntryWithEagerTools, Toml }  // 条目形状由格式决定

pub enum HookEnvelope {
    HookSpecific(EnvelopeFill),   // 顶层 "hookSpecificOutput" 形（现 render.rs claude()）
    Decision(DecisionTemplate),   // 顶层 "decision" 形（现 render.rs antigravity()）
}
pub struct EnvelopeFill { pub pre_tool_use_event: &'static str, pub worker_start_event: &'static str }
pub struct DecisionTemplate { pub stop_pass: &'static str }   // "stop"（现 render.rs:97 AGY_STOP_PASS）
```

> **命名已裁决**：spec 第 2 节曾把信封格式写作「Claude 形 ∣ Antigravity 形」，按 AC（变体名不含应用名）定稿为格式形状命名 `HookSpecific` / `Decision`（以顶层键命名，应用中立）；spec 字面命名作废，无需再议。

三个枚举臂名不含应用名（`ClaudeShape` 这类命名违反 AC，弃用）。臂携带的规则结构体只含 `&'static` 字段，本身可派生 `Copy`；`AgentDefinition` 不派生 `Copy`。

### 2.2 信封模板与逐字节一致性

模板不是字符串插值，而是**按信封臂分派的渲染函数族**，填充值来自定义：

```rust
// 示意 —— forge-agents envelope.rs
pub fn render(definition: &AgentDefinition, entry: EntryKind, outcome: &HookOutcome) -> Option<Value> {
    match &definition.hook.envelope {
        HookEnvelope::HookSpecific(fill) => hook_specific(entry, outcome, fill),
        HookEnvelope::Decision(template) => decision(entry, outcome, template),
    }
}
```

`HookOutcome` 随归一产物一起迁入 forge-agents（纯值枚举：`Pass` / `Deny` / `RewriteInput` / `Inject` / `Diagnostics` / `StopReason(String)`），不依赖任何领域内核。forge-cli 的 hook 入口持有它、把内核切片的返回值装配成它；**`stop_reason` 的回执渲染除外**——`render_claim_receipt(receipt, experts, ctx)`（现 hook/render.rs:29-33，依赖 `ClaimReceipt` 与 `forge_mcp::render`）留在 forge-cli：内核先渲染出字符串填入 `HookOutcome::StopReason`，forge-agents 的信封渲染只接收该字符串。两条既有依赖（render.rs:7-8）就此解除，forge-agents 不引入 forge-dispatch / forge-mcp 依赖。

逐字节一致的保障机制：

1. **键序由 serde_json 决定，不由代码决定**：工作区未启用 `serde_json/preserve_order`（全仓 `Cargo.toml` 无该配置），`Map` 是 `BTreeMap`，序列化按字典序输出。现有 `json!` 写法（hook/render.rs:45-93）与迁移后写法只要**键集合相同**，输出键序必然相同——迁移不引入也不删除任何键。
2. 值侧：`permissionDecision`/`decision`/`reason`/`overwrite`/`injectSteps` 等值全部原样搬运；`hookEventName` 取 `EnvelopeFill`（Claude/Codex："PreToolUse"/"SubagentStart"）；Decision 臂的 `stop` 放行取 `DecisionTemplate.stop_pass`。
3. 输出通道不动：`println!("{value}")` 与 stderr 诊断的路径原样保留（hook/mod.rs:117-131）。
4. 证据由 AC 收口：信封按（格式 × 入口 × 形状）全 JSON 断言矩阵，基线取自改动前渲染输出（spec §2），不靠「看起来一样」。

## 3. 解释器分派点

落点总览：3.1 安装编排留在 forge-cli（`install/mod.rs`）；3.2 hooks 读写、3.3 资产渲染、3.4 hook 归一、3.6 信封渲染迁入 forge-agents（`hooks_config.rs` / `render.rs` / `normalize.rs` / `envelope.rs`）；3.5 hook 入口留在 forge-cli（依赖 forge-dispatch 内核切片与 `Kernel` 装配）；3.7 探测在 forge-mcp，形态解释经 forge-agents `probe.rs`。

**逐点确认：所有分派均不按 `Agent` 分派**——3.1 按 `McpFormat`、3.2 按 `HooksShape`、3.3 按 `ExpertFormat` 与 `ExpertFileLayout`、3.4 按 `EntryKind` 与 `HookInput` 字段、3.5 按 `WorkerStartAssembly` 与 `SessionParams`、3.6 按 `HookEnvelope`、3.7 按前缀字符串与 `ExpertFileLayout`。`Agent` 在全部解释器里只作为不透明值传入 `definition()` 取定义，从不出现在匹配臂或等值比较中。

统一前提：forge-cli 的 clap 枚举改名 `AgentArg`（install/args.rs:3-9），加穷尽转换

```rust
// 示意 —— install/args.rs
impl From<AgentArg> for Agent {
    fn from(v: AgentArg) -> Self {
        match v { AgentArg::Claude => Agent::ClaudeCode, AgentArg::Antigravity => Agent::Antigravity, AgentArg::Codex => Agent::Codex }
    }
}
impl AgentArg { pub(crate) fn as_str(self) -> &'static str { match self { AgentArg::Claude => "claude", AgentArg::Antigravity => "agy", AgentArg::Codex => "codex" } } }
```

对 `AgentArg` 的 `match` 只出现在 `From` 与 `as_str`（AC）；`render::Host` 枚举删除并入 `Agent`（spec §3）。

### 3.1 install 编排（forge-cli `install/mod.rs`，留在 forge-cli）

```rust
// 示意
let agent = Agent::from(args.agent);
let d = agent.definition();
let scope = Scope::from(args.scope);
let layout = d.layout(scope).resolve(home_root, project_root);
match layout.mcp.format {
    McpFormat::Registry => registry::install/uninstall(runner, claude)?,
    McpFormat::JsonEntry => mcpjson::install(&layout.mcp_file, plain_entry(&exe), layout.mcp.duplicate)?,
    McpFormat::JsonEntryWithEagerTools => mcpjson::install(&layout.mcp_file, eager_tools_entry(&exe), layout.mcp.duplicate)?,
    McpFormat::Toml => mcptoml::install(&layout.mcp_file, &exe, layout.mcp.duplicate)?,
}
```

替代现 `match (layout.mcp_channel, layout.mcp_file)` 与按应用选 entry 的分支（install/mod.rs:185-225）；`render_host()`（mod.rs:93-99）删除。提示输出改遍历 `d.install.hints`，`ProjectOnly` 仅在 `scope == Project` 时发（替代 mod.rs:107-118、272-290 的三个常量与 match）。

### 3.2 hooks 读写（forge-agents `hooks_config.rs`；现 install/hooks.rs）

```rust
// 示意
pub fn install(definition: &AgentDefinition, file: &Path, exe: &Path) -> Result<Outcome, io::Error> {
    match definition.hook.install.shape {
        HooksShape::HooksKey => hooks_key_install(definition, file, exe),
        HooksShape::TopLevelKey(name) => top_level_key_install(definition, file, exe, name),
    }
}
```

条目循环改 `for (event, matcher, entry) in definition.hook.install.entries`（替代 hooks.rs:46-111 的 `entries(agent)`）；`validate` 只在 `shape == HooksKey` 时做数组校验（替代 hooks.rs:136 的 `matches!(agent, Claude|Codex)`）；卸载空键行为由 `keep_empty_hooks_on_uninstall` 承载（替代 hooks.rs:269 的 `agent == Agent::Codex`）。`Outcome` Display 文案不动（AC）。

### 3.3 资产渲染（forge-agents `render.rs`；现 forge-cli install/render.rs、expert.rs、skill.rs）

```rust
// 示意
pub fn render_expert(definition: &AgentDefinition, canonical: &str) -> Result<String, RenderError> {
    match &definition.install.expert {
        ExpertFormat::Markdown(rules) => render_markdown(definition, canonical, rules),
        ExpertFormat::Toml(rules) => render_toml(canonical, rules),
    }
}
pub fn expert_file(definition: &AgentDefinition, agents: &Path, name: &str) -> PathBuf  // 按 ExpertFileLayout：name.md ∣ name/agent.md ∣ name.toml
pub fn marker_for(definition: &AgentDefinition) -> &'static str                        // 按格式臂：HTML 注释 ∣ TomlRules.marker
```

`tool_name/ask_name/subagent_name`（render.rs:40-61）改读 `d.install.tools`；`expert_tool_name`（render.rs:63-102）改查 `d.install.expert_tool_map`；tools 行样式与 extra 字段由 `MarkdownRules` 承载（替代 render.rs:122-133、201-206 的按 Host 分叉）。`skill.rs` 仅 `BackupBatch::new` 的 `agent.as_str()` 改读 `definition().identity.cli_name`（skill.rs:21-29），其余机械不动。

### 3.4 hook 归一（forge-agents `normalize.rs`；现 forge-cli hook/normalize.rs）

```rust
// 示意
pub fn normalize(definition: &AgentDefinition, entry: EntryKind, raw: &str) -> Result<NormalizedInput, NormalizeError> {
    let input = &definition.hook.input;
    if !input.required.is_empty() { validate_required(entry, input.required, object)?; }
    let session = session_of(definition, object);          // 字段名表 + 前缀 + worker 判定
    match entry {
        EntryKind::PreToolUse => Ok(PreToolUse { session, call: classify_tool_call(&input.tool_call, object)? }),
        /* WorkerStart / WorkerStop / Stop 结构不变 */
    }
}
```

`session_of`（normalize.rs:158-193）的三个字段名 match 与 worker 判定 match 改读 `HookInput`；`validate_codex_required`（normalize.rs:195-211）泛化为 `validate_required`，按 `required` 表校验——三应用共享同一函数，无表即不校验（与「缺失非必填字段三应用均不报错」AC 一致）；`claude_tool_call/codex_tool_call`（normalize.rs:213-239）合并为 `Flat` 支路，`agy_tool_call`（normalize.rs:241-280）变 `Nested` 支路。`MissingField` 诊断文案里的 "Codex" 前缀（normalize.rs:29）由必填表是否非空与原文案锚定用例约束，实现时保留原字符串。注意：解释器函数内部标识符一律应用中立（`worker_start_merged_entry`、`Flat`/`Nested` 支路等），字符串字面量中的应用名按 §6 的「字面量不动」原则保留。

### 3.5 hook 入口（forge-cli `hook/mod.rs`，留在 forge-cli）

本节整体留在 forge-cli：`Kernel` 装配与开库、`forge_dispatch` 内核切片调用均依赖 forge-dispatch，不能进 forge-agents。分派逻辑改为读 forge-agents 定义、产出 `HookOutcome` 值（§2.2），入口只做装配与对接。

```rust
// 示意
NormalizedInput::WorkerStart { session } => match d.hook.worker_start {
    WorkerStartAssembly::Plain => worker_start_entry(kernel, &session),
    WorkerStartAssembly::Merged => worker_start_merged_entry(kernel, &session),
},
```

替代 mod.rs:172-175 的 `match args.agent`。`pre_tool_use`（mod.rs:466-491）按 `d.hook.session_params` 分派：`IntoInput` 克隆 input 后并入，`ReplaceInput` 整体重写；`session_params()`（mod.rs:494-509）不改（与 agent 无关）。`agent_label`（mod.rs:456-462）删除，事件台账标签改 `d.identity.cli_name`。前缀模块 hook/agent.rs 整体删除（normalize 直接读 `definition.identity.session_prefix`）。

### 3.6 hook 渲染（forge-agents `envelope.rs`；现 forge-cli hook/render.rs）

见 §2.2。`render(agent, entry, outcome)` 改 `render(&d, entry, outcome)`，两个模板族函数 `hook_specific`/`decision` 分别收编现 `claude()`/`antigravity()`（render.rs:45-93）。

### 3.7 专家探测（forge-mcp `tools/claim_tools.rs`，形态解释经 forge-agents `probe.rs`）

`ProbeHost` 类型与签名不变（裁决）；`from_session_id` 改读 forge-agents 前缀表，且**不出现 `Agent::` 限定匹配**（守卫）。`ProbeHost` ↔ `Agent` 的映射有两条不触碰 `Agent::` 变体的写法：

```rust
// 示意 —— forge-mcp tools/claim_tools.rs（取方案 1：下标对位）
pub fn from_session_id(session_id: &str) -> Option<Self> {
    Agent::from_session_prefix(session_id).map(|a| Self::ALL[agent_index(a)])
}
impl ProbeHost { pub const ALL: [ProbeHost; 3] = [Self::ClaudeCode, Self::Antigravity, Self::Codex]; }  // 顺序与 Agent 变体声明一致（结构 pin）
```

```rust
// 示意 —— 备选方案 2：按前缀字符串映射，不经 Agent 枚举
pub fn from_session_id(session_id: &str) -> Option<Self> {
    let prefix = FORGE_AGENTS.prefixes();          // 或直接逐个 starts_with 三条前缀常量
    match session_id { _ if session_id.starts_with(p1) => Some(Self::ClaudeCode), /* … */ _ => None }
}
```

取**方案 1**：`agent_index(a)` 由 definition.rs 提供（`agent as usize`，不触及变体名），`Self::ALL` 里出现的是 `ProbeHost` 自身变体（`ProbeHost` 枚举与签名不变是既有裁决，且守卫 d/e 只锚 `Agent::$V`，`Self::ClaudeCode` 不命中）——两处都与约束 3 一致（约束 3 圈定的是 forge-agents crate 内；forge-mcp 侧按既有裁决保留 `ProbeHost` 变体名，由顺序对位注释 pin 与 `Agent` 变体声明一致）。

**对位顺序的保障分层**：`Agent` 判别式（`agent as usize`）与 `ProbeHost::ALL` 的顺序都只靠注释 pin，没有编译期保证——若有人重排 `Agent` 变体或 `ALL` 字面量，`ALL[agent_index(a)]` 静默错位。保障分两层：

1. **行为级兜底（既有，不新增）**：forge-mcp 现有测试 `probe_host_parses_known_session_id_prefixes`（claim_tools.rs:499-516）断言三条前缀各自映射到正确的 `ProbeHost` 变体——它是 `ProbeHost::from_session_id` 全路径（前缀反查 → 下标对位）的行为级对位兜底，改排任何一侧该测试即红。该测试保留并随步 6 一并跑绿即可，不需要新增等价测试。
2. **const 断言（评估：值得，成本低）**：在 forge-agents 侧补 `const _: () = assert!(Agent::ClaudeCode as usize == 0 && Agent::Antigravity as usize == 1 && Agent::Codex as usize == 2);`（Rust 1.79+ 的 const 块 `assert!`），把「判别式 = 声明顺序」这一侧编译期 pin 死。`ProbeHost::ALL` 一侧若也要 pin，可在 forge-mcp 的测试里加同型 const 断言（`ProbeHost` 判别式未显式声明，需先给 `ProbeHost` 补 `#[repr(u8)]` 或显式判别式才可比——这是唯一成本点）。裁决：forge-agents 侧 const 断言纳入步 2 实现；forge-mcp 侧是否给 `ProbeHost` 加显式判别式以启用同型断言，交由实现步 6 视改动量决定，不强求。

`project_agents_dir/user_agents_dir/is_expert_file_installed`（claim_tools.rs:100-123）改读定义：目录取 `d.install.user/project.agents_dir` 的 `RelPath` 解析，文件形态取 `d.install.expert_file`。三个 `match ProbeHost` 分支随之删除，ProbeHost 仅作为对外签名保留的薄映射。

### 3.8 差异全集逐行归属表

> 计数口径：本表共 **24 行**，以「差异」列逐行计——同组内每条差异独立成行，不按组折叠；与主文档引用本表时的行数以 24 为准。

| 组 | 差异 | 现处 | 定义字段 | 消费解释器 |
|---|---|---|---|---|
| 身份 | 会话前缀 | hook/agent.rs:4-10；claim_tools.rs:34-44 | `identity.session_prefix` | 3.4 归一（加前缀）、3.7 探测（反查） |
| 身份 | `--agent` 取值 | install/args.rs:12-18 | `identity.cli_name` | `From<AgentArg>`/`as_str`（唯一豁免点） |
| 身份 | 事件台账应用标签 | hook/mod.rs:456-462 | `identity.cli_name` | 3.5 stop_entry |
| 落点 | 用户级 6 项 | host.rs:33-41,51-69,79-87 | `install.user` | 3.1/3.2/3.3 |
| 落点 | 项目级 6 项 | host.rs:42-50,70-78,88-96 | `install.project` | 同上 |
| MCP 配置 | 格式 | host.rs:8-12 + layout 各臂 | `layout(scope).mcp.format` | 3.1 |
| MCP 配置 | 重复条目策略 | host.rs:100-105 | `layout(scope).mcp.duplicate` | 3.1（mcpjson.rs:66、mcptoml） |
| 资产渲染 | 工具名前缀 | render.rs:40-45 | `install.tools.mcp_prefix` | 3.3 `{{tool:}}` |
| 资产渲染 | 提问工具名 | render.rs:47-53 | `install.tools.ask` | 3.3 `{{ask}}` |
| 资产渲染 | 派发工具名 | render.rs:55-61 | `install.tools.dispatch` | 3.3 `{{subagent}}` |
| 资产渲染 | 专家工具名映射表 | render.rs:63-102 | `install.expert_tool_map` | 3.3 tools 行 |
| 资产渲染 | 专家档案格式 | render.rs:189-255 | `install.expert` | 3.3 |
| 资产渲染 | 专家文件形态 | expert.rs:94-100；claim_tools.rs:116-123 | `install.expert_file` | 3.3、3.7 |
| hook 安装 | 条目表 | hooks.rs:46-111 | `hook.install.entries` | 3.2 |
| hook 安装 | 顶层键与分组形状 | hooks.rs:15-16,215-302 | `hook.install.shape` | 3.2 |
| hook 安装 | 卸载空键保留 | hooks.rs:269 | `hook.install.keep_empty_hooks_on_uninstall` | 3.2 |
| hook 运行 | 输入字段名表 | normalize.rs:158-193 | `hook.input.{session_id,root_session_id,agent_type}` | 3.4 |
| hook 运行 | worker 判定策略 | normalize.rs:169-175 | `hook.input.worker` | 3.4 |
| hook 运行 | 按入口必填字段表 | normalize.rs:195-211 | `hook.input.required` | 3.4 |
| hook 运行 | 工具调用形状（含 MCP 识别三字段与前缀、派发别名） | normalize.rs:213-280 | `hook.input.tool_call` | 3.4 归一分类、3.5 派发支路 |
| hook 运行 | 信封格式与填充值 | render.rs:38-97 | `hook.envelope`（臂携带 fill/template） | 3.6 |
| hook 行为 | worker-start 装配 | hook/mod.rs:172-175 | `hook.worker_start` | 3.5 |
| hook 行为 | 会话参数并入 | hook/mod.rs:478-490 | `hook.session_params` | 3.5 |
| 提示 | 安装提示清单 | install/mod.rs:107-118,272-290 | `install.hints` | 3.1 |

### 3.9 forge-agents 统一 API（`pub`）清单

对外只有一套 API（§0 约束 1）：每个公开函数的入参都含 `Agent` 或 `&AgentDefinition`，调用方拿定义后自行读字段，永不按应用名分支。清单如下，其余一律 `pub(crate)`：

| 公开项 | 签名（示意） | 入参 | 返回 | 消费方 |
|---|---|---|---|---|
| `Agent` | `enum Agent { … }` | — | — | forge-cli、forge-mcp（不透明值，禁止匹配变体，见 §5） |
| `AGENTS` | `const [Agent; 3]` | — | 全量应用表 | forge-cli 测试遍历、`from_session_prefix` |
| `Agent::definition` | `const fn definition(self) -> &'static AgentDefinition` | `Agent` | `&'static AgentDefinition` | forge-cli install/hook、forge-mcp（取定义的唯一入口） |
| `from_session_prefix` | `fn from_session_prefix(session_id: &str) -> Option<Agent>` | 会话 id 字符串 | `Option<Agent>` | forge-mcp `from_session_id`（3.7） |
| `agent_index` | `const fn agent_index(agent: Agent) -> usize` | `Agent` | 下标 | forge-mcp `ProbeHost::ALL` 对位映射（3.7） |
| `AgentDefinition` 及子结构 | `Identity`/`InstallDefinition`/`HookDefinition` 及全部字段类型（layout.rs、format.rs） | — | — | 全体消费方（读字段，不调用逻辑） |
| `hooks_config::install` | `fn install(&AgentDefinition, file: &Path, exe: &Path) -> Result<Outcome, io::Error>` | 定义 + 文件路径 + 可执行文件 | 结果/错误 | forge-cli install 编排（3.2；卸载函数同型） |
| `render_expert` | `fn render_expert(&AgentDefinition, canonical: &str) -> Result<String, RenderError>` | 定义 + 专家正典名 | 渲染串/错误 | forge-cli install（3.3） |
| `expert_file` | `fn expert_file(&AgentDefinition, agents: &Path, name: &str) -> PathBuf` | 定义 + agents 目录 + 名字 | 落点路径 | forge-cli install（3.3） |
| `marker_for` | `fn marker_for(&AgentDefinition) -> &'static str` | 定义 | 归属标记 | forge-cli install（3.3） |
| `normalize` | `fn normalize(&AgentDefinition, EntryKind, raw: &str) -> Result<NormalizedInput, NormalizeError>` | 定义 + 入口 + 原始输入 | 归一值/错误 | forge-cli hook 入口（3.4）；`NormalizedInput` 随迁公开 |
| `envelope::render` | `fn render(&AgentDefinition, EntryKind, &HookOutcome) -> Option<Value>` | 定义 + 入口 + 归一结果 | JSON 信封 | forge-cli hook 入口（3.6）；`HookOutcome` 随迁公开 |
| `probe` 形态函数 | `fn is_expert_file_installed(&AgentDefinition, agents_dir: &Path, name: &str) -> bool` 等 | 定义 + 目录 + 名字 | 判定结果 | forge-mcp 探测（3.7） |
| `RelPath::resolve` | `fn resolve(&self, root: &Path) -> PathBuf` | 根目录 | 绝对路径 | forge-cli、forge-mcp（数据类型方法，入参约定外） |

**「公开函数第一参数为 `Agent` 或 `&AgentDefinition`」能否机械可查**：能，附两条前置约定——① 统一 API 函数的参数顺序固定把 `Agent`/`&AgentDefinition` 放第一位（本表已按此排布，`normalize` 由 `(entry, definition, …)` 调整为 `(definition, entry, …)`）；② 少数例外按名称白名单登记：`agent_index`、`from_session_prefix`（查表/反查辅助，入参是标量）与 `RelPath::resolve`（数据类型自身方法）。机械规则可用 ast-grep 实现：`files` 限定 `crates/forge-agents/src/{definition,hooks_config,render,normalize,envelope,probe}.rs`，pattern 锚 `pub fn $NAME($T, $$REST)` 且第一参类型非 `Agent`/`&AgentDefinition` 又不在白名单即报（实现步 7 时与守卫同批定形）。该约定不进 §5 的主守卫文件（避免单文件多 id），作为独立规则或 README 约定登记。

模板族函数（`hook_specific`/`decision`）、渲染内部辅助、`pub(crate)` 级常量不进公开面。

## 4. 文件级改动清单与迁移顺序

| 步 | 文件 | 动作 | gate |
|---|---|---|---|
| 0 | `crates/forge-cli/tests/fixture/`、`crates/forge-cli/tests/` | **先取证**：用改动前实现跑真实 `forge install` 产出六份金样目录树（夹具附来源提交）、hook 信封矩阵基线、混合第三方条目卸载夹具；新增比对/矩阵/非法 `--agent` 退出码 2 用例。此步在旧实现上全绿 | ✅ 全绿 |
| 1 | `crates/forge-agents/`（新 crate）、根 `Cargo.toml` workspace 成员、`lints/src/lib.rs`、各 crate `Cargo.toml` | 建 crate 骨架（`lib.rs` 空门面），workspace 成员登记；`lints/src/lib.rs` 白名单登记三项（forge-agents → [forge-infra]；forge-cli、forge-mcp 各加 forge-agents）；forge-cli、forge-mcp、forge-agents 的 `[lints] workspace = true`。纯增量，无行为改动 | ✅ 全绿 |
| 2 | `crates/forge-agents/src/{lib,definition,layout,format,render,normalize,envelope,hooks_config,probe}.rs`、`crates/forge-agents/src/agents/{mod,claude_code,antigravity,codex}.rs` | 定义模块与全部类型；三条 `const` 各落 `src/agents/<应用>.rs`（纯数据，无函数）；`definition.rs` 的 `definition()` 查表与 `from_session_prefix`；解释器纯函数（§1 模块划分）。模块结构按 §0 三层：`lib.rs` 门面、`src/agents/**` 纯数据、其余为通用解释器；内联单元测试随实现一起迁入 | ✅ 全绿 |
| 3 | `crates/forge-cli/src/install/args.rs` | `Agent`→`AgentArg`，加 `From<AgentArg> for Agent`；全部调用点改用 forge-agents `Agent`。既有测试此时仍引用旧名，一并改 import | ✅ 全绿 |
| 4 | forge-cli `install/host.rs` 删除；`{mod,hooks,render,expert,skill,mcpjson,mcptoml,block,permissions,registry}.rs` | 落点、MCP 分派、条目表、渲染、提示改读定义；hooks 读写与资产渲染的实现体迁 forge-agents（forge-cli 侧留薄调用层，见下方测试说明）；`render::Host` 删除。金样与提示行序用例在此步开始起守卫作用 | ✅ 全绿（金样/矩阵锚定行为不变） |
| 5 | forge-cli `hook/agent.rs` 删除；`hook/{normalize,mod,render}.rs` | 归一与信封渲染实现体迁 forge-agents（`normalize.rs`、`envelope.rs`，`HookOutcome` 随迁）；`stop_reason` 回执渲染留 forge-cli（§2.2）；入口分派、`Kernel` 装配、开库留 forge-cli 改读定义 | ✅ 全绿 |
| 6 | `crates/forge-mcp/src/tools/claim_tools.rs` | `from_session_id` 改读 forge-agents 前缀表（结构 pin），目录与文件形态改经 forge-agents `probe.rs`；`ProbeHost` 签名不动 | ✅ 全绿 |
| 7 | `lints/rules/forge-agent-single-source.yml`、`lints/rule-tests/`、`lints/README.md` | 守卫规则 + 正反用例 + 登记（§5）；全仓回扫收口残留字面量 | ✅ 全绿 |
| 8 | `crates/**/src/**/*.rs` 注释 | 「宿主」→「agent 应用」（§6） | ✅ 全绿 |
| 9 | 根 `Cargo.toml` 版本 PATCH 递增（独立提交）；`server.rs` 版本字面量同步 | — | ✅ 全绿 |
| 10 | `.forge/docs/architecture.md` | 模块清单补 `forge-agents` 节与「独立成包的判据」 | ✅ 全绿 |

顺序约束：步 0 必须最先（金样来源是改动前实现）；步 4、5、6 可分别独立提交；步 7 依赖 4-6 收口完成，否则守卫对存量误报。

**解释器迁移时的测试迁移**（最小改法）：

- forge-agents 自带内联 `#[cfg(test)] mod tests`：归一、信封渲染、资产渲染、hooks 配置装配的纯函数测试随实现体一起迁入 forge-agents（现 hook/render.rs:105-235、normalize.rs 内联测试为样板），在 forge-agents 内保持全绿。
- forge-cli 的 `tests/` 进程内测试经 `#[path = "../src/..."]` 直接挂实现源码（install_user.rs:3、install_codex.rs:1、experts.rs:2、skills.rs:2 等均挂 `../src/install/mod.rs`，hook_codex.rs:13 挂 `../src/hook/mod.rs`；已核对，`experts.rs`/`skills.rs` 同为挂 `install/mod.rs`）。最小改法：**`#[path]` 挂载点不变**——forge-cli 侧的 `install/mod.rs`、`hook/mod.rs` 文件保留（薄调用层 + 模块声明），`mod` 树内对迁走实现体的引用改为 `use forge_agents::…`；测试经薄层调用落到 forge-agents 实现，断言与夹具零改动。
- 若薄层保留后 forge-cli 侧只剩转发代码，步 7 的守卫 `ignores` 只豁免 `crates/forge-agents/src/agents/**`（纯数据文件，见 §5）——forge-cli 薄调用层与 forge-agents 的通用解释器模块都受守卫覆盖（不含应用名字面量与 `Agent::` 变体名，不触发规则）。

## 5. 守卫规则：`lints/rules/forge-agent-single-source.yml`

同主题 id 共文件（对齐 prod-no-test-backdoor.yml 的复合 `any` 写法；主规则一个 id，子规则 a/f/g 各自独立 id），`files: crates/*/src/**/*.rs`，`ignores: ["crates/forge-agents/src/agents/**", "**/tests.rs", "**/tests/**"]`——只豁免 forge-agents 的纯数据文件与测试文件；子规则 a 独立 id，按文件路径豁免 definition.rs / args.rs / claim_tools.rs 三个既有定义点；**forge-agents 的通用解释器与 `definition.rs` 一并受守卫覆盖**（裁决：守卫同样管 forge-agents 自身）。豁免链用 `not` + `inside`（沿用 prod-no-test-backdoor.yml:65-90 的 `stopBy: not` 写法）排除内联 `mod tests` 与查表函数。

守卫对新结构的适用面：

- 子规则 d/e（`Agent::` 匹配臂 / 等值比较）对 forge-agents **生效**：解释器模块与 `definition.rs` 受控，仅 `fn definition` 与 `from_session_prefix` 两处查表经豁免链排除；`src/agents/**` 经 `ignores` 整体豁免（纯数据文件里的 `Self::Codex =>` 查表臂与字面量合法）。forge-cli（含薄调用层）与 forge-mcp 仍受控。**d 的覆盖声明（如实）**：`inside: {kind: match_arm}` 只覆盖 `match` 的显式臂，三类写法为已知残余、d/e 均不命中——① `matches!(agent, Agent::Codex)` 宏调用的 token_tree 内不是 `match_arm` 节点；② `use …::Agent::*` 后的裸变体臂 `Codex =>`（无 `Agent::` 限定）；③ 限定路径 `crate::Agent::Codex`（整条路径是一个节点，内部无独立 `Agent::Codex` 子树）。这三类在 rule-test 里列为**残余样本**并在 note 写明「守卫不覆盖，靠 review 约定」；是否给 d 补 regex 兜底见下方「子规则 d 残余与 regex 兜底评估」。
- 子规则 b/c（目录/前缀字面量）在 forge-agents 内只可能命中 `src/agents/**`（已豁免）；解释器读 `definition.identity.session_prefix` 等字段，无字面量。
- `definition.hook.envelope` 上对 `HookEnvelope::HookSpecific` / `Decision` 的匹配属于**按格式分派**（锚的是枚举自身变体，非 `Agent::$V`），不触发任何子规则，无需豁免。
- 新增子规则 f：`src/agents/**` 下出现任何 `fn` 即报——纯数据文件的形态守卫，独立规则（`files` 限定 `crates/forge-agents/src/agents/**/*.rs`，`kind: function_item`——pattern 收代码片段、kind 收节点类型，锚节点类型用 kind），无豁免链。

| # | 子规则 | rule 形态 |
|---|---|---|
| a | 应用名变体的枚举定义 | `kind: enum_item` + `all:` [name 含 `(?i:agent|host)`（局部分组，不用全局 `(?i)`——避免误染 body 内区分大小写的变体名正则，lints/AGENTS.md 约定），body 内 `enum_variant` 名命中 `^(?:Claude|ClaudeCode|Antigravity|Agy|Codex)$`] |
| b | 应用配置目录字面量 | `kind: string_literal`，regex `\.claude|\.gemini|\.codex` |
| c | 会话前缀字面量 | `kind: string_literal`，regex `(?:claude-code|agy|codex):` |
| d | `Agent::` 变体作匹配臂 | pattern `Agent::$V`，`inside: { kind: match_arm, stopBy: end }`（只覆盖 `match` 显式臂；`matches!` 宏、`use …::*` 后裸变体臂、`crate::Agent::` 限定路径三类为已知残余，见上方覆盖声明） |
| e | `Agent::` 变体等值比较 | pattern `$L == Agent::$V`、`Agent::$V == $R` 与 `$L != Agent::$V`、`Agent::$V != $R`（`!=` 形态与 `==` 同批登记，反向用例覆盖） |
| f | `src/agents/**` 禁止 `fn` | 独立规则：`files: crates/forge-agents/src/agents/**/*.rs`，`kind: function_item`（纯数据文件出现任何 `fn` 即报） |

**子规则 d 残余与 regex 兜底评估**：给 d 补一条文本级 regex 兜底（新子规则，任一节点文本命中 `Agent::(?:ClaudeCode|Antigravity|Codex)` 且不在豁免链内即报）技术上可行——regex 扫的是节点文本，能同时抓住 `matches!` 宏、裸变体（配合对 `use …::*` 的另一条 regex）、限定路径三类残余，且不受 ast-grep 模式匹配语义限制。代价：它绕过 AST 语义，注释或文档字符串里出现 `Agent::Codex` 字样会误报，需再叠「排除 comment 节点」条件，规则复杂度上升；且它会与 d 在正常 `match` 臂上双报（需 `not` 互斥）。**裁决：不默认纳入主规则，作为退路登记**——若步 7 验证中残余三类在真实代码里出现且漏报造成实质风险（如有人真写出 `matches!`），再启 regex 兜底并同批在 README 登记误报面；当前残余靠 rule-test 残余样本 + review 约定收口。

统一豁免链（对 a-e 生效；f 为独立规则不走此链）：

```yaml
not:
  any:
    - inside: { kind: mod_item, has: { kind: attribute_item, regex: '#\[\s*cfg\s*\(\s*test\s*\)\]' }, stopBy: end }   # 内联 mod tests
    - inside: { kind: function_item, regex: '(?s)fn definition\(', stopBy: end }        # definition.rs 查表
    - inside: { kind: function_item, regex: '(?s)fn from_session_prefix', stopBy: end } # definition.rs 前缀反查
    - inside: { kind: impl_item, regex: '(?s)From<AgentArg> for Agent', stopBy: end }   # 唯一 From 转换点
# （as_str 已删除；impl ProbeHost 不再整块豁免，ProbeHost::definition 由 fn definition 函数级豁免覆盖）
```

`AgentArg::` 的匹配臂/比较（AC 反向用例）天然不命中 d/e——规则锚的是 `Agent::` 精确限定路径，`AgentArg::` 不匹配 pattern `Agent::$V`（标识符边界），无需额外豁免；用反向用例固化该判断。

**函数级豁免须在 `lints/README.md` 登记**（对齐 lints/AGENTS.md 的豁免登记约定）：`fn definition` 与 `fn from_session_prefix` 两处函数级豁免放行了「函数体内对同名规则的误放行面」——即这两个函数名下若新增非查表的 `Agent::$V` 匹配/比较，守卫不会报。因此步 7 落地时必须在 `lints/README.md` 登记这两条豁免及其理由（「definition.rs 查表与前缀反查是约束 3 圈定的唯一合法变体名出现点」），并在登记处写明豁免范围限定在 forge-agents 的 `definition.rs`，防止后续复用豁免写法扩散到其他函数。

`lints/rule-tests/forge-agent-single-source-test.yml` 用例清单：

- invalid（应报）：枚举 `AgentKind { Claude, Codex }`（a）；`".claude/settings.json"` 字符串（b）；`"claude-code:abc"` 字符串（c）；`match x { Agent::ClaudeCode => … }`（d，含 forge-agents 解释器内的同类写法）；`if x == Agent::Codex`（e）；`crates/forge-agents/src/agents/codex.rs` 里出现 `fn`（f）。
- valid（不报）：`AgentArg` 枚举定义（含 `#[value(name = "agy")]`）；`match v { AgentArg::Claude => … }`；`ProbeHost` 枚举定义与其 `from_session_id` 实现；forge-agents 通用解释器里把 `Agent` 当不透明值传递（`for agent in AGENTS { agent.definition() … }`，不触及变体名）；`src/agents/codex.rs` 的 `.codex`/`codex:` 字面量与 `Self::Codex =>` 查表臂（ignores 豁免）；`definition.rs` 的 `fn definition` / `from_session_prefix`（豁免链）；被 `#[cfg(test)] mod tests` 包住的同类代码；`AgentArg::Codex` 比较与匹配臂；`.agents` 这类非清单路径字面量。
- **残余样本（守卫不覆盖，列为「valid（漏报已知）」并在 test 文件 note 写明「靠 review 约定收口，或按退路启 regex 兜底」）**：`matches!(agent, Agent::Codex)`（宏 token_tree 非 match_arm）；`use …::Agent::*` 后的裸变体臂 `Codex =>`；`crate::Agent::Codex` 限定路径比较与匹配臂。`foo::Agent::$V` 同理（限定路径不锚定，b/c 字面量类规则的词边界说明一并进 note）。

**预计不稳的豁免链与退路**：

- 子规则 a 的「枚举名含 agent/host」正则易误伤未来无关枚举（如 `AgentKind`、`HostKind` 测试辅助），且 body 内变体名正则对嵌套枚举（enum 内 enum 场景罕见）可能漏报。若 `ast-grep test` 调不稳，按 spec §3 预案退路：**收窄 a 为「枚举名精确等于 `Agent`/`ProbeHost`/`Host` 的重定义」+ 字面量规则兜底**，并在 `lints/README.md` 登记测试侧白名单，不为扫测试放宽 files。
- 子规则 d/e 的函数级 `inside … regex` 豁免（`fn definition` / `from_session_prefix` / `as_str`）依赖函数签名文本形态；若格式化变动导致误放行，退为按 `files` 精确豁免 `crates/forge-agents/src/definition.rs` 与 forge-cli/args.rs（文件级豁免 + 守卫 comment 注明理由），可行性由 AC 的反向用例先行验证。
- 子规则 f 若 ast-grep 对「任意 fn」的 pattern 锚不稳，退为收紧 `files` 到具体应用文件并按 `function_item` 精确匹配；该规则失败时 `src/agents/**` 纯数据性退回 code review 约定（README 登记）。

## 6. 术语改名波及面

全仓 `crates/**/src/**/*.rs` 含「宿主」的源码文件 **18 个**：

forge-cli：`main.rs`、`install/{mod,block,expert,hooks,host,render,skill,mcpjson}.rs`、`hook/{mod,normalize,render}.rs`；forge-mcp：`tools/claim_tools.rs`、`server.rs`；forge-dispatch：`{hooks,stop,settle,brief}.rs`。

- 仅改**注释行**（`//!`、`///`、`//`）约 40 处；`host.rs` 本身在步 4 删除，其实际改写量为 17 个文件。
- **字符串字面量一律不动**：回执文案「未在当前宿主安装」（claim_tools.rs:324）、提示「跨宿主覆盖冲突风险」（install/mod.rs:117）、简报正文（brief.rs:472）、settle.rs:687 等属于对外行为，逐字节不变约束优先于改名；`crates/*/tests/` 下的测试文件不在范围。
- `forge-dispatch` 的注释属波及面（如 hooks.rs:3），但 `DispatchTool` 代码不动。

## 未决事项

1. **Codex 项目级提示条数**：AC 记「额外三条」，现实现常量为 Always 2 条 + ProjectOnly 2 条（install/mod.rs:112-118）；定义按现实现逐字收录，若 AC 计数口径不同，以金样输出行为判据仲裁。
2. **守卫子规则 a 的豁免稳定性**：见 §5 退路，实现步 7 时先跑 `ast-grep test` 定形。
3. **守卫子规则 f（纯数据文件禁 fn）与统一 API 第一参规则的定形**：均为新增机械规则，锚法与误报面需在步 7 与 `ast-grep test` 同批验证；f 失败时退回 code review 约定（§5 退路）。
4. **统一 API 白名单范围**：`agent_index`/`from_session_prefix`/`RelPath::resolve` 三项豁免「第一参数」约定的名单是否收窄（如 `agent_index` 并入 `definition.rs` 查表、不再单独公开），实现步 7 结合 forge-mcp 实际用法复核。
5. **安装编排与启动器迁入 forge-agents**：`install/mod.rs` 的 `run_with_reporter*`、备份、清单与启动器迁移留后续 spec（裁决已定，本 spec 不做）；届时 forge-cli 侧薄调用层是否撤销一并裁决。
6. **`HookOutcome` 归属复核点**：`HookOutcome` 以纯值枚举迁入 forge-agents（§2.2）；若实现中发现某个变体必须携带 forge-dispatch 的类型（如 `StopReason` 内持 `ClaimReceipt`），按 §2.2 切法改为携带已渲染字符串，不得引入 forge-dispatch 依赖。
7. **`ProbeHost` 显式判别式**：forge-agents 侧的 const 断言（§3.7）已纳入步 2；forge-mcp 侧是否给 `ProbeHost` 加 `#[repr(u8)]`/显式判别式以启用同型 const 断言，步 6 视改动量决定（§3.7），不加则以既有测试 `probe_host_parses_known_session_id_prefixes`（claim_tools.rs:499-516）为行为级兜底。
8. **守卫子规则 d 的 regex 兜底**：三类残余（`matches!`、`use …::*` 裸变体臂、`crate::Agent::` 限定路径）默认靠 rule-test 残余样本 + review 约定收口；若步 7 验证中残余漏报造成实质风险，按 §5 退路启 regex 兜底并在 `lints/README.md` 登记误报面。

## 后记

本文按验收时的边界写就，正本不改写。会话身份边界已由 session-identity-boundary 调整：agent 定义的身份只剩 `cli_name`（`crates/forge-agents/src/definition.rs` 的 `Identity`），不再含 `session_prefix`；会话前缀表移至 forge-dispatch 的 `session_identity`（`executor_of` / `executor_label` / `qualify`，`crates/forge-dispatch/src/session_identity.rs`）；forge-mcp 不再保留 `ProbeHost` 与 `from_session_prefix`/`agent_index`，专家探针经 `ExpertProbe` trait 由装配层注入（生产实现在 `crates/forge-cli/src/expert_probe.rs`）。正文相关陈述以当前代码为准。
