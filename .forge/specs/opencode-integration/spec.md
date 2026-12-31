# OpenCode v2 接入与原生优先 Plugin 调度集成

## 1. 用户旅程

```mermaid
flowchart LR
    User(["开发者"])
    OCMain(["OpenCode 主会话"])
    OCWorker(["OpenCode 原生 Subagent"])

    subgraph Forge["Forge Studio（CLI + 桌面端 + 内核）"]
        UC1["一键安装 / 卸载 OpenCode 集成<br/>(User ~/.config/opencode & Project .opencode)"]
        UC2["单条启停 4 项 Hook<br/>(集成页双列 + Hooks/MCP 只读页)"]
        UC3["execute.before 拦截与注参<br/>(forge_* MCP / subagent)"]
        UC4["原生 Subagent 槽位闭环<br/>(execute.before 注入 + execute.after 注销)"]
        UC5["主会话收口裁决<br/>(session.execution.succeeded → session.prompt)"]
    end

    User --> UC1
    User --> UC2
    OCMain --> UC3
    OCMain --> UC4
    OCMain --> UC5
    UC4 --> OCWorker
    OCWorker --> UC3
```

- **根本需求**：将 OpenCode（`opencode v2.7.0+` v2 架构）纳入 Forge Studio 受管 Agent 体系，与 Claude Code、Antigravity、Codex、Pi 并列，复用 `HooksShape::ManagedScript` 脚本型 Hook 底座与 OpenCode 原生能力，打通双作用域安装/卸载、桌面端管理与完整任务调度闭环。
- **意图推断与原生优先边界**：调度机制落地尽量借力 OpenCode 原生能力（原生 `subagent` 工具、原生父子会话树 `ctx.session.get` 的 `parentID`/`agent`/`location.directory`、原生 `agents/*.md` + `permissions`、原生 `ctx.tool.hook` 与 `ctx.event.subscribe` + `ctx.session.prompt`），`plugins/forge.ts` 保持极简薄壳，不自建子代理工具、不手起子进程；仅支持 OpenCode v2 架构，不兼容已淘汰的 v1 插件格式。

## 2. 方案

### 2.1 落点布局与协议适配

- **身份与前缀**：`forge_agents::Agent::OpenCode`（`cli_name = "opencode"`、`display_name = "OpenCode"`）；`forge_dispatch::session_identity::Agent::OpenCode`（会话前缀 `opencode:`）。
- **双作用域 Layout**：
  - User：`~/.config/opencode/opencode.json`（若同目录已存在 `opencode.jsonc` 则优先就地读写）、`~/.config/opencode/AGENTS.md`、`~/.config/opencode/skills`、`~/.config/opencode/agents`、`~/.config/opencode/plugins/forge.ts`。
  - Project：`.opencode/opencode.json`（同上优先兼容既有 `.opencode/opencode.jsonc`）、无 `agents_md`（OpenCode 自动沿目录树读 `AGENTS.md`）、`.opencode/skills`、`.opencode/agents`、`.opencode/plugins/forge.ts`。
- **MCP 格式（`McpFormat::OpenCodeJson`）**：
  - 写入顶层 `"mcp": { "forge": { "type": "local", "command": ["<exe>", "mcp"] } }`（不写 `environment.FORGE_HOME`），`DuplicatePolicy::Overwrite` 覆盖自身（兼容 `DuplicatePolicy::Skip` 判定）并保留同文件内 `provider` 与第三方 `mcp.*`；
  - 读写面共用 `.jsonc` 优先路径解析（同目录存在 `opencode.jsonc` 时 `.jsonc` 优先于 `.json`）；读取时剥离 `//`、`/* */` 注释与尾逗号（不误切字符串字面量内的 `https://...`），写回以标准格式化 JSON 覆盖（文档明示写回不保留手写注释）；
  - `mcp_read.rs` 为 `OpenCodeJson` 提供独立的数组 `command`（`command[0]` 为命令、`command[1..]` 为 args）与 `environment` 读面解析，确保 `Registered`/`Stale`/`Absent`/`Invalid` 与 `external_mcps` 判别准确；
  - `forge-ui/src/mcp_page.rs::format_label` 同步补齐 `"OpenCode JSON"`（或等价清晰中文文案）。
- **Expert 格式与只读硬隔离（已真机 `opencode debug agents` 核销）**：
  - 扩展 `MarkdownRules` 增加只读拒绝动作清单（同步补齐 `claude_code.rs`/`antigravity.rs`/`pi.rs` 构造点）；OpenCode `expert_tool_map` 置空（类 Codex 靠权限块，不输出 `tools:`），`extra_fields: &[("mode", "subagent")]`；
  - 只读专家自动写入经 `opencode v2.7.0` 真机核销的 YAML 列表块：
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
  - 同步扩展 `render.rs::normalize_markdown_expert` 识别 `permissions` 块并按是否含 `effect: deny` 推导只读/可写默认工具集，避免导入外部 OpenCode 专家时误报 `MalformedFrontmatter`；MCP 白名单统一由内核 `pre-tool-use` 裁决。
- **脚本型 Hook 零改动复用**：
  - 直接复用 `HooksShape::ManagedScript` 管理 `plugins/forge.ts` 顶部受管 JSON 配置头、4 条独立开关、fail-closed 校验、全关删除文件、隐藏临时文件原子写、`external_hooks` 返回空列表与 `entry_preview` 预览。
- **调度内核零改动复用**：
  - `HookInput.tool_call` 使用 `ToolCallShape::Flat { dispatch_tools: &["subagent"] }`，经插件将原生 `subagent` 的 `agent` 字段映射为 `subagent_type`、将 `forge_<tool>` 映射为 `mcp__forge__<tool>`，直接复用 `forge-dispatch` 既有的 `DispatchTool::Claude` 路径与 `HookEnvelope::HookSpecific`。

### 2.2 极简 OpenCode v2 Plugin（`assets/hooks/opencode-forge.ts`）

- **薄壳原则**：零外部运行时依赖（仅 Node 内置模块），导出 `{ id: "forge", setup: async (ctx) => ... }`；所有状态机裁决、简报合成、槽位登记/注销均经 `forge hook <entry> --agent opencode` 进入 Rust 内核；正式代码零测试开关。
- **`ctx.tool.hook("execute.before")`**：
  - 启用 `pre-tool-use` 时拦截 `forge_*`（含 JS Codemode）与原生 `subagent`；通过 `await ctx.session.get({ sessionID })` 读 `parentID`、`agent`、`location.directory`——子会话（`parentID` 存在）将 `parentID` 作为 `session_id` 并附 `agent_id = sessionID`、`agent_type = meta.agent`；
  - 收到 `deny` 裁决时立即抛错阻断调用并将原因透传给模型，**不得继续调用 `worker-start`**；
  - 收到 `updatedInput` 时：普通 `forge_*` 工具将 `updatedInput` 原地合并写回 `input.input`；原生 `subagent` **仅回写 `updatedInput.prompt`**（绝不把临时映射字段 `subagent_type` 泄漏进原生 `subagent` 入参）；
  - 当工具为原生 `subagent` 且未被 `deny` 且 `worker-start` 开启时，以工具调用 `callID`（`input.id`）作为 `agent_id` 调用 `forge hook worker-start --agent opencode`，记录该 `callID` 已启动，并将返回的 `additionalContext`（`worker-core.md`）前置拼接至 `input.input.prompt`。
- **`ctx.tool.hook("execute.after")`**：
  - 当工具为原生 `subagent`、该 `callID` 曾成功启动且 `worker-stop` 开启时，使用同一 `callID` 调用 `forge hook worker-stop --agent opencode`；若内核首次返回 `decision: "block"`（子代理未调 `submit_task` 即退出），因原生 `subagent` 工具已返回无法提醒子会话，插件立即二次调用 `worker-stop` 完成 `AttemptWorkerStopped { exited_without_submit: true }` 落账，彻底杜绝槽位悬空。
- **`ctx.event.subscribe({})`（`Stop` 门禁）**：
  - 在 `setup()` 内以后台非阻塞方式消费 `for await (const ev of ctx.event.subscribe({}))`，监听 `ev.type === "session.execution.succeeded"`，经 `ctx.session.get({ sessionID })` 过滤仅主会话（`!meta?.parentID`）且 `stop` 开启时调 `forge hook stop --agent opencode`；收到 `block` 裁决时调用 `await ctx.session.prompt({ sessionID, text: reason })` 拉回主会话继续执行。

## 3. 改动范围

### 3.1 改动文件清单

- **新增**：
  - `crates/forge-agents/src/agents/opencode.rs`
  - `assets/hooks/opencode-forge.ts`
  - `assets/hooks/opencode-forge.test.ts`（`bun test` 快层协议集成测试，进程外 fake `forge` 桩 + 模拟可控 `ctx`）
  - `crates/forge-cli/tests/hook_opencode.rs`
  - `crates/forge-cli/tests/install_opencode.rs`
  - `.forge/docs/opencode.md`
- **修改**：
  - `crates/forge-agents/src/agents/{mod.rs,claude_code.rs,antigravity.rs,pi.rs}`
  - `crates/forge-agents/src/{assets.rs,definition.rs,format.rs,layout.rs,lib.rs,render.rs}`
  - `crates/forge-agents/src/install/{mcpjson.rs,mcp_read.rs,mod.rs}`
  - `crates/forge-agents/tests/{envelope_matrix.rs,hooks_config_read.rs,install_run.rs,mcp_read.rs,views.rs}`
  - `crates/forge-dispatch/src/session_identity.rs`
  - `crates/forge-cli/src/{install/args.rs,hook/mod.rs,expert_probe.rs}`
  - `crates/forge-cli/tests/{install_golden.rs,install_hooks.rs,install_skill_backup.rs}`
  - `crates/forge-ui/src/{catalog.rs,mcp_page.rs}`
  - `crates/forge-ui/tests/visual/scenarios/{integration.rs,hooks.rs,mod.rs}`
  - `lints/rules/forge-agent-single-source.yml` 与 `lints/rule-tests/forge-agent-single-source-test.yml`（受保护文件，已获用户明确授权同步纳入 `OpenCode` / `opencode:` / `\.opencode` 及 `enum-redefine` 子规则）

### 3.2 复用核销、官方核销与真机取证结论

- **复用核销**：`HooksShape::ManagedScript`（`hooks_config.rs`）与 `forge-dispatch/src/hooks.rs` 零改动复用；UI 集成页与能力页经 `AGENTS` 与 `HookView` 自动承载 OpenCode，UI 侧仅更新 `catalog.rs`（`AGENT_PICKER_ORDER` 第 5 位及单测）与 `mcp_page.rs`（`format_label`）。
- **官方核销与真机 Spike 结论**（基于本机 `opencode v2.7.0`，详见 `.forge/spikes/opencode-integration/findings.md`）：
  - 顶层 `mcp.forge` 直连 42 个 forge 工具；
  - `plugins/*.ts` 对象导出 `{ id, setup }` 自动扫描加载；
  - Codemode 下 `ctx.tool.hook("execute.before")` 仍拦截 `forge_*` 与 `subagent` 且原地改写 `input.input` 生效；
  - 子代理内部调用 MCP 同样触发 `execute.before`，`ctx.session.get` 返回 `parentID` 与 `agent`；
  - `opencode debug agents` 实测 `permissions: [{ action: edit|write|patch|shell, resource: "*", effect: deny }]` 被原生解析生效；
  - `for await (const ev of ctx.event.subscribe({}))` 捕获 `session.execution.succeeded` 后调 `ctx.session.prompt({ sessionID, text })` 实测成功拉起下一轮。
- **测试分层与真机取证方式**：
  - **快层协议集成**（`internal-api`）：`bun test assets/hooks/opencode-forge.test.ts` + 进程外 fake `forge` 桩 + 可控异步队列模拟 `ctx`，覆盖 G2.2–G2.6（含 4 开关负向、`forge_*`/`subagent` 字段映射与零泄漏、`deny` 不调 `worker-start`/`worker-stop`、`worker-stop` 二次落账、异步 `session.execution.succeeded` 过滤与拉回）；
  - **慢层真机 E2E**（`public-api`）：同时隔离 `HOME`、`XDG_CONFIG_HOME="$ISO_HOME/.config"`、`XDG_DATA_HOME`、`XDG_CACHE_HOME`、`FORGE_HOME` 且使用 `opencode --standalone`（隔离目录内只读注入 provider 凭据，不触碰真实配置），在隔离 `FORGE_HOME` 预置 active loop + pending task，以 `forge.db` 真实事件（`attempt.worker_started`、`attempt.worker_stopped`、`stop` 续跑记录）及正向 `execute.before` 触发作为可红断言；
  - **UI 走查**（`ui`）：`--profile walkthrough` / `--release` 聚焦 2 个精准走查场景（集成页 OpenCode 双作用域 + Hooks 页 OpenCode 单条启停与 `plugins/forge.ts` 同步/全关删除），首尾调用 `clear_opencode_dirs()` 防污染并附落盘文件内容断言。

## 4. 交付档位

`["function", "internal-api", "public-api", "ui", "docs"]`

证据欠账仅对 `ui` 与 `public-api` 两档开放；按共识裁决，本次三层验收全齐，UI 与 OpenCode 真机均当场取证，不默认登记欠账。

## 5. Goals 与 AC 全集

### Goal 1：Agent 内核、OpenCode MCP（JSONC 兼容）与只读专家渲染扩展（`forge-agents` + `forge-dispatch` + `lints`）
1. `forge_agents::Agent` 与 `AGENTS` 新增 `OpenCode` 变体（`cli_name = "opencode"`、`display_name = "OpenCode"`），其 `user`（`.config/opencode/`）与 `project`（`.opencode/`）双作用域 `Layout` 与官方路径一致（`function`）
2. `McpFormat` 新增 `OpenCodeJson` 变体，写入顶层 `mcp.forge`（`type: "local"`、`command: ["<exe>", "mcp"]`，不写 `environment.FORGE_HOME`），覆盖自身同时保留同文件内 `provider` 与第三方 `mcp.*`，且 `mcp_read` 正确解析数组 `command`/`environment` 区分 `Registered`/`Stale`/`Absent`/`Invalid` 与 `external_mcps`（`internal-api`）
3. `McpFormat::OpenCodeJson` 读写共用 `.jsonc` 优先路径解析（同目录存在 `opencode.jsonc` 时优先就地读写 `.jsonc`），剥离行/块注释与尾逗号时保留字符串字面量内的 `//` 与 `/*`（如 `https://...`），卸载移除 `mcp.forge` 时保留其他配置与第三方条目（`internal-api`）
4. `ExpertFormat::Markdown` 扩展支持只读专家权限规则，OpenCode 专家档案（`expert_tool_map` 置空）渲染为带 `mode: subagent` 的 Markdown + YAML frontmatter，只读专家自动写入 `permissions` 拒绝 `edit`/`write`/`patch`/`shell`，可写专家不写拒绝规则，且 `normalize_markdown_expert` 兼容解析 `permissions` 块推导只读/可写工具集（`function`）
5. OpenCode 复用 `HooksShape::ManagedScript` 落盘 `plugins/forge.ts`，支持 4 条 Hook 独立安装/卸载、全关删文件、fail-closed 校验、`external_hooks` 返回空列表与 `entry_preview` 预览（`internal-api`）
6. `forge_dispatch::session_identity::Agent` 新增 `OpenCode` 变体与 `opencode:` 前缀，`qualify` 与 `executor_of` 往返一致（`function`）
7. `forge-agents` 解释器源码守卫单测纳入 `"OpenCode"`，受保护文件 `lints/rules/forge-agent-single-source.yml`（含 `enum-redefine`）与对应 rule-tests 同步纳入 `OpenCode` / `opencode:` / `\.opencode` 并经 `ast-grep test` 通过（`function`）

### Goal 2：极简原生优先 OpenCode v2 Plugin（`assets/hooks/opencode-forge.ts`）
1. 内嵌模板 `assets/hooks/opencode-forge.ts` 导出 `{ id: "forge", setup: async (ctx) => ... }`（零外部运行时依赖），安装落盘后可被真实 `opencode v2.7.0+` 无报错加载、解析受管配置头并正向触发一次 `execute.before` 调用 `forge hook`（`public-api`）
2. `ctx.tool.hook("execute.before")` 在启用 `pre-tool-use` 时拦截 `forge_*` MCP 工具（映射为 `mcp__forge__*`，兼容 JS Codemode）与原生 `subagent`（`agent` 映射为 `subagent_type`）调用 `forge hook pre-tool-use --agent opencode`，子会话通过 `ctx.session.get({ sessionID })` 读 `parentID` 作为主会话 `session_id` 并附 `agent_id`/`agent_type`，普通工具将 `updatedInput` 原地写回 `input.input`，原生 `subagent` 仅回写 `updatedInput.prompt` 不泄漏 `subagent_type`（`internal-api`）
3. `ctx.tool.hook("execute.before")` 收到 `pre-tool-use` 返回 `deny` 裁决时立即抛错阻止调用并透传原因，且不调用 `worker-start`、不触发后续 `worker-stop`（`internal-api`）
4. 原生 `subagent` 的 `execute.before` 在未被 `deny` 且 `worker-start` 开启时，以 `callID` 作为 `agent_id` 调用 `forge hook worker-start --agent opencode`，并将返回的 `additionalContext`（`worker-core.md`）前置拼接至 `input.input.prompt`（`internal-api`）
5. 原生 `subagent` 的 `execute.after` 在该 `callID` 曾启动且 `worker-stop` 开启时，使用同一 `callID` 调用 `forge hook worker-stop --agent opencode` 释放槽位；若内核返回 `block`（未调 `submit_task` 退出）则立即二次调用 `worker-stop` 完成 `exited_without_submit` 落账（`internal-api`）
6. `ctx.event.subscribe({})` 在 `setup()` 内后台非阻塞监听 `session.execution.succeeded`，经 `ctx.session.get` 过滤仅主会话（`!meta?.parentID`）且 `stop` 开启时调用 `forge hook stop --agent opencode`，收到 `block` 裁决时调用 `ctx.session.prompt({ sessionID, text: reason })` 拉回主会话继续执行（`internal-api`）

### Goal 3：CLI、Forge Studio 桌面端接入、全隔离真机闭环与文档
1. `forge install --agent opencode --scope user` 与 `uninstall` 完整落盘并清理 `opencode.json(c)` 中的 `mcp.forge`、`AGENTS.md` 托管块、Skills、Experts、Plugin（`public-api`）
2. `forge install --agent opencode --scope project` 与 `uninstall` 完整落盘并清理 `.opencode/` 下的 `opencode.json(c)`、`skills`、`agents`、`plugins/forge.ts`（不写 `AGENTS.md`）（`public-api`）
3. `forge hook <pre-tool-use|worker-start|worker-stop|stop> --agent opencode` 正常归一输入、绑定 `opencode:` 前缀并复用 `DispatchTool::Claude` 完成派发简报覆写与槽位管理（`internal-api`）
4. `HostAgentDirProbe` 按 `opencode:` 前缀探测项目级 `.opencode/agents/` 与用户级 `~/.config/opencode/agents/` 下的专家档案（`function`）
5. Forge Studio 桌面端 `AGENT_PICKER_ORDER` 末尾追加 `Agent::OpenCode`（第 5 位）且 `mcp_page::format_label` 补齐 OpenCode JSON 文案，集成页 OpenCode 双作用域切换与 Hooks 页 OpenCode 单条启停（含 `clear_opencode_dirs()`、`plugins/forge.ts` 同步与全关物理删除落盘断言）2 个慢层 UI 走查场景通过并产出截图取证（`ui`）
6. 在同时隔离 `HOME`、`XDG_CONFIG_HOME="$ISO_HOME/.config"`、`XDG_DATA_HOME`、`XDG_CACHE_HOME`、`FORGE_HOME`（只读注入隔离 provider 凭据）且使用 `opencode --standalone` 的真机环境下，完成 `forge install --agent opencode` → MCP 42 工具直连 → 原生 `subagent` 派发与 `forge.db` 实录 `worker_started`/`worker_stopped` → `session.execution.succeeded` 触发 `stop` 拦截续跑的端到端验证（`public-api`）
7. 新增 `.forge/docs/opencode.md` 说明 OpenCode v2.7.0+ 安装、`opencode.json(c)` 兼容与写回行为、Plugin 钩子与原生 `subagent` 调度用法（`docs`）
