# Pi 接入与一体化 Extension 调度集成 — 架构设计

> 对应 Spec：`.forge/specs/pi-integration/spec.md`
> 基线约定：`.forge/docs/architecture.md`

## 1. 总体架构与跨模块边界

```mermaid
flowchart TB
    subgraph PiHost["Pi 运行时（主会话 / Worker 子进程）"]
        PiMain["Pi 主会话"]
        ExtMain["extensions/forge.ts（主会话态）"]
        PiWorker["Pi Worker 子进程（pi --mode json -p）"]
        ExtWorker["extensions/forge.ts（Worker 态）"]
    end

    subgraph ForgeCLI["forge-cli（二进制入口）"]
        CliInstall["forge install / uninstall --agent pi"]
        CliHook["forge hook &lt;entry&gt; --agent pi"]
        CliMcp["forge mcp（stdio）"]
        Probe["HostAgentDirProbe（pi: 前缀）"]
    end

    subgraph Kernels["领域内核"]
        Agents["forge-agents（单源定义与安装解释器）"]
        Dispatch["forge-dispatch（session_identity + hooks）"]
        Mcp["forge-mcp（协议适配）"]
    end

    subgraph StudioUI["forge-ui（桌面端）"]
        Catalog["catalog::AGENT_PICKER_ORDER"]
        McpPage["mcp_page::format_label"]
    end

    PiMain --> ExtMain
    ExtMain -->|"pre-tool-use / stop / worker-start / worker-stop"| CliHook
    ExtMain -->|"forge_subagent: spawn pi + env 透传"| PiWorker
    PiWorker --> ExtWorker
    ExtWorker -->|"pre-tool-use（session_id=FORGE_ROOT_SESSION_ID）"| CliHook
    PiMain -->|"MCP direct（42 工具）"| CliMcp
    PiWorker -->|"MCP direct（内核白名单裁决）"| CliMcp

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
- **单源原则不变**：Pi 的全部静态契约收敛在 `crates/forge-agents/src/agents/pi.rs` 的纯数据 `const PI: AgentDefinition`；解释器层只按格式/行为枚举（`McpFormat`、`HooksShape`、`ToolCallShape`、`HookEnvelope`、`WorkerStartAssembly`）分臂，不出现 `Agent::Pi` 业务分支。
- **调度内核零改动**：`forge-dispatch/src/hooks.rs` 通过 `ToolCallShape::Flat { dispatch_tools: &["forge_subagent"] }` 直接复用 `DispatchTool::Claude` 路径，仅在 `forge-dispatch/src/session_identity.rs` 新增 `Agent::Pi`（`pi:` 前缀）。
- **薄壳 Extension 原则**：`assets/hooks/pi-forge.ts` 不直连 SQLite 数据库，全部状态机裁决、简报覆写与槽位管理经 `forge hook <entry> --agent pi` 进入 Rust 内核。

### 跨 Spec 规则冲突核对

- 核查项目全部未完成 Spec（`list_specs`）：当前仅 `forge-first-pass-hardening [awaiting_acceptance]` 处于未完结态，其范围限于 ast-grep 随包落位、Triage `expand-scope`、内置技能/专家通用化与 `fixDensity` 结算流水，与 `pi-integration` 无规则交集，**零冲突**。

---

## 2. `forge-agents` 核心类型与脚本型 Hook 底座

### 2.1 新增与扩展类型签名

```rust
// crates/forge-agents/src/definition.rs
pub enum Agent {
    ClaudeCode,
    Antigravity,
    Codex,
    Pi,
}
pub const AGENTS: [Agent; 4] = [
    Agent::ClaudeCode,
    Agent::Antigravity,
    Agent::Codex,
    Agent::Pi,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HooksShape {
    HooksKey,
    TopLevelKey(&'static str),
    ManagedScript {
        marker: &'static str,
        template: &'static str,
    },
}
```

```rust
// crates/forge-agents/src/format.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpFormat {
    Registry,
    JsonEntry,
    JsonEntryWithEagerTools,
    JsonEntryWithDirectExposure,
    Toml,
}
```

```rust
// crates/forge-agents/src/assets.rs
pub const PI_EXTENSION: &str = include_str!("../../../assets/hooks/pi-forge.ts");
```

### 2.2 `HooksShape::ManagedScript` 生命周期与设计取舍

- **托管标记与顶部配置头**：
  - 由 `marker` 派生起止定界行：`/* {marker}:begin`（必须在文件第 1 行）与 `{marker}:end */`，中间为严格 JSON 对象 `{ "exe": "<abs_path>", "hooks": { "<entry_key>": <bool>, ... } }`。
  - `assets/hooks/pi-forge.ts` 模板正本自身包含占位配置头（`"exe": ""`、4 项开关为 `false`）；安装与更新时由 `hooks_config` 剥离模板头并拼接新配置头与模板正文，确保版本升级自动同步最新脚本正文。
- **Fail-closed 校验矩阵**：

| 文件状态 | `validate` | `installed_entries` | `install` / `install_entry` | `uninstall` / `uninstall_entry` |
|---|---|---|---|---|
| 不存在 | `Ok(())` | `Ok([])` | 新建文件，返回 `Written` | 不建文件，返回 `Absent` |
| 存在但无托管标记 | `Err(InvalidData)` | `Err(InvalidData)` | **拒绝覆写**，`Err(InvalidData)` | **拒绝删除**，`Err(InvalidData)` |
| 标记不成对 / JSON 损坏 / 缺 `exe` 或 `hooks` 字段 / 非布尔值 | `Err(InvalidData)` | `Err(InvalidData)` | 零写入，`Err(InvalidData)` | 零写入，`Err(InvalidData)` |
| 合法受管文件 | `Ok(())` | 返回值为 `true` 的 `HookEntry` 列表 | 更新 `exe`、目标开关与正文，原子写入 | `uninstall` 直接删文件；`uninstall_entry` 置 `false`，全 `false` 时删文件 |

- **原子写入临时文件名**：
  - `hooks_config::write_atomic` 对落点文件使用**同目录点前缀隐藏临时文件**：`.{file_name}.tmp-{pid}`（如 `.forge.ts.tmp-12345`），写入后同文件系统 `fs::rename` 原子替换，失败时删除临时文件。
  - **取舍理由**：既满足同目录原子 rename，又因不以 `.ts` 结尾且带 `.` 前缀，避免 Pi 扫描 `extensions/*.ts` 时误加载半截临时文件。
- **读面与预览**：
  - `hooks_config::external_entries` 遇到 `HooksShape::ManagedScript` 直接返回 `Ok(Vec::new())`，避免按 JSON 解析 `.ts` 文件报错；`views::external_hooks` 自动返回空列表。
  - `hooks_config::entry_preview` 遇到 `HooksShape::ManagedScript` 返回单条配置头 JSON 片段（含 `exe` 与该条 `hooks.<key>: true`），供桌面端 Hooks 页展示。
  - `views::hook_view` 在 `installed_entries` 报错时自动折叠为 `ViewStatus::Unavailable(reason)`，无需新增视图分支。
- **未来 OpenCode Plugin 复用路径**：
  - 只需新增 `assets/hooks/opencode-forge.ts` 与 `agents/opencode.rs`（配置 `HooksShape::ManagedScript { marker: "forge-studio:managed-hook", template: crate::assets::OPENCODE_PLUGIN }` 及对应 `hooks_file` 落点），`hooks_config`、`views` 与 `install` 解释器零改动复用。

### 2.3 `McpFormat::JsonEntryWithDirectExposure` 边界

- **写径**（`crates/forge-agents/src/install/mcpjson.rs`）：
  - 新增 `direct_exposure_entry(exe: &Path) -> Value`，产出 `{ "command": "<exe>", "args": ["mcp"], "exposure": "direct" }`（不写 `env.FORGE_HOME`）。
  - 复用 `mcpjson::install` 与 `DuplicatePolicy::Overwrite`：仅覆盖 `mcpServers.forge` 键，**保留同文件内其余第三方 `mcpServers.*` 条目与全部顶层键**。
  - 卸载复用 `mcpjson::uninstall`：仅移除 `mcpServers.forge`，保留第三方条目。
- **读径**（`crates/forge-agents/src/install/mcp_read.rs`）：
  - `mcp_registered`、`external_mcps` 复用 `mcpjson::read_servers` 支路；
  - `entry_text_of` 输出 `mcpjson::entry_text(&mcpjson::direct_exposure_entry(exe))`。
- **UI 文案**（`crates/forge-ui/src/mcp_page.rs`）：
  - `format_label` 新增 `McpFormat::JsonEntryWithDirectExposure => "JSON 条目（直连暴露）"`。

### 2.4 `PI: AgentDefinition` 关键配置映射

| 维度 | 配置值 |
|---|---|
| `identity` | `cli_name: "pi"`，`display_name: "Pi"` |
| `user` Layout | `mcp_file: Some(".pi/agent/mcp.json")`（`JsonEntryWithDirectExposure` + `Overwrite`），`agents_md: Some(".pi/agent/AGENTS.md")`，`skill_dir: ".pi/agent/skills"`，`agents_dir: ".pi/agent/agents"`，`hooks_file: ".pi/agent/extensions/forge.ts"` |
| `project` Layout | `mcp_file: Some(".pi/mcp.json")`（`JsonEntryWithDirectExposure` + `Overwrite`），`agents_md: None`，`skill_dir: ".pi/skills"`，`agents_dir: ".pi/agents"`，`hooks_file: ".pi/extensions/forge.ts"` |
| `expert` | `ExpertFormat::Markdown(MarkdownRules { tools_inline: true, extra_fields: &[] })`，`ExpertFileLayout { extension: "md", nested_file: None }` |
| `expert_tool_map` | `read→["read"]`、`grep→["grep"]`、`glob→["find","ls"]`、`edit→["edit"]`、`write→["write"]`、`pwsh→["bash"]`、`todo_write/job_*→[]`、Forge MCP 工具→`mcp__forge__<tool>` |
| `tools` | `mcp_prefix: "mcp__forge__"`，`ask: "AskUserQuestion"`，`dispatch: "forge_subagent"` |
| `hook.install` | `HooksShape::ManagedScript { marker: "forge-studio:managed-hook", template: crate::assets::PI_EXTENSION }`，挂载全部 4 条入口 |
| `hook.input` | `session_id: "session_id"`，`root_session_id: None`，`agent_type: None`，`worker: AgentIdPresent`，`required: &[...]`，`tool_call: ToolCallShape::Flat { dispatch_tools: &["forge_subagent"] }` |
| `hook.envelope` | `HookEnvelope::HookSpecific(EnvelopeFill { pre_tool_use_event: "PreToolUse", worker_start_event: "SubagentStart" })` |
| `hook.worker_start` / `session_params` | `WorkerStartAssembly::Plain` / `SessionParamMerge::IntoInput` |

### 2.5 诊断去硬编码与单源守卫更新

- `crates/forge-agents/src/normalize.rs`：
  - `NormalizeError::MissingField` 增补 `agent: &'static str`（由 `definition.identity.display_name` 填入），`Display` 改为 `"{agent} {} 缺少必填字段：{field}"`，消除硬编码 `"Codex"`，同时保持 Codex 既有报错文案完全兼容。
- `crates/forge-agents/src/lib.rs`：
  - `interpreter_sources_are_app_variant_free` 单测由子串 `contains` 升级为**标识符词边界匹配**（前后字符均非 `[A-Za-z0-9_]`），变体集更新为 `["ClaudeCode", "Antigravity", "Codex", "Pi"]`，避免误报 `Pipe` / `Pid` 等标识符。
- `lints/rules/forge-agent-single-source.yml`（及 rule-tests）：
  - 规则 b（目录片段）：纳入 `\.pi(?![a-zA-Z0-9_])`；
  - 规则 d/e（`Agent::` 匹配臂与等值比较）：纳入 `Pi`；
  - 规则 `forge-agent-single-source-prefix-literal`：纳入 `pi:`（受 `\b` 词边界保护，不误报 `api:`）；
  - 规则 `forge-agent-single-source-enum-redefine`：纳入 `Pi`。

---

## 3. 调度身份、CLI 装配与专家探测边界

- **`forge-dispatch/src/session_identity.rs`**：
  - `Agent` 新增 `Pi` 变体：`name() = "pi"`、`cli_name() = "pi"`、`prefix() = "pi:"`；
  - `PREFIXES` 扩充为 4 项，`qualify` / `executor_of` / `executor_label` 往返一致。
- **`forge-cli/src/install/args.rs`**：
  - `AgentArg` 新增 `Pi`（clap 值 `pi`），`From<AgentArg> for forge_agents::Agent` 映射到 `Agent::Pi`。
- **`forge-cli/src/hook/mod.rs`**：
  - `executor_of(AgentArg::Pi)` 映射到 `forge_dispatch::session_identity::Agent::Pi`；
  - 其余 `pre-tool-use` / `worker-start` / `worker-stop` / `stop` 路径全部通过 `AgentDefinition` 解释器自动承载，零 Pi 专有分支。
- **`forge-cli/src/expert_probe.rs`**：
  - `HostAgentDirProbe` 通过 `executor_of("pi:...") → SessionAgent::Pi → cli_name("pi") → AGENTS` 自动解析 `.pi/agents/`（项目级）与 `~/.pi/agent/agents/`（用户级），无需新增硬编码路径；补齐单测覆盖 `SessionAgent::Pi`。
- **`forge-ui/src/catalog.rs`**：
  - `AGENT_PICKER_ORDER` 纳入 `Agent::Pi`。

---

## 4. 一体化 Extension 调度与会话透传时序

```mermaid
sequenceDiagram
    autonumber
    participant Main as Pi 主会话
    participant ExtM as forge.ts (主会话)
    participant Hook as forge hook --agent pi
    participant Worker as Pi Worker (pi --mode json -p)
    participant ExtW as forge.ts (Worker 态)
    participant MCP as forge mcp

    Main->>ExtM: tool_call("forge_subagent", {subagent_type, prompt, ...})
    ExtM->>Hook: pre-tool-use (session_id=rootSid, tool_name="forge_subagent")
    Hook-->>ExtM: updatedInput (改写后的完整任务简报)
    ExtM->>ExtM: 原地覆写 event.input

    Main->>ExtM: forge_subagent.execute(params, signal, onUpdate, ctx)
    ExtM->>ExtM: 查专家 .md (Project 优先, User 兜底), 剥离 frontmatter
    ExtM->>Hook: worker-start (session_id=rootSid, agent_id=aid, agent_type)
    Hook-->>ExtM: additionalContext (worker-core.md)
    ExtM->>Worker: spawn("pi", ["--mode","json","-p","--session-dir",dir,"--tools",builtins,"--append-system-prompt",expertFile,"--append-system-prompt",coreFile,...]) + env(FORGE_AGENT_ID, FORGE_AGENT_TYPE, FORGE_ROOT_SESSION_ID)

    loop Worker 执行与流式进度
        Worker->>ExtW: tool_call("mcp__forge__*", input)
        ExtW->>Hook: pre-tool-use (session_id=FORGE_ROOT_SESSION_ID, agent_id, agent_type)
        Hook-->>ExtW: allow + updatedInput (注入 pi:rootSid/cwd/agent_id) 或 deny
        ExtW->>MCP: 调用 MCP 工具
        Worker-->>ExtM: JSONL 事件 (session/turn_start/tool_execution_start/message_end)
        ExtM-->>Main: onUpdate({content, details})
    end

    Worker-->>ExtM: 进程退出 (或 signal 触发 SIGTERM -> SIGKILL)
    ExtM->>Hook: finally: worker-stop (session_id=rootSid, agent_id=aid)
    ExtM->>ExtM: finally: 清理临时目录
    ExtM-->>Main: 返回最终文本 + details.session_id (或结构化错误诊断)

    Main->>ExtM: agent_before_settle
    ExtM->>Hook: stop (session_id=rootSid, cwd)
    alt 返回 decision=block
        ExtM-->>Main: { entries: [...event.entries, custom_message], continue: true }
    else 返回空 (Pass)
        ExtM-->>Main: undefined (放行退出)
    end
```

### 关键架构不变量

- **零外部运行时依赖**：`assets/hooks/pi-forge.ts` 仅引入 Node 内置模块（`node:fs`、`node:os`、`node:path`、`node:crypto`、`node:child_process`），对 Pi SDK 仅用 `import type`，`forge_subagent.parameters` 采用标准 JSON Schema 字面量对象，确保真实 Pi 与 `bun test` 均无需额外依赖即可直接加载。
- **Worker 身份双隔离**：
  - 进程隔离：通过环境变量 `FORGE_AGENT_ID` 判定 Worker 态；Worker 态不注册 `forge_subagent`、不触发 `agent_before_settle` 主会话拦截，防止嵌套派发与误拦截。
  - 会话归属：`FORGE_ROOT_SESSION_ID` 作为 Worker 调 `pre-tool-use` 时的唯一 `session_id` 来源，确保内核把 Worker 的 MCP 调用归账到主会话容器（`pi:<root_session_id>`）。
- **工具权限单点裁决**：`--tools` 仅透传专家 frontmatter 中的 Pi 内置工具子集（`read`/`grep`/`find`/`ls`/`edit`/`write`/`bash`），不传 `mcp__*`；MCP 工具权限由内核 `pre-tool-use` 按专家正本白名单统一 fail-closed 裁决。
- **会话落点隔离**：`--session-dir` 固定落在 `${PI_CODING_AGENT_DIR:-~/.pi/agent}/sessions/forge-subagents`，绝不写入项目工作区，避免污染 git 状态。

---

## 5. 改动文件清单与模块归属

| 模块 | 文件 | 职责 |
|---|---|---|
| `forge-agents` | `src/agents/pi.rs`（新增）、`src/agents/mod.rs` | `PI: AgentDefinition` 单源定义 |
| `forge-agents` | `src/definition.rs`、`src/format.rs`、`src/assets.rs`、`src/lib.rs`、`src/layout.rs` | `Agent::Pi`、`HooksShape::ManagedScript`、`McpFormat::JsonEntryWithDirectExposure`、`PI_EXTENSION`、词边界守卫单测 |
| `forge-agents` | `src/normalize.rs` | 缺字段诊断去硬编码 `"Codex"` |
| `forge-agents` | `src/install/{mcpjson,mcp_read,mod}.rs` | `direct_exposure_entry` 读写与外部 MCP 解析 |
| `forge-agents` | `src/hooks_config.rs`、`src/views.rs` | `ManagedScript` 读写/校验/单条启停/全关清理/隐藏临时文件原子写/`external_entries`/`entry_preview` |
| `forge-dispatch` | `src/session_identity.rs` | `Agent::Pi` 与 `pi:` 前缀 |
| `forge-cli` | `src/install/args.rs`、`src/hook/mod.rs`、`src/expert_probe.rs` | `AgentArg::Pi`、hook 装配、专家探针测试 |
| `assets` | `assets/hooks/pi-forge.ts`（新增）、`assets/hooks/pi-forge.test.ts`（新增） | 一体化 Pi Extension 与快层协议集成测试 |
| `forge-ui` | `src/catalog.rs`、`src/mcp_page.rs`、`tests/` | `AGENT_PICKER_ORDER`、`format_label` 与 2 个 UI 走查场景 |
| `lints` | `lints/rules/forge-agent-single-source.yml`、`lints/rule-tests/forge-agent-single-source-test.yml` | 同步纳入 `Pi` / `pi:` / `\.pi` |
| `docs` | `.forge/docs/pi.md`（新增） | Pi 安装、项目信任、Extension 与 `forge_subagent` 使用文档 |
