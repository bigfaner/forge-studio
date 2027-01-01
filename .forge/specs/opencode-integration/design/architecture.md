# OpenCode v2 接入与原生优先 Plugin 调度集成 — 架构设计

> 对应 Spec：`.forge/specs/opencode-integration/spec.md`
> 基线约定：`.forge/docs/architecture.md`
> 真机 Spike 依据：`.forge/spikes/opencode-integration/findings.md`

## 1. 总体架构与跨模块边界

```mermaid
flowchart TB
    subgraph OpenCodeHost["OpenCode v2 运行时（主会话 / 原生 Subagent）"]
        OCMain["OpenCode 主会话"]
        Plugin["plugins/forge.ts（极简原生优先薄壳）"]
        OCWorker["OpenCode 原生 Subagent（子会话 parentID!=null）"]
    end

    subgraph ForgeCLI["forge-cli（二进制入口）"]
        CliInstall["forge install / uninstall --agent opencode"]
        CliHook["forge hook &lt;entry&gt; --agent opencode"]
        CliMcp["forge mcp（stdio）"]
        Probe["HostAgentDirProbe（opencode: 前缀）"]
    end

    subgraph Kernels["领域内核"]
        Agents["forge-agents（单源定义、JSONC 读写与渲染解释器）"]
        Dispatch["forge-dispatch（session_identity + hooks）"]
        Mcp["forge-mcp（协议适配）"]
    end

    subgraph StudioUI["forge-ui（桌面端）"]
        Catalog["catalog::AGENT_PICKER_ORDER（第 5 位）"]
        McpPage["mcp_page::format_label"]
    end

    OCMain -->|"execute.before (forge_* / subagent)"| Plugin
    OCMain -->|"execute.after (subagent)"| Plugin
    OCMain -->|"ctx.event.subscribe (session.execution.succeeded)"| Plugin
    OCWorker -->|"execute.before (forge_*，附 parentID/agent)"| Plugin
    Plugin -->|"pre-tool-use / worker-start / worker-stop / stop"| CliHook
    Plugin -->|"ctx.session.prompt (拉回续跑)"| OCMain
    OCMain -->|"MCP local (42 工具 / JS Codemode)"| CliMcp
    OCWorker -->|"MCP local (内核白名单裁决)"| CliMcp

    CliInstall --> Agents
    CliHook --> Agents
    CliHook --> Dispatch
    CliHook --> Probe
    CliMcp --> Mcp
    CliMcp --> Probe
    StudioUI --> Agents
```

### 分层与依赖守卫

- **零新增 crate，零新增跨 crate 依赖边**：沿用 `.forge/docs/architecture.md` 既有依赖拓扑（`forge-cli → forge-agents / forge-dispatch / forge-mcp`、`forge-ui → forge-agents`）。
- **单源原则不变**：OpenCode 全部静态契约收敛于 `crates/forge-agents/src/agents/opencode.rs` 的纯数据 `const OPENCODE: AgentDefinition`；解释器层只按格式/行为枚举（`McpFormat`、`HooksShape`、`ExpertFormat`、`ToolCallShape`、`HookEnvelope`、`WorkerStartAssembly`）分臂，不出现 `Agent::OpenCode` 业务分支。
- **脚本型 Hook 与调度内核零改动复用**：
  - `HooksShape::ManagedScript`（`hooks_config.rs`）零改动复用，直接承载 `plugins/forge.ts` 的受管配置头读写、4 条单开关、fail-closed 校验、全关删文件、隐藏临时文件原子写、`external_hooks` 空列表与 `entry_preview` 预览；
  - `forge-dispatch/src/hooks.rs` 零改动复用，经 `ToolCallShape::Flat { dispatch_tools: &["subagent"] }` 走既有的 `DispatchTool::Claude` 路径，仅在 `forge-dispatch/src/session_identity.rs` 新增 `Agent::OpenCode`（`opencode:` 前缀）。
- **极简原生优先薄壳**：`assets/hooks/opencode-forge.ts` 零外部运行时依赖，不自建子代理工具、不手起子进程、不直连 SQLite，全部裁决与槽位记账经 `forge hook <entry> --agent opencode` 进入 Rust 内核。

### 跨 Spec 规则冲突核对

- 经 `list_specs` 核查全部未完结 Spec：
  1. `pi-integration [in_progress]`：本 Spec 直接复用其落地的 `HooksShape::ManagedScript` 底座；`MarkdownRules` 新增 `readonly_deny_actions` 字段时同步为 `pi.rs` 补齐 `&[]`，`lints` 与 `AGENT_PICKER_ORDER` 在 `Pi` 后追加 `OpenCode`。规则完全兼容，**零冲突**。
  2. `forge-first-pass-hardening [awaiting_acceptance]`：范围限于 ast-grep 随包落位、Triage `expand-scope`、内置技能/专家通用化与 `fixDensity` 结算流水，与本 Spec 无规则交集，**零冲突**。

---

## 2. `forge-agents` 核心扩展与边界设计

### 2.1 新增与扩展类型签名

```rust
// crates/forge-agents/src/definition.rs
pub enum Agent {
    ClaudeCode,
    Antigravity,
    Codex,
    Pi,
    OpenCode,
}
pub const AGENTS: [Agent; 5] = [
    Agent::ClaudeCode,
    Agent::Antigravity,
    Agent::Codex,
    Agent::Pi,
    Agent::OpenCode,
];
```

```rust
// crates/forge-agents/src/format.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkdownRules {
    pub tools_inline: bool,
    pub extra_fields: &'static [(&'static str, &'static str)],
    pub readonly_deny_actions: &'static [&'static str],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpFormat {
    Registry,
    JsonEntry,
    JsonEntryWithEagerTools,
    JsonEntryWithDirectExposure,
    OpenCodeJson,
    Toml,
}
```

```rust
// crates/forge-agents/src/assets.rs
pub(crate) const OPENCODE_PLUGIN: &str = include_str!("../../../assets/hooks/opencode-forge.ts");
```

- **`MarkdownRules` 全仓影响映射**（经 `ast-grep` 核实）：
  - 构造点：`claude_code.rs`、`antigravity.rs`、`pi.rs` 均补 `readonly_deny_actions: &[]`；新增 `opencode.rs` 设 `readonly_deny_actions: &["edit", "write", "patch", "shell"]`。
  - 解构点：仅 `definition.rs` 单测 `format_enums_carry_app_neutral_arms`（补 `readonly_deny_actions: _`）。

### 2.2 `McpFormat::OpenCodeJson` 读写、`.jsonc` 优先解析与 JSONC 剥离

#### 读写同源路径解析

```rust
// crates/forge-agents/src/install/mcpjson.rs
pub(crate) fn resolve_opencode_path(default_file: &Path) -> PathBuf {
    let jsonc = default_file.with_extension("jsonc");
    if jsonc.exists() {
        jsonc
    } else {
        default_file.to_path_buf()
    }
}
```

- **同源约束**：`install::resolve_paths`（或 `register_mcp`）、`mcp_read::file_face`（统一服务 `mcp_registration`、`mcp_registered`、`external_mcps`）均调用同一个 `mcpjson::resolve_opencode_path`；当同目录已存在 `opencode.jsonc` 时，安装、卸载、状态读取、外部 MCP 扫描与 UI 落点展示全部指向该 `.jsonc` 文件，否则指向默认 `opencode.json`。

#### 状态机式 JSONC 注释与尾逗号剥离算法

```mermaid
stateDiagram-v2
    [*] --> Normal
    Normal --> InString : '"'
    Normal --> LineComment : '//'
    Normal --> BlockComment : '/*'
    InString --> InStringEscape : '\'
    InStringEscape --> InString : any char
    InString --> Normal : '"'
    LineComment --> Normal : '\n' (preserve '\n')
    BlockComment --> Normal : '*/'
    BlockComment --> Error : EOF (unterminated)
```

- **阶段 1（`strip_jsonc_comments`）**：
  - 按字节/UTF-8 字符遍历，严格区分 `Normal`、`InString`、`InStringEscape`、`LineComment`、`BlockComment` 五态；
  - `InString` / `InStringEscape` 内原样保留全部字符（包括 `https://...` 里的 `//`、`/*` 与转义引号 `\"`、`\\`）；
  - `LineComment` 跳过至 `\n` 并保留 `\n`（保行号便于诊断）；
  - `BlockComment` 跳过至 `*/`（内部 `\n` 可保留）；若 EOF 仍处于 `BlockComment`，直接返回 `io::ErrorKind::InvalidData`（fail-closed，拒绝静默截断）。
- **阶段 2（`strip_trailing_commas`）**：
  - 在注释已剥离的文本上以同构字符串感知状态机扫描：仅在 `Normal` 态遇到 `,` 时向前跳过空白字符，若下一个非空白字符为 `}` 或 `]` 则丢弃该 `,`，否则保留；字符串内的 `,}` / `,]` 原样保留。
- **取舍说明**：读入兼容 JSONC（支持手写注释与尾逗号），写回采用 `serde_json::to_string_pretty(&root) + "\n"` 经 `write_atomic` 就地覆盖（不保留手写注释，在安装提示与 `.forge/docs/opencode.md` 中明示），避免引入有损或高复杂度的 CST 编辑器。

#### 写径结构与覆盖策略（`mcpjson.rs`）

- 写入条目 `opencode_entry(exe: &Path) -> Value`：
  ```json
  {
    "type": "local",
    "command": ["<exe>", "mcp"]
  }
  ```
- 顶层容器键为 `"mcp"`（非 `"mcpServers"`），服务键为 `SERVICE = "forge"`；不写入 `environment.FORGE_HOME`。
- `read_opencode_servers(file)`：文件不存在或全空白返回空对象与空 Map；非空时先经 `strip_jsonc` 再 `serde_json::from_str`；顶层非 Object 或 `mcp` 非 Object（`Null`/缺失除外）一律返回 `InvalidData` 零写入。
- `install_opencode(default_file, exe, policy)`：
  - `DuplicatePolicy::Overwrite`（OpenCode 默认）：覆写 `mcp.forge`，完整保留顶层 `provider` 等其余键与 `mcp.*` 第三方条目；
  - `DuplicatePolicy::Skip`（支持 `duplicate_override`）：当 `mcp.forge` 已存在时，校验 `command` 数组是否为 `[exe, "mcp"]` 及 `environment.FORGE_HOME` 是否残留——命中旧残留时仅清理 `environment.FORGE_HOME`（若 `environment` 变空则删键）返回 `Outcome::EnvCleaned`，否则返回 `Outcome::Skipped`。
- `uninstall_opencode(default_file)`：仅移除 `mcp.forge`，保留其余配置与第三方条目；文件不存在或无 `forge` 键时零写入返回 `Outcome::Absent`。

#### 读面判别规则（`mcp_read.rs`）

- `entry_text_of`：`McpFormat::OpenCodeJson => mcpjson::entry_text(&mcpjson::opencode_entry(exe))`。
- `opencode_entry_fields(entry: &Value) -> McpRegisteredEntry`：
  - `command`：取 `entry["command"]` 数组第 0 项字符串（`arr.first().and_then(Value::as_str)`）；
  - `forge_home`：取 `entry["environment"]["FORGE_HOME"]` 字符串。
- **状态判别矩阵**：
  - 文件不存在或无 `mcp.forge` → `McpRegistered::Absent`；
  - JSON/JSONC 损坏、未闭合块注释、顶层非对象或 `mcp` 非对象 → `McpRegistered::Invalid(reason)`；
  - `mcp.forge` 存在且 `command[0] == exe` 且（无 `environment.FORGE_HOME` 或等于当前 `forge_home`）→ `McpRegistered::Registered(entry)`；
  - `mcp.forge` 存在但 `command[0] != exe`（含 `command` 缺失/非数组）或 `environment.FORGE_HOME` 失配 → `McpRegistered::Stale(entry)`。
- **`external_mcps` 解析（`external_mcp_from_opencode`）**：
  - `transport`：`entry["type"]` 字符串（如 `"local"` / `"remote"`）；
  - `command`：`entry["command"][0]` 字符串；
  - `args`：`entry["command"][1..]` 字符串数组；
  - `url`：`entry["url"]` 字符串；
  - `env`：`entry["environment"]` 对象的字符串键值对。
- **UI 文案**（`crates/forge-ui/src/mcp_page.rs`）：`format_label` 新增 `McpFormat::OpenCodeJson => "OpenCode JSON"`。

### 2.3 只读专家 `permissions` 双向渲染与解析（`render.rs`）

- **正向渲染（`render_frontmatter_fields`）**：
  - OpenCode 的 `expert_tool_map.entries` 为空，`render_expert_tools` 返回 `Ok(None)`（不输出 `tools:` 行）；
  - `extra_fields` 输出 `mode: subagent`；
  - 当 `!rules.readonly_deny_actions.is_empty() && is_readonly_expert(&fields.tools)` 时，追加 YAML 列表块：
    ```yaml
    permissions:
      - action: edit
        resource: "*"
        effect: deny
      - action: write
        resource: "*"
        effect: deny
      - action: patch
        resource: "*"
        effect: deny
      - action: shell
        resource: "*"
        effect: deny
    ```
  - 可写专家（正本 `tools` 含 `write`/`edit`/`pwsh` 任一）不输出 `permissions:` 块。
- **逆向解析（`normalize_markdown_expert`）**：
  - 解析 frontmatter 时跟踪顶层键 `current_key`，遇到缩进行（`line.starts_with(char::is_whitespace)`）时不覆盖 `current_key`：
    - `current_key == Some("tools")` 且以 `- ` 开头：沿用既有反向工具映射；
    - `current_key == Some("permissions")`：去掉可选 `- ` 前缀后解析 `k: v`，若 `k == "effect"` 且去引号后的 `v == "deny"`，标记 `has_deny_effect = true`，其余子项安全跳过（绝不误报 `MalformedFrontmatter`）；
    - 其他块级字段的缩进子行安全跳过。
  - 若解析完成后 `tools` 为空，且（frontmatter 含 `permissions:` 块，或当前 `MarkdownRules.readonly_deny_actions` 非空）：
    - `has_deny_effect == true` → 推导只读工具集 `["read", "grep", "glob"]`；
    - `has_deny_effect == false` → 推导可写工具集 `["read", "grep", "glob", "edit", "write", "pwsh"]`（与 `normalize_toml_expert` 完全同口径）。

### 2.4 `OPENCODE: AgentDefinition` 关键配置映射

| 维度 | 配置值 |
|---|---|
| `identity` | `cli_name: "opencode"`，`display_name: "OpenCode"` |
| `user` Layout | `mcp_file: Some(".config/opencode/opencode.json")`（`OpenCodeJson` + `Overwrite`），`agents_md: Some(".config/opencode/AGENTS.md")`，`skill_dir: ".config/opencode/skills"`，`agents_dir: ".config/opencode/agents"`，`hooks_file: ".config/opencode/plugins/forge.ts"` |
| `project` Layout | `mcp_file: Some(".opencode/opencode.json")`（`OpenCodeJson` + `Overwrite`），`agents_md: None`，`skill_dir: ".opencode/skills"`，`agents_dir: ".opencode/agents"`，`hooks_file: ".opencode/plugins/forge.ts"` |
| `expert` | `ExpertFormat::Markdown(MarkdownRules { tools_inline: false, extra_fields: &[("mode", "subagent")], readonly_deny_actions: &["edit", "write", "patch", "shell"] })`，`ExpertFileLayout { extension: "md", nested_file: None }` |
| `expert_tool_map` | `ExpertToolMap { entries: &[] }`（靠原生 `permissions` 隔离写操作，MCP 白名单由内核 `pre-tool-use` 裁决） |
| `tools` | `mcp_prefix: "forge_"`，`ask: "question"`，`dispatch: "subagent"` |
| `hook.install` | `HooksShape::ManagedScript { marker: "forge-studio:managed-hook", template: crate::assets::OPENCODE_PLUGIN }`，挂载全部 4 条入口 |
| `hook.input` | `session_id: "session_id"`，`root_session_id: None`，`agent_type: None`，`worker: AgentIdPresent`，`required: &[...]`，`tool_call: ToolCallShape::Flat { dispatch_tools: &["subagent"] }` |
| `hook.envelope` | `HookEnvelope::HookSpecific(EnvelopeFill { pre_tool_use_event: "PreToolUse", worker_start_event: "SubagentStart" })` |
| `hook.worker_start` / `session_params` | `WorkerStartAssembly::Plain` / `SessionParamMerge::IntoInput` |

### 2.5 源码守卫与 `lints` 同步

- `crates/forge-agents/src/lib.rs`：`interpreter_sources_are_app_variant_free` 词边界变体清单追加 `"OpenCode"`。
- `lints/rules/forge-agent-single-source.yml`（及 `lints/rule-tests/forge-agent-single-source-test.yml`）：
  - 规则 b（目录片段）：纳入 `\.opencode\b`；
  - 规则 d/e（`Agent::` 匹配臂与等值比较）：纳入 `OpenCode`；
  - `forge-agent-single-source-prefix-literal`：纳入 `opencode:`；
  - `forge-agent-single-source-enum-redefine`：纳入 `OpenCode`。

---

## 3. 调度身份、CLI 装配与 UI 边界

- **`forge-dispatch/src/session_identity.rs`**：`Agent` 新增 `OpenCode`（`name() = "opencode"`、`cli_name() = "opencode"`、`prefix() = "opencode:"`），`PREFIXES` 扩为 5 项。
- **`forge-cli/src/install/args.rs`**：`AgentArg` 新增 `OpenCode`（`#[value(name = "opencode")]`），`From<AgentArg> for Agent` 映射到 `Agent::OpenCode`。
- **`forge-cli/src/hook/mod.rs`**：`executor_of(AgentArg::OpenCode)` 映射到 `forge_dispatch::session_identity::Agent::OpenCode`；其余 4 条 Hook 入口完全走 `AgentDefinition` 解释器，零 OpenCode 专有分支。
- **`forge-cli/src/expert_probe.rs`**：`HostAgentDirProbe` 经 `executor_of("opencode:...") → cli_name("opencode") → AGENTS` 自动探测 `.opencode/agents/` 与 `~/.config/opencode/agents/`，无需改动实现逻辑，补齐单测覆盖。
- **`forge-ui/src/catalog.rs`**：`AGENT_PICKER_ORDER` 末尾追加 `Agent::OpenCode`（第 5 位）；`agent_picker_options` 自动展示 `~/.config/opencode`。

---

## 4. 极简原生优先 OpenCode v2 Plugin 调度时序

```mermaid
sequenceDiagram
    autonumber
    participant Main as OpenCode 主会话
    participant Plugin as plugins/forge.ts
    participant Hook as forge hook --agent opencode
    participant Worker as OpenCode 原生 Subagent
    participant MCP as forge mcp

    Main->>Plugin: execute.before("subagent", id=callID, {agent, prompt})
    Plugin->>Plugin: ctx.session.get(sessionID) -> meta(parentID=null, location.directory)
    Plugin->>Hook: pre-tool-use (tool_name="subagent", tool_input={..., subagent_type: agent})
    alt 返回 deny
        Hook-->>Plugin: permissionDecision="deny", reason
        Plugin-->>Main: throw Error(reason)（跳过 worker-start，不登记 callID）
    else 返回 allow + updatedInput
        Hook-->>Plugin: updatedInput.prompt（完整任务简报）
        Plugin->>Plugin: 仅回写 input.input.prompt（绝不写入 subagent_type）
        Plugin->>Hook: worker-start (session_id=rootSid, agent_id=callID, agent_type=agent)
        Hook-->>Plugin: additionalContext (worker-core.md)
        Plugin->>Plugin: startedWorkers.set(callID, meta) + 前置拼接 additionalContext 到 prompt
    end

    Main->>Worker: 原生派发 Subagent（子会话 parentID=rootSid, agent=expert）
    loop 子会话工具调用
        Worker->>Plugin: execute.before("forge_submit_task", input)
        Plugin->>Plugin: ctx.session.get(childSid) -> parentID=rootSid, agent=expert
        Plugin->>Hook: pre-tool-use (session_id=rootSid, agent_id=childSid, agent_type=expert, tool_name="mcp__forge__submit_task")
        Hook-->>Plugin: allow + updatedInput（注入 opencode:rootSid/cwd/agent_id）或 deny
        Plugin->>Plugin: 原地写回 input.input（或 deny 抛错）
        Worker->>MCP: 调用 forge_submit_task
    end

    Worker-->>Main: Subagent 返回
    Main->>Plugin: execute.after("subagent", id=callID)
    Plugin->>Plugin: 取出并删除 startedWorkers.get(callID)
    Plugin->>Hook: worker-stop (session_id=rootSid, agent_id=callID)
    alt 首次返回 decision="block"（未调 submit_task 退出）
        Plugin->>Hook: 立即二次调 worker-stop（完成 exited_without_submit 落账）
    end

    Note over Main,Plugin: setup() 后台非阻塞消费 for await (ev of ctx.event.subscribe({}))
    Main-->>Plugin: ev.type === "session.execution.succeeded"
    Plugin->>Plugin: ctx.session.get(sessionID) 过滤 !meta?.parentID（仅主会话）
    Plugin->>Hook: stop (session_id=rootSid, cwd)
    alt 返回 decision="block"
        Plugin->>Main: await ctx.session.prompt({ sessionID, text: reason })
    end
```

### 关键架构不变量

- **字段映射零泄漏**：原生 `subagent` 仅在发往 `pre-tool-use` 的临时副本上附加 `subagent_type: input.input.agent`，收到 `updatedInput` 时**只回写 `updatedInput.prompt`**，确保 `subagent_type` 永不进入 OpenCode 原生 `subagent` 校验面。
- **拒绝即短路**：`pre-tool-use` 返回 `deny` 时立即抛错，不调用 `worker-start`、不写入 `startedWorkers`，从而 `execute.after` 不会误触发 `worker-stop`。
- **`callID` 精确配对与二次落账**：`startedWorkers` 以 `callID`（`input.id`）为键存储 `{ sessionId, cwd, agentType }`，支持多并发 `subagent` 互不串台；`execute.after` 若首次 `worker-stop` 收到 `decision: "block"`，因原生 `subagent` 工具已返回无法提醒子会话，立即二次调用 `worker-stop` 触发内核落账 `AttemptWorkerStopped { exited_without_submit: true }`，彻底杜绝槽位悬空。
- **非阻塞事件订阅**：`setup()` 中通过 `void consumeEvents(ctx, config)` 启动后台异步循环，不 `await` 阻塞插件加载；单条事件处理独立 `try/catch`，防止单次异常终止订阅。

---

## 5. 改动文件清单与模块归属

| 模块 | 文件 | 职责 |
|---|---|---|
| `forge-agents` | `src/agents/opencode.rs`（新增）、`src/agents/{mod,claude_code,antigravity,pi}.rs` | `OPENCODE: AgentDefinition` 单源定义；补齐 `MarkdownRules.readonly_deny_actions` |
| `forge-agents` | `src/{assets,definition,format,layout,lib,render}.rs` | `Agent::OpenCode`、`McpFormat::OpenCodeJson`、`OPENCODE_PLUGIN`、`MarkdownRules` 与双向 `permissions`、词边界守卫 |
| `forge-agents` | `src/install/{mcpjson,mcp_read,mod}.rs` | `.jsonc` 优先路径解析、JSONC 剥离状态机、`OpenCodeJson` 读写与外部 MCP 解析 |
| `forge-dispatch` | `src/session_identity.rs` | `Agent::OpenCode` 与 `opencode:` 前缀 |
| `forge-cli` | `src/install/args.rs`、`src/hook/mod.rs`、`src/expert_probe.rs` | `AgentArg::OpenCode`、hook 装配、专家探针测试 |
| `assets` | `assets/hooks/opencode-forge.ts`（新增）、`assets/hooks/opencode-forge.test.ts`（新增） | 极简原生优先 OpenCode v2 Plugin 与 `bun test` 快层协议集成测试 |
| `forge-ui` | `src/catalog.rs`、`src/mcp_page.rs`、`tests/visual/scenarios/{integration,hooks,mod}.rs` | `AGENT_PICKER_ORDER`、`format_label` 与 2 个 UI 走查场景 |
| `lints` | `lints/rules/forge-agent-single-source.yml`、`lints/rule-tests/forge-agent-single-source-test.yml` | 同步纳入 `OpenCode` / `opencode:` / `\.opencode`（含 `enum-redefine`） |
| `docs` | `.forge/docs/opencode.md`（新增） | OpenCode v2.7.0+ 安装、`opencode.json(c)` 兼容与原生 `subagent` 调度文档 |
