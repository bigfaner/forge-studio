# Pi 接入与一体化 Extension 调度集成

## 1. 用户旅程

```mermaid
flowchart LR
    User(["开发者"])
    PiMain(["Pi 主会话"])
    PiWorker(["Pi Worker 子进程"])

    subgraph Forge["Forge Studio（CLI + 桌面端 + 内核）"]
        UC1["一键安装 / 卸载 Pi 集成<br/>(User & Project 双作用域)"]
        UC2["单条启停 4 项 Hook<br/>(MCP/Skill/Expert/Hook 视图)"]
        UC3["PreToolUse 拦截与注参<br/>(mcp__forge__* / forge_subagent)"]
        UC4["Worker 派发与槽位闭环<br/>(worker-start / worker-stop)"]
        UC5["主会话收口裁决<br/>(agent_before_settle → stop)"]
    end

    User --> UC1
    User --> UC2
    PiMain --> UC3
    PiMain --> UC4
    PiMain --> UC5
    UC4 --> PiWorker
    PiWorker --> UC3
```

- **根本需求**：将 Pi（`@earendil-works/pi-coding-agent`）纳入 Forge Studio 受管 Agent 体系，与 Claude Code、Antigravity、Codex 并列，覆盖双作用域安装/卸载、桌面端能力管理与任务调度完整闭环（含通过自有白盒工具 `forge_subagent` 驱动 `pi -p` 子进程执行 worker 任务）。
- **意图推断与边界**：Pi 与后续计划接入的 OpenCode 均无声明式 `hooks.json`，需以 TypeScript 脚本落盘。本次在 `forge-agents` 中抽象宿主无关的「单文件自包含脚本型 Hook」机制，但**仅交付 Pi，不含 OpenCode 实现**。

## 2. 方案

### 2.1 术语固化

- **脚本型 Hook（Script Hook）**：无 `hooks.json` 的宿主使用的受管脚本文件（Pi 为 `extensions/forge.ts`），文件顶部嵌入托管标记与受管 JSON 配置头（`exe` 路径与 4 条 Hook 布尔开关），由 `forge-agents` 幂等读写与校验；`HooksShape::ManagedScript` 抽象供未来 OpenCode Plugin 直接复用。
- **`forge_subagent`**：Forge Pi Extension 在非 worker 会话中注册的白盒工具，入参为 `{ subagent_type, prompt, cwd?, resume_session_id? }`，底层以 `spawn("pi", ["--mode", "json", "-p", ...])` 启动隔离 worker 子进程。

### 2.2 落点布局与协议适配

- **身份与前缀**：`forge_agents::Agent::Pi`（`cli_name = "pi"`、`display_name = "Pi"`）；`forge_dispatch::session_identity::Agent::Pi`（会话前缀 `pi:`）。
- **双作用域 Layout**：
  - User：`~/.pi/agent/mcp.json`、`~/.pi/agent/AGENTS.md`、`~/.pi/agent/skills`、`~/.pi/agent/agents`、`~/.pi/agent/extensions/forge.ts`。
  - Project：`.pi/mcp.json`、无 `agents_md`（Pi 自动沿目录树读 `AGENTS.md`）、`.pi/skills`、`.pi/agents`、`.pi/extensions/forge.ts`。
- **MCP 格式**：新增 `McpFormat::JsonEntryWithDirectExposure`，写入 `mcpServers.forge` 时附带 `"exposure": "direct"`，策略为 `DuplicatePolicy::Overwrite`（保留第三方 MCP server）；`forge-ui/src/mcp_page.rs` 的 `format_label` 同步补齐文案分支。
- **Expert 格式**：复用 `ExpertFormat::Markdown(MarkdownRules { tools_inline: true, extra_fields: &[] })`，将内部工具映射至 Pi 内置工具（`read`/`grep`/`find`/`ls`/`edit`/`write`/`bash`）与 `mcp__forge__*`。
- **脚本型 Hook 读面与守卫**：
  - `hooks_config::external_entries` / `views::external_hooks` 遇到 `HooksShape::ManagedScript` 时返回空列表（不按 JSON 解析报错）；
  - `hooks_config::entry_preview` 为脚本型 Hook 输出单条开关预览口径；配置头 JSON 损坏或缺字段时 fail-closed 返回错误/`ViewStatus::Unavailable`；
  - `forge-agents/src/lib.rs` 单源守卫单测改用标识符词边界匹配并纳入 `"Pi"`；`forge-agents/src/normalize.rs` 缺字段文案去硬编码 `"Codex"`；同步更新受保护文件 `lints/rules/forge-agent-single-source.yml`（已获用户明确授权）纳入 `Pi` / `pi:` / `\.pi`。
- **Hook 契约与调度复用**：
  - `HookInput.tool_call` 使用 `ToolCallShape::Flat { dispatch_tools: &["forge_subagent"] }`，直接复用 `forge-dispatch` 既有的 `DispatchTool::Claude` 路径完成 `forge:task:` / `forge:triage:` 占位符校验与任务简报覆写；
  - `HookEnvelope` 复用 `HookEnvelope::HookSpecific`；`WorkerStartAssembly` 复用 `Plain`。

### 2.3 一体化 Forge Pi Extension（`assets/hooks/pi-forge.ts`）

- **薄壳原则**：所有状态机裁决、简报合成、槽位登记/注销均经 `forge hook <entry> --agent pi` 进入 Rust 内核，不在 TS 侧直连数据库，正式代码零测试开关（`forge` 路径通过配置头 `exe` 注入，子进程通过 `PATH` 寻址 `pi`）。
- **会话身份透传契约（钉死）**：
  - 主会话调 `forge hook pre-tool-use|stop --agent pi` 时，传 `session_id = ctx.sessionManager.getSessionId()`；
  - `forge_subagent` 调 `forge hook worker-start|worker-stop --agent pi` 时，传 `session_id = 主会话 session_id`、`agent_id = 本次生成的 FORGE_AGENT_ID`、`agent_type = subagent_type`；
  - 子进程通过环境变量接收 `FORGE_AGENT_ID`、`FORGE_AGENT_TYPE`、`FORGE_ROOT_SESSION_ID`；子进程内 `tool_call` 调 `forge hook pre-tool-use --agent pi` 时，传给 `forge hook` 的 `session_id` **必取 `FORGE_ROOT_SESSION_ID`**（而非子进程自身的 `getSessionId()`），同时传入 `agent_id = FORGE_AGENT_ID`、`agent_type = FORGE_AGENT_TYPE`。
- **`tool_call`**：启用 `pre-tool-use` 时拦截 `mcp__forge__*` 与 `forge_subagent`，调 `forge hook pre-tool-use --agent pi`；按返回的 `updatedInput` 原地修改 `event.input`，按 `deny` 返回 `{ block: true, reason }`。
- **`agent_before_settle`**：仅非 worker 会话且启用 `stop` 时调 `forge hook stop --agent pi`；收到 `block` 时返回 `{ entries: [custom_message], continue: true }` 退回继续执行。
- **`forge_subagent`（仅非 worker 会话注册）**：
  - 专家发现：Project 优先（`.pi/agents/<subagent_type>.md`）、User 兜底（优先 `$PI_CODING_AGENT_DIR/agents/<subagent_type>.md`，未设置时回退 `~/.pi/agent/agents/<subagent_type>.md`），剥离 YAML frontmatter 提取 `tools` 与 `model`。
  - 系统提示词：保留 Pi 默认系统提示词，通过两次 `--append-system-prompt <tmpFile>` 依次追加「专家档案正文」与 `worker-start`（仅当配置头 `worker-start` 开启时调用）返回的 `additionalContext`（`worker-core.md`）。
  - 第一条 User Prompt：直接使用已被 `pre-tool-use` 改写后的 `params.prompt`；超过跨平台长度阈值（16KB）时写入临时文件以 `@<tmpFile>` 传入。
  - 工具隔离与模型继承：`--tools` 仅透传专家 frontmatter 中的 **Pi 内置工具子集**（`read`/`grep`/`find`/`ls`/`edit`/`write`/`bash`），MCP 工具白名单统一交由内核 `pre-tool-use` 裁决；未指定 `model` 时从主会话上下文读取并显式透传 `--model` / `--thinking` 参数。
  - 流式进度与用量：解析子进程 `--mode json` 事件流，调用 `onUpdate` 产出包含轮次、最近工具名、累计 token 与 cost 的进度更新（展示于 Pi TUI，不改 Forge Studio UI）。
  - 会话持久化与续跑：通过 `--session-dir` 落在用户隔离目录（`${PI_CODING_AGENT_DIR:-~/.pi/agent}/sessions/forge-subagents`，不污染项目 git 工作区）并在结果返回 `session_id`；传入 `resume_session_id`（做字符集/UUID 校验防路径穿越）时经 `pi --session <id> -p` 续接同一 worker 上下文。
  - 兜底与清理：支持可选 `cwd` 作为 `spawn` 工作目录；父会话 `signal` 中止时在 Unix 下 `SIGTERM` → 宽限 `SIGKILL` 级联杀子进程（Windows 使用进程终止兜底）；`finally` 中在 `worker-stop` 开关开启时无条件调 `forge hook worker-stop --agent pi` 并清理临时文件；非零退出返回含退出码与 stderr 尾部的结构化诊断。

## 3. 改动范围

### 3.1 改动文件清单

- **新增**：
  - `crates/forge-agents/src/agents/pi.rs`
  - `assets/hooks/pi-forge.ts`
  - `assets/hooks/pi-forge.test.ts`（TS 快层协议集成测试，使用进程外 fake `forge` / fake `pi` 桩，`bun test` 运行）
  - `.forge/docs/pi.md`
  - `crates/forge-cli/tests/hook_pi.rs`
- **修改**：
  - `crates/forge-agents/src/agents/mod.rs`
  - `crates/forge-agents/src/definition.rs`
  - `crates/forge-agents/src/format.rs`
  - `crates/forge-agents/src/assets.rs`
  - `crates/forge-agents/src/lib.rs`
  - `crates/forge-agents/src/layout.rs`
  - `crates/forge-agents/src/normalize.rs`
  - `crates/forge-agents/src/install/mcpjson.rs`
  - `crates/forge-agents/src/install/mcp_read.rs`
  - `crates/forge-agents/src/install/mod.rs`
  - `crates/forge-agents/src/hooks_config.rs`
  - `crates/forge-agents/src/views.rs`
  - `crates/forge-agents/tests/{hooks_config_read,install_run,views}.rs`
  - `crates/forge-dispatch/src/session_identity.rs`
  - `crates/forge-cli/src/install/args.rs`
  - `crates/forge-cli/src/hook/mod.rs`
  - `crates/forge-cli/src/expert_probe.rs`
  - `crates/forge-ui/src/catalog.rs`
  - `crates/forge-ui/src/mcp_page.rs`
  - `crates/forge-ui/tests/`（增补集成页 Pi 双作用域 & Hooks 页 Pi 单条启停 2 个走查场景）
  - `lints/rules/forge-agent-single-source.yml` 与 `lints/rule-tests/forge-agent-single-source-test.yml`（受保护文件，已获用户明确授权同步纳入 `Pi` / `pi:` / `\.pi`）

### 3.2 复用核销、官方核销与真机取证结论

- **复用核销**：`forge-dispatch/src/hooks.rs` 零改动，经 `ToolCallShape::Flat` 直接复用 `DispatchTool::Claude`；UI 集成页与能力页经 `AGENTS` 与 `HookView` 自动承载 Pi，UI 侧仅需更新 `catalog.rs`（`AGENT_PICKER_ORDER`）与 `mcp_page.rs`（`format_label`）。
- **官方核销与真机 Spike 结论**（基于 `@earendil-works/pi-coding-agent` v1.12.0，详见 `.forge/spikes/pi-integration/findings.md`）：
  - `mcp.json` 配 `"exposure": "direct"` 可直连暴露全部 42 个 `mcp__forge__*` 工具；
  - `pi.on("tool_call")` 原地修改 `event.input` 真实到达 `forge mcp`；
  - `pi.on("agent_before_settle")` 返回 `{ entries: [custom_message], continue: true }` 可拦截主会话退出并续跑；
  - `spawn("pi", ["--mode", "json", "-p", "--no-session", ...])` 子进程正常加载同一 Extension、接收环境变量身份并调通 MCP；`--append-system-prompt` 支持多次传入；`onUpdate` 原生在 Pi TUI 刷新进度。
- **测试分层与真机取证方式**：
  - **快层协议集成**（`internal-api`）：使用 `bun test` + 进程外 fake `forge`（通过配置头 `exe` 注入）与 fake `pi`（通过测试隔离 `PATH` 注入），高确定性覆盖 G2.2–G2.13 全协议契约与故障态（含 `deny`、16KB `@<tmpFile>`、`onUpdate` 回调序列、忽略 `SIGTERM` 触发 `SIGKILL` + `finally` 清理、stderr 尾部诊断）；
  - **慢层真机 E2E**（`public-api`）：**同时隔离 `HOME`、`PI_CODING_AGENT_DIR`、`FORGE_HOME`**（零污染本机 `~/.pi/agent/` 与真实 `forge.db`），验证 `forge install --agent pi`、真实 `pi` 加载落盘 `forge.ts`（G2.1）及含真实 `--session-dir` + `resume_session_id` 续跑的完整端到端链路（G3.5）；
  - **UI 走查**（`ui`）：使用 `--profile walkthrough` 聚焦 2 个精准走查场景（集成页 Pi 双作用域切换 + Hooks 页 Pi 单条启停与 `forge.ts` 同步变化）并产出截图取证。

## 4. 交付档位

`["function", "internal-api", "public-api", "ui", "docs"]`

证据欠账仅对 `ui` 与 `public-api` 两档开放；按共识裁决，本次三层验收全齐，UI 与 Pi 真机均当场取证，不默认登记欠账。

## 5. Goals 与 AC 全集

### Goal 1：Agent 内核与脚本型 Hook 底座扩展（`forge-agents` + `forge-dispatch` + `lints`）
1. `forge_agents::Agent` 与 `AGENTS` 新增 `Pi` 变体（`cli_name = "pi"`、`display_name = "Pi"`），其 `user`（`.pi/agent/`）与 `project`（`.pi/`）双作用域 `Layout` 与官方路径一致（`function`）
2. `McpFormat` 新增支持写入 `"exposure": "direct"` 的 JSON 变体，安装 `forge` 条目按覆盖策略更新且保留同文件内其他第三方 MCP server（`internal-api`）
3. `HooksShape` 与 `hooks_config` 新增单文件自包含脚本型 Hook 形态（托管标记 + 顶部受管 JSON 配置头），支持 4 条 Hook 独立安装、单条卸载、状态读取与校验，配置头 JSON 损坏或缺字段时 fail-closed（`internal-api`）
4. `external_hooks` 遇到脚本型 Hook 返回空列表不报 JSON 解析错，且 `entry_preview` 输出脚本型 Hook 对应单条开关预览（`internal-api`）
5. 脚本型 Hook 安装与更新拒绝覆写不含托管标记的同名文件（`internal-api`）
6. 当 4 条 Hook 全部卸载时，脚本型 Hook 托管文件被清理移除（`internal-api`）
7. Pi 专家档案渲染为 Markdown + YAML frontmatter（`tools_inline: true`），工具映射表将内部工具名映射至 Pi 内置工具（`read`/`grep`/`find`/`ls`/`edit`/`write`/`bash`）与 `mcp__forge__*`（`function`）
8. `forge_dispatch::session_identity::Agent` 新增 `Pi` 变体与 `pi:` 前缀，`qualify` 与 `executor_of` 往返一致（`function`）
9. `forge-agents` 解释器源码守卫单测改用词边界匹配并纳入 `"Pi"`，`normalize.rs` 缺字段文案去硬编码 `"Codex"`，`lints/rules/forge-agent-single-source.yml` 同步纳入 `Pi` / `pi:` / `\.pi`（`function`）

### Goal 2：一体化 Forge Pi Extension 与 `forge_subagent` 白盒工具
1. 内嵌模板 `assets/hooks/pi-forge.ts` 安装落盘后可被真实 Pi 无外部依赖直接加载，并解析顶部受管配置头中的 `forge` 路径与 4 条 Hook 开关（`public-api`）
2. `pi.on("tool_call")` 在启用 `pre-tool-use` 时拦截 `mcp__forge__*` 与 `forge_subagent` 调用 `forge hook pre-tool-use --agent pi`（子进程态 `session_id` 必取 `FORGE_ROOT_SESSION_ID` 并附 `agent_id`/`agent_type`），并将 `updatedInput` 原地写回 `event.input`（`internal-api`）
3. `pi.on("tool_call")` 收到 `pre-tool-use` 返回 `deny` 裁决时返回 `{ block: true, reason }` 阻止调用（`internal-api`）
4. `pi.on("agent_before_settle")` 仅在非 worker 会话且启用 `stop` 时调用 `forge hook stop --agent pi`，收到 `block` 裁决时返回 `{ entries: [custom_message], continue: true }` 退回继续执行（`internal-api`）
5. 非 worker 会话注册工具 `forge_subagent`（入参 `subagent_type`、`prompt`、可选 `cwd`、`resume_session_id`），worker 子进程不注册 `forge_subagent`（`internal-api`）
6. `forge_subagent` 按 Project 优先（`.pi/agents/`）、User 兜底（优先 `$PI_CODING_AGENT_DIR/agents/`，回退 `~/.pi/agent/agents/`）读取专家 `.md` 档案，剥离 frontmatter 后将正文与 `worker-start`（开关开启时调用）返回的 `additionalContext` 通过 `--append-system-prompt` 注入子进程（`internal-api`）
7. `forge_subagent` 的 `--tools` 仅透传专家 frontmatter 中的 Pi 内置工具子集（MCP 白名单归内核裁决），未指定 `model` 时显式透传主会话当前 `--model` 与 `--thinking` 参数（`internal-api`）
8. `forge_subagent` 将超过 16KB 阈值的超长简报写入临时文件经 `@<tmpFile>` 传入子进程，并在 `cwd` 参数存在时作为 `spawn` 工作目录（`internal-api`）
9. `forge_subagent` 通过环境变量向子进程透传 `FORGE_AGENT_ID`、`FORGE_AGENT_TYPE`、`FORGE_ROOT_SESSION_ID`（`internal-api`）
10. `forge_subagent` 解析子进程 `--mode json` 事件流并调用 `onUpdate`，产出包含轮次、最近工具名、累计 token 与 cost 的结构化进度更新（`internal-api`）
11. `forge_subagent` 通过 `--session-dir` 落在用户隔离目录（`${PI_CODING_AGENT_DIR:-~/.pi/agent}/sessions/forge-subagents`）持久化子进程会话并返回 `session_id`，传入经字符集校验的 `resume_session_id` 时经 `pi --session <id> -p` 续接上下文（`internal-api`）
12. 子进程正常退出、异常退出或收到父会话 `signal` 中止（Unix `SIGTERM` → 宽限 `SIGKILL`，由忽略 `SIGTERM` 的 fake `pi` 桩验证）时，`finally` 在 `worker-stop` 开关开启时无条件调用 `forge hook worker-stop --agent pi` 释放槽位并清理临时文件（`internal-api`）
13. 子进程非零退出时，`forge_subagent` 返回包含退出码与 stderr 尾部的结构化诊断信息（`internal-api`）

### Goal 3：CLI、Forge Studio 桌面端接入、真机验证与文档
1. `forge install --agent pi --scope user` 与 `uninstall` 完整落盘并清理 MCP、`AGENTS.md` 托管块、Skills、Experts、Extension（`public-api`）
2. `forge install --agent pi --scope project` 与 `uninstall` 完整落盘并清理 `.pi/` 下的 MCP、Skills、Experts、Extension（不写 `AGENTS.md`），并输出 Pi 项目信任提示（`public-api`）
3. `forge hook <pre-tool-use|worker-start|worker-stop|stop> --agent pi` 正常归一输入、绑定 `pi:` 前缀并复用 `DispatchTool::Claude` 完成派发简报覆写与槽位管理（`internal-api`）
4. `HostAgentDirProbe` 按 `pi:` 前缀探测项目级 `.pi/agents/` 与用户级 `~/.pi/agent/agents/` 下的专家档案（`function`）
5. Forge Studio 桌面端 `AGENT_PICKER_ORDER` 纳入 `Agent::Pi` 且 `mcp_page::format_label` 补齐直连暴露文案，集成页 Pi 双作用域切换与 Hooks 页 Pi 单条启停（含 `forge.ts` 同步与全关清理）2 个慢层 UI 走查场景通过并产出截图取证（`ui`）
6. 在同时隔离 `HOME`、`PI_CODING_AGENT_DIR`、`FORGE_HOME` 的真机环境下，完成 `forge install --agent pi` → MCP 直连 → `forge_subagent` 派发与 `worker-start`/`worker-stop` → `stop` 拦截 → 真实 `resume_session_id` 续跑的端到端验证（`public-api`）
7. 新增 `.forge/docs/pi.md` 说明 Pi 安装、项目信任、Extension 与 `forge_subagent` 用法（`docs`）
