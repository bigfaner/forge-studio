# OpenCode v2 集成对外 API 与工具契约

> 对应 Spec：`.forge/specs/opencode-integration/spec.md`
> 配套架构：`.forge/specs/opencode-integration/design/architecture.md`

---

## 1. CLI 对外用法契约

### 1.1 `forge install --agent opencode` 与 `forge uninstall --agent opencode`

```bash
# 用户级安装 / 卸载（默认 --scope user）
forge install --agent opencode
forge install --agent opencode --scope user
forge uninstall --agent opencode --scope user

# 项目级安装 / 卸载（作用于当前工作目录）
forge install --agent opencode --scope project
forge uninstall --agent opencode --scope project
```

- **合法参数**：
  - `--agent`：`claude` | `agy` | `codex` | `pi` | `opencode`（其余值由 clap 拒绝，退出码 `2`）。
  - `--scope`：`user`（默认）| `project`。
- **落点清单**：

| 能力项 | `--scope user`（相对 `$HOME` / `%USERPROFILE%`） | `--scope project`（相对当前项目根） |
|---|---|---|
| MCP 配置 | `.config/opencode/opencode.json`（同目录存在 `opencode.jsonc` 时优先就地读写） | `.opencode/opencode.json`（同目录存在 `opencode.jsonc` 时优先就地读写） |
| 指令托管块 | `.config/opencode/AGENTS.md` | 不写入（OpenCode 自动沿目录树读 `AGENTS.md`） |
| Skills | `.config/opencode/skills/<name>/SKILL.md` | `.opencode/skills/<name>/SKILL.md` |
| Experts | `.config/opencode/agents/<name>.md` | `.opencode/agents/<name>.md` |
| Plugin（Hooks） | `.config/opencode/plugins/forge.ts` | `.opencode/plugins/forge.ts` |

- **退出码与失败口径**：
  - `0`：全部落点写入/卸载完成。
  - `2`：参数非法、环境根缺失、目标 `opencode.json(c)` JSON/JSONC 损坏或未闭合块注释、目标 `plugins/forge.ts` 存在但不含托管标记或配置头损坏（stderr 输出 `install failed: <具体原因>`；校验失败在任何文件写入前中止，零落盘）。
- **安装提示口径（stdout）**：
  - `Always`：提示用户级与项目级同时定义同名服务 `forge` 时的覆盖/冲突注意事项；
  - `Always`：提示若目标为手写 `opencode.jsonc`，写回时将以标准格式化 JSON 覆盖且不保留手写注释。

### 1.2 `forge hook <entry> --agent opencode`

```bash
forge hook pre-tool-use --agent opencode
forge hook worker-start --agent opencode
forge hook worker-stop  --agent opencode
forge hook stop         --agent opencode
```

- **退出码契约**：
  - clap 参数解析失败（如未知 `<entry>` 或未知 `--agent`）：退出码 `2`。
  - 进入执行后**任何路径退出码恒为 `0`**（含 stdin 非法 JSON、缺必填字段、内核错误、放行、改写、拒绝、拦停）。
- **I/O 契约**：
  - `stdin`：单条完整 JSON 对象（UTF-8）。
  - `stdout`：仅输出完整合法 JSON 信封，或放行时输出空内容（绝不输出半截 JSON）。
  - `stderr`：全部错误与运行诊断写 `stderr`（前缀 `forge hook: `）。
- **会话前缀**：内部经 `session_identity::qualify(Agent::OpenCode, raw)` 绑定 `opencode:` 前缀。

---

## 2. MCP `opencode.json(c)` 契约（`McpFormat::OpenCodeJson`）

写入 `~/.config/opencode/opencode.json(c)` 或 `.opencode/opencode.json(c)` 的顶层 `"mcp"` 对象：

```json
{
  "provider": {
    "openai": { "options": { "baseURL": "https://api.example.com/v1" } }
  },
  "mcp": {
    "forge": {
      "type": "local",
      "command": ["/abs/path/to/forge", "mcp"]
    },
    "other-server": {
      "type": "local",
      "command": ["npx", "-y", "other-mcp"],
      "environment": { "API_KEY": "xxx" }
    }
  }
}
```

- **路径解析（读写同源）**：若同目录存在 `opencode.jsonc`，安装、卸载、状态读取、外部 MCP 扫描与 UI 展示均优先使用 `opencode.jsonc`；否则使用 `opencode.json`。
- **JSONC 读取与写回**：
  - 读取前剥离行注释 `//`、块注释 `/* ... */` 与对象/数组尾逗号，**严格保留字符串字面量内的 `//` 与 `/*`（如 `https://...`）**；
  - 存在未闭合块注释、非法语法、顶层非对象或 `mcp` 非对象时 fail-closed 返回 `InvalidData` 零写入；
  - 写回采用标准格式化 JSON 覆盖原文件（不保留手写注释），严格保留 `provider` 等顶层其余键及 `mcp.*` 第三方条目。
- **卸载规则**：仅移除 `mcp.forge`，其余键与第三方条目不动；文件不存在或无 `mcp.forge` 时零写入返回 `Absent`。
- **读面状态判别**：
  - `Registered`：`mcp.forge` 存在且 `command[0] == exe`（且无冲突 `environment.FORGE_HOME`）；
  - `Stale`：`mcp.forge` 存在但 `command[0] != exe` 或 `environment.FORGE_HOME` 与当前不匹配；
  - `Absent`：文件不存在或无 `mcp.forge`；
  - `Invalid(reason)`：JSON/JSONC 解析失败或结构非法。

---

## 3. OpenCode 专家档案与只读 `permissions` 契约

写入 `.opencode/agents/<name>.md` 或 `~/.config/opencode/agents/<name>.md`：

- **只读专家**（正本 `tools` 不含 `write`/`edit`/`pwsh`，如 `architect`、`code-reviewer`）：

```markdown
---
name: architect
description: 架构专家。
mode: subagent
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
---
...
<!-- forge-studio:expert -->
```

- **可写专家**（正本 `tools` 含 `write`/`edit`/`pwsh` 任一，如 `feature-builder`）：仅输出 `name`、`description`、`mode: subagent`，不输出 `tools:` 与 `permissions:` 块。
- **外部专家逆向纳管（`normalize_markdown_expert`）**：识别 `permissions:` 列表块，含 `effect: deny` 时推导正本工具集 `read, grep, glob`，否则推导 `read, grep, glob, edit, write, pwsh`，不误报 `MalformedFrontmatter`。

---

## 4. `plugins/forge.ts` 托管配置头与 Plugin 交互协议

### 4.1 托管配置头（复用 `HooksShape::ManagedScript`）

```ts
/* forge-studio:managed-hook:begin
{
  "exe": "/abs/path/to/forge",
  "hooks": {
    "pre-tool-use": true,
    "worker-start": true,
    "worker-stop": true,
    "stop": true
  }
}
forge-studio:managed-hook:end */
import { spawnSync } from "node:child_process";
// ... 脚本正文（由 assets/hooks/opencode-forge.ts 内嵌模板提供）
```

- 校验规则、fail-closed 拒绝覆写/删除非受管文件、单条启停、全关删除文件、`.forge.ts.tmp-<pid>` 原子写入及 `entry_preview` 预览口径均零改动复用 `HooksShape::ManagedScript`。
- 导出形态：`export default { id: "forge", setup: async (ctx) => { ... } }`（仅兼容 OpenCode v2.7.0+，零外部运行时依赖）。

### 4.2 `execute.before` — `pre-tool-use`

- **触发条件**：`config.hooks["pre-tool-use"] === true` 且 `input.tool.startsWith("forge_") || input.tool === "subagent"`。
- **工具名与字段映射**：
  - `forge_<name>` → `tool_name = "mcp__forge__<name>"`，`tool_input = { ...input.input }`；
  - `subagent` → `tool_name = "subagent"`，`tool_input = { ...input.input, subagent_type: input.input.agent }`。
- **父子会话识别**：调用 `meta = await ctx.session.get({ sessionID: input.sessionID })`：
  - 主会话（`!meta?.parentID`）：`session_id = input.sessionID`，`cwd = meta?.location?.directory || process.cwd()`；
  - 子会话（`meta?.parentID` 存在）：`session_id = meta.parentID`，`agent_id = input.sessionID`，`agent_type = meta.agent`，`cwd = meta?.location?.directory || process.cwd()`。
- **入参示例（主会话派发原生 `subagent`）**：

```json
{
  "session_id": "ses_main_01",
  "cwd": "/repo/project",
  "tool_name": "subagent",
  "tool_input": {
    "agent": "feature-builder",
    "subagent_type": "feature-builder",
    "prompt": "forge:task:demo:1.1"
  }
}
```

- **入参示例（子会话调用 `forge_submit_task`）**：

```json
{
  "session_id": "ses_main_01",
  "cwd": "/repo/project",
  "agent_id": "ses_child_02",
  "agent_type": "feature-builder",
  "tool_name": "mcp__forge__submit_task",
  "tool_input": {
    "slug": "demo",
    "local_id": "1.1",
    "result": "success"
  }
}
```

- **出参处理**：
  - `permissionDecision === "deny"`：立即 `throw new Error(permissionDecisionReason)` 阻断调用，**跳过后续 `worker-start`，不登记 `callID`**；
  - `permissionDecision === "allow"` 且存在 `updatedInput`：
    - `forge_*`：将 `updatedInput` 原地替换写回 `input.input`；
    - `subagent`：**仅当 `typeof updatedInput.prompt === "string"` 时回写 `input.input.prompt = updatedInput.prompt`**（绝不把 `subagent_type` 写入 `input.input`）；
  - 空输出（`Pass`）：不做修改。

### 4.3 `execute.before` — `worker-start`（原生 `subagent`）

- **触发条件**：`input.tool === "subagent"`、前步未被 `deny` 且 `config.hooks["worker-start"] === true`。
- **入参**：

```json
{
  "session_id": "ses_main_01",
  "cwd": "/repo/project",
  "agent_id": "call_abc123",
  "agent_type": "feature-builder"
}
```

- **动作**：
  1. 以 `callID`（`input.id`）为键将 `{ sessionId, cwd, agentType }` 存入内存 `startedWorkers` 映射；
  2. 若内核返回非空 `hookSpecificOutput.additionalContext`（`worker-core.md`），前置拼接至 `input.input.prompt`：`input.input.prompt = `${additionalContext}\n\n${currentPrompt}``。

### 4.4 `execute.after` — `worker-stop`（含二次落账）

- **触发条件**：`input.tool === "subagent"`、`startedWorkers.has(input.id)` 且 `config.hooks["worker-stop"] === true`。
- **入参**（使用同一 `callID`）：

```json
{
  "session_id": "ses_main_01",
  "cwd": "/repo/project",
  "agent_id": "call_abc123",
  "agent_type": "feature-builder"
}
```

- **动作**：
  1. 从 `startedWorkers` 取出并删除 `input.id`；
  2. 调用 `forge hook worker-stop --agent opencode`；
  3. 若首次返回 `{ "decision": "block", "reason": "..." }`（子代理未调 `submit_task` 即退出），立即以**相同入参二次调用** `forge hook worker-stop --agent opencode`，完成 `AttemptWorkerStopped { exited_without_submit: true }` 落账并释放槽位。

### 4.5 `ctx.event.subscribe({})` — `stop` 门禁

- **触发条件**：`setup()` 内启动后台非阻塞 `for await (const ev of ctx.event.subscribe({}))`，收到 `ev.type === "session.execution.succeeded"`、经 `ctx.session.get({ sessionID })` 确认 `!meta?.parentID`（仅主会话）且 `config.hooks["stop"] === true`。
- **入参**：

```json
{
  "session_id": "ses_main_01",
  "cwd": "/repo/project"
}
```

- **出参处理**：
  - 收到 `{ "decision": "block", "reason": "<待办回执或指令>" }`：调用 `await ctx.session.prompt({ sessionID, text: reason })` 拉回主会话继续执行；
  - 空输出（`Pass`）：不做操作，主会话正常结束。

---

## 5. 典型端到端调用示例

1. **安装集成**：开发者运行 `forge install --agent opencode --scope project`，生成 `.opencode/opencode.json`（含 `mcp.forge`）、`.opencode/skills/*`、`.opencode/agents/*`（只读专家带 `permissions` 拒绝块）、`.opencode/plugins/forge.ts`。
2. **主会话派发**：OpenCode 主会话调用原生 `subagent({ agent: "feature-builder", prompt: "forge:task:demo:1.1" })` → `execute.before` 映射 `subagent_type` 调 `pre-tool-use` 仅回写 `prompt` → 调 `worker-start` 以 `callID` 登记槽位并前置 `worker-core.md`。
3. **子代理执行与结算**：原生子代理内部调用 `forge_submit_task` → `execute.before` 读 `ctx.session.get` 拿到 `parentID` 与 `agent`，映射为 `mcp__forge__submit_task` 调 `pre-tool-use` 注入 `opencode:<parentID>` 与 `cwd` 并校验白名单。
4. **收口释放与续跑**：子代理返回触发 `execute.after` 调 `worker-stop` 释放槽位（未结算则二次落账）；主会话回合完成触发 `session.execution.succeeded`，`stop` 门禁检查到仍有待办任务时返回 `block`，插件调 `ctx.session.prompt` 拉回主会话继续下一任务。
