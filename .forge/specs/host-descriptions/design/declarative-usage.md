# Agent 应用定义的声明式用法

> Spec：[../spec.md](../spec.md)。本文说明定义、格式枚举与解释器三者的用法与边界。代码为示意，**类型、字段与函数签名以 [architecture.md](architecture.md) 为准**；数据取自仓库现有差异。

术语：**agent 应用**指承载 Forge 的外部应用（Claude Code、Antigravity、Codex）。

## 1. 三者的关系

```mermaid
flowchart LR
    subgraph infra["forge-agents"]
        D["每个应用一条 const 定义<br/>纯数据"]
        F["格式枚举<br/>专家档案 · MCP 配置 · hook 信封"]
        D --> F
    end
    subgraph cli["forge-cli / forge-mcp"]
        I["应用无关解释器<br/>按格式与行为枚举分派"]
        G["按格式成族的函数<br/>render_toml · mcptoml 读写 · 信封模板"]
        I --> G
    end
    D --> I
```

- **定义**回答「这个应用是什么」：字符串、路径、表、枚举值，没有函数。
- **格式枚举**回答「文件长什么样」：臂名是格式名，不是应用名。
- **解释器**回答「怎么读写」：只按格式与行为枚举分派，不出现应用名。

## 2. 定义的类型

```rust
// 示意
pub enum Agent { ClaudeCode, Antigravity, Codex }

pub enum ExpertFormat { Markdown(MarkdownRules), Toml(TomlRules) }
pub enum McpFormat { Registry, JsonEntry, JsonEntryWithEagerTools, Toml }
pub enum HookEnvelope { HookSpecific(EnvelopeFill), Decision(DecisionTemplate) }

pub enum WorkerDetection { AgentIdPresent, RootDiffersFromConversation }
pub enum WorkerStartAssembly { Plain, Merged }
pub enum SessionParamMerge { IntoInput, ReplaceInput }
pub enum DuplicatePolicy { Skip, Overwrite }
pub enum ToolCallShape { Flat { dispatch_tools: &'static [&'static str] }, Nested { mcp: McpCallFields, dispatch_tools: &'static [&'static str] } }

pub struct AgentDefinition {
    pub identity: Identity,          // 这个应用是谁：cli_name、session_prefix
    pub install: InstallDefinition,  // 装到哪、装什么
    pub hook: HookDefinition,        // hook 怎么接
}

pub struct Identity { pub cli_name: &'static str, pub session_prefix: &'static str }

pub struct InstallDefinition {
    pub user: Layout,
    pub project: Layout,
    pub mcp: McpConfig,        // 配置格式 + 重复条目策略
    pub expert: ExpertFormat,
    pub expert_file: ExpertFileLayout,   // 专家文件形态；专家探测也读它
    pub expert_tool_map: ExpertToolMap,  // 专家工具名映射表
    pub tools: ToolNames,
    pub hints: HintList,       // 按范围标记的提示清单
}

pub struct HookDefinition {
    pub install: HookInstall,   // 条目表、顶层键、分组形状、卸载后空键是否保留
    pub input: HookInput,       // 字段名表、worker 判定、必填字段表、工具调用形状
    pub envelope: HookEnvelope,
    pub worker_start: WorkerStartAssembly,
    pub session_params: SessionParamMerge,
}

impl Agent {
    pub const fn definition(self) -> &'static AgentDefinition { /* 查三条 const */ }
}
```

定义按事物分子结构，落点按「每应用 × 每范围」各一条显式布局，必选字段的类型不是 `Option`。`AgentDefinition` 不派生 `Copy`，`definition()` 返回 `&'static AgentDefinition`，与 `forge-infra::tiers` 的 `&'static` 用法一致；格式枚举携带的规则结构体只含 `&'static` 字段，本身可 `Copy`。

## 3. 一个应用一条数据

```rust
// 示意
pub const ANTIGRAVITY: AgentDefinition = AgentDefinition {
    identity: Identity { cli_name: "agy", session_prefix: "agy:" },
    install: InstallDefinition {
        user: Layout {
            mcp_file: Some(rel(".gemini/config/mcp_config.json")),
            agents_md: Some(rel(".gemini/config/AGENTS.md")),
            skill_dir: rel(".gemini/config/skills"),
            agents_dir: rel(".gemini/config/agents"),
            permissions: Some(rel(".gemini/antigravity-cli/settings.json")),
            hooks_file: rel(".gemini/config/hooks.json"),
        },
        project: Layout { /* … */ },
        mcp: McpConfig { format: McpFormat::JsonEntryWithEagerTools, duplicate: DuplicatePolicy::Overwrite },
        expert: ExpertFormat::Markdown(MARKDOWN_RULES),
        expert_file: ExpertFileLayout { extension: "md", nested_file: Some("agent.md") },
        hints: &[(Always, "提示：请在 Antigravity App 界面放行 forge 的 MCP 工具（App 侧权限不在本命令写入范围内）。"), /* … */],
    },
    hook: HookDefinition {
        install: HookInstall {
            shape: HooksShape::TopLevelKey("forge-studio"),
            entries: &[
                (event("PreToolUse"), Some("call_mcp_tool|mcp_forge_.*|invoke_subagent"), ENTRY_PRE_TOOL_USE),
                (event("SessionStart"), None, ENTRY_WORKER_START),
                (event("Stop"), None, ENTRY_STOP),
            ],
        },
        input: HookInput {
            session_id: "conversationId",
            root_session_id: Some("rootConversationId"),
            agent_type: "TypeName",
            worker: WorkerDetection::RootDiffersFromConversation,
            required: &[],
        },
        envelope: HookEnvelope::Decision,
        worker_start: WorkerStartAssembly::Plain,
        session_params: SessionParamMerge::ReplaceInput,
    },    // …
};
```


Codex 与之只差几项：`session_prefix: "codex:"`、`expert: Toml(TOML_RULES)`、`mcp` 用 TOML 格式且重复条目覆写、`worker: AgentIdPresent`、`required` 四张表非空、`tool_call: Flat`、`worker_start: Merged`、`session_params: IntoInput`、`envelope: HookSpecific`、卸载后保留空 `hooks` 对象、项目级多两条提示。

## 4. 解释器的四个用法

```rust
// 示意 —— install 编排：按 MCP 配置格式分派
let d = agent.definition();
let layout = d.install.layout(scope).resolve(home_root, project_root);
match d.install.mcp.format {
    McpFormat::Registry => registry::install(runner, &exe, claude)?,
    McpFormat::JsonEntry => mcpjson::install(&layout.mcp_file, plain_entry(&exe), …)?,
    McpFormat::JsonEntryWithEagerTools => mcpjson::install(&layout.mcp_file, eager_tools_entry(&exe), …)?,
    McpFormat::Toml => mcptoml::install(&layout.mcp_file, &exe, …)?,
}
for (event, matcher, entry) in d.hook.install.entries {
    hooks::write(&layout.hooks_file, d.hook.install.shape, event, matcher, command(&exe, entry, d.identity.cli_name))?;
}
for hint in hints_for(d, scope) {
    emit(true, hint);
}
```

```rust
// 示意 —— hook 归一：按字段名表取值，按判定策略识别 worker
let raw = str_field(object, d.hook.input.session_id);
let session_id = raw.map(|s| format!("{}{s}", d.session_prefix));
let is_worker = match d.hook.input.worker {
    WorkerDetection::AgentIdPresent => str_field(object, "agent_id").is_some(),
    WorkerDetection::RootDiffersFromConversation => { /* 按 root_session_id 字段名取值比较 */ }
};
for field in required_for(d, entry) {
    // 缺即 NormalizeError::MissingField
}
```

```rust
// 示意 —— hook 渲染：模板挂在信封格式上，应用只给填充值
let envelope = envelope::render(d, entry, &outcome);   // 按 d.hook.envelope 的格式臂分派
```

```rust
// 示意 —— 专家探测：遍历定义比前缀，按格式定文件名
let agent = Agent::from_session_prefix(session_id)?;
let dir = d.install.layout(scope).agents_dir.resolve(root);
let file = expert_file(d, dir, expert);   // Markdown: <name>/agent.md；Toml: <name>.toml
```

## 5. TOML 这类格式差异的处理

格式差异分三层，只有第三层是代码：

| 层 | 归属 | 例 |
|---|---|---|
| 选哪个格式 | 定义里的枚举值 | `expert: ExpertFormat::Toml(TOML_RULES)` |
| 格式内的可变点 | 随枚举值走的数据 | `readonly_sandbox_mode: "read-only"`、`marker: "# forge-studio:expert"` |
| 格式的读写 | 按枚举臂分派的函数 | `render_toml`、`mcptoml` 的 `toml_edit` 保格式读写 |

```rust
// 示意
pub struct TomlRules {
    pub readonly_sandbox_mode: &'static str,
    pub marker: &'static str,
    pub strip_trailing_marker: &'static str,
}

pub fn render_expert(definition: &AgentDefinition, canonical: &str) -> Result<String, RenderError> {
    let (fields, body) = parse_expert_frontmatter(canonical)?;
    match definition.expert {
        ExpertFormat::Markdown(rules) => render_markdown(&fields, body, rules),
        ExpertFormat::Toml(rules) => render_toml(&fields, body, rules),
    }
}
```

不用字符串模板拼 TOML：

- MCP 配置要在用户已有的 `config.toml` 上保格式只改一个表，`toml_edit` 做得到，模板做不到无损。
- 专家 TOML 有条件字段（只读专家才写 `sandbox_mode`），模板里塞条件等于用数据写程序。

## 6. 成本边界

- **同格式的第四个应用**：加一条 `const`、`Agent` 一个变体、forge-cli `AgentArg` 一个变体、守卫规则的字面量清单。不碰任何解释器。前提是 spec 第 2 节的差异全集都已数据化；漏一处，第四个应用就得改那一处的解释器。
- **新格式的应用**（如 YAML）：对应格式枚举加一臂、写一族读写函数；编译器强制补全所有 `match`。
- **新信封形状的应用**：`HookEnvelope` 加一臂、补模板族。

## 后记

本文按验收时的边界写就，正本不改写。会话身份边界已由 session-identity-boundary 调整：agent 定义的身份只剩 `cli_name`（`crates/forge-agents/src/definition.rs` 的 `Identity`），不再含 `session_prefix`；会话前缀表移至 forge-dispatch 的 `session_identity`（`executor_of` / `executor_label` / `qualify`，`crates/forge-dispatch/src/session_identity.rs`）；forge-mcp 不再保留 `ProbeHost` 与 `from_session_prefix`/`agent_index`，专家探针经 `ExpertProbe` trait 由装配层注入（生产实现在 `crates/forge-cli/src/expert_probe.rs`）。正文相关陈述以当前代码为准。
