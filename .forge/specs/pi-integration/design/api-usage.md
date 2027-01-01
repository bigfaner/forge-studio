# Pi 集成对外 API 与工具契约

> 对应 Spec：`.forge/specs/pi-integration/spec.md`
> 配套架构：`.forge/specs/pi-integration/design/architecture.md`

---

## 1. CLI 对外用法契约

### 1.1 `forge install --agent pi` 与 `forge uninstall --agent pi`

```bash
# 用户级安装 / 卸载（默认 --scope user）
forge install --agent pi
forge install --agent pi --scope user
forge uninstall --agent pi --scope user

# 项目级安装 / 卸载（作用于当前工作目录）
forge install --agent pi --scope project
forge uninstall --agent pi --scope project
```

- **合法参数**：
  - `--agent`：`claude` | `agy` | `codex` | `pi`（其余值由 clap 拒绝，退出码 `2`）。
  - `--scope`：`user`（默认）| `project`。
- **落点清单**：

| 能力项 | `--scope user`（相对 `$HOME` / `%USERPROFILE%`） | `--scope project`（相对当前项目根） |
|---|---|---|
| MCP 配置 | `.pi/agent/mcp.json` | `.pi/mcp.json` |
| 指令托管块 | `.pi/agent/AGENTS.md` | 不写入（Pi 自动沿目录树读 `AGENTS.md`） |
| Skills | `.pi/agent/skills/<name>/SKILL.md` | `.pi/skills/<name>/SKILL.md` |
| Experts | `.pi/agent/agents/<name>.md` | `.pi/agents/<name>.md` |
| Extension（Hooks） | `.pi/agent/extensions/forge.ts` | `.pi/extensions/forge.ts` |

- **退出码与失败口径**：
  - `0`：全部落点写入/卸载完成。
  - `2`：参数非法、环境根缺失、目标 `mcp.json` JSON 损坏、目标 `forge.ts` 存在但不含托管标记或配置头损坏（stderr 输出 `install failed: <具体原因>`；校验失败在任何文件写入前中止，零落盘）。
- **安装提示口径（stdout）**：
  - `Always`：提示用户级与项目级同时配置同名 `forge` MCP 服务时的覆盖/冲突注意事项。
  - `ProjectOnly`：提示 Pi 对未受信任项目的 `.pi/` 扩展与配置默认不自动生效，须在项目目录执行 `pi --approve` 或在 Pi 交互界面确认项目信任。

### 1.2 `forge hook <entry> --agent pi`

```bash
forge hook pre-tool-use --agent pi
forge hook worker-start --agent pi
forge hook worker-stop  --agent pi
forge hook stop         --agent pi
```

- **退出码契约**：
  - clap 参数解析失败（如未知 `<entry>` 或未知 `--agent`）：退出码 `2`。
  - 进入执行后**任何路径退出码恒为 `0`**（包括 stdin 非法 JSON、缺必填字段、内核错误、放行、改写、拒绝、拦停）。
- **I/O 契约**：
  - `stdin`：单条完整 JSON 对象（UTF-8）。
  - `stdout`：仅输出完整合法 JSON 信封，或放行时输出空内容（绝不输出半截 JSON）。
  - `stderr`：所有错误与运行诊断均写 `stderr`（前缀 `forge hook: `）。
- **会话前缀**：内部统一经 `session_identity::qualify(Agent::Pi, raw)` 绑定 `pi:` 前缀。

---

## 2. MCP `mcp.json` 直连暴露契约

`McpFormat::JsonEntryWithDirectExposure` 写入 `~/.pi/agent/mcp.json` 或 `.pi/mcp.json`：

```json
{
  "mcpServers": {
    "forge": {
      "command": "/abs/path/to/forge",
      "args": ["mcp"],
      "exposure": "direct"
    },
    "other-server": {
      "command": "npx",
      "args": ["-y", "other-mcp"]
    }
  }
}
```

- **写入规则**：
  - 必含 `"exposure": "direct"`（确保 Pi 直接暴露全部 `mcp__forge__*` 工具而非折叠进 codemode）；不写入 `env.FORGE_HOME`。
  - 策略为 `DuplicatePolicy::Overwrite`：覆盖 `mcpServers.forge`，**严格保留同文件内其他 `mcpServers.*` 第三方条目及顶层其他键**。
- **卸载规则**：仅移除 `mcpServers.forge`，其余条目不动；文件不存在或无 `forge` 键时零写入返回 `Absent`。
- **Fail-closed**：文件非空且 JSON 损坏、顶层非对象或 `mcpServers` 非对象时报错 `InvalidData`，零写入。

---

## 3. `extensions/forge.ts` 托管配置头契约

### 3.1 文件顶部格式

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
import * as fs from "node:fs";
// ... 脚本正文（由 assets/hooks/pi-forge.ts 内嵌模板提供）
```

### 3.2 定界标记与 Schema 规则

- **起止定界**：
  - 起始行（须位于文件第 1 行）：`/* forge-studio:managed-hook:begin`
  - 结束行：`forge-studio:managed-hook:end */`
- **配置头 JSON Schema**：
  - `exe`：必填，非空字符串（当前 `forge` 可执行文件绝对路径）。
  - `hooks`：必填对象，须包含且仅包含当前 Agent 支持的全部 4 个键（`pre-tool-use`、`worker-start`、`worker-stop`、`stop`），值均为严格布尔值。
- **Fail-closed 规则**：
  - 文件存在但不以起始定界行开头，或缺少结束定界行 → 视为**非受管文件**，`install`/`install_entry`/`uninstall`/`uninstall_entry`/`validate`/`installed_entries` 一律返回 `InvalidData`，拒绝覆写或删除。
  - 定界标记不成对、出现多次、JSON 解析失败、缺少 `exe`/`hooks` 任一键、或值类型错误 → 一律返回 `InvalidData`；桌面端 `HookView` 折叠为 `ViewStatus::Unavailable(reason)`。
- **全关清理**：卸载单条后若 4 项布尔值全为 `false`，或执行整文件 `uninstall`，校验通过后直接删除 `forge.ts`。
- **原子写入**：先写同目录隐藏临时文件 `.forge.ts.tmp-<pid>`，再 `fs::rename` 原子替换，失败清理临时文件。
- **单条预览口径（`entry_preview`）**：

```json
{
  "exe": "/abs/path/to/forge",
  "hooks": {
    "pre-tool-use": true
  }
}
```

---

## 4. `forge.ts` 与 `forge hook --agent pi` 交互协议

`forge.ts` 启动时从自身文件顶部解析配置头 `config = { exe, hooks }`，通过 `spawnSync(config.exe, ["hook", entry, "--agent", "pi"], { input, encoding: "utf8", timeout: 10_000, windowsHide: true })` 调用内核。

### 4.1 `pre-tool-use`（`pi.on("tool_call")`）

- **触发条件**：`config.hooks["pre-tool-use"] === true` 且 `event.toolName.startsWith("mcp__forge__") || event.toolName === "forge_subagent"`。
- **主会话入参**：

```json
{
  "session_id": "01a2c6e7-61f4-76a7-ae2a-b0f3cc475070",
  "cwd": "/repo/project",
  "tool_name": "forge_subagent",
  "tool_input": {
    "subagent_type": "feature-builder",
    "prompt": "forge:task:demo:1.1"
  }
}
```

- **Worker 子进程入参**（存在 `FORGE_AGENT_ID` 环境变量）：
  - `session_id` **必取 `process.env.FORGE_ROOT_SESSION_ID`**（禁止取子进程自身 `getSessionId()`）。

```json
{
  "session_id": "01a2c6e7-61f4-76a7-ae2a-b0f3cc475070",
  "cwd": "/repo/project",
  "agent_id": "pi-worker-9f1c...",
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
  - 改写（`allow`）：
    ```json
    {
      "hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "allow",
        "updatedInput": { "slug": "demo", "session_id": "pi:01a2c6e7-...", "cwd": "/repo/project" }
      }
    }
    ```
    原地同步 `event.input`（删除旧键后 `Object.assign(event.input, updatedInput)`），返回 `undefined`。
  - 拒绝（`deny`）：
    ```json
    {
      "hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "deny",
        "permissionDecisionReason": "子代理 code-reviewer 无权调用写操作 Forge MCP 工具 submit_task"
      }
    }
    ```
    返回 `{ block: true, reason: permissionDecisionReason }`。
  - 空输出（`Pass`）：返回 `undefined`。

### 4.2 `worker-start`（`forge_subagent.execute` 启动子进程前）

- **触发条件**：`config.hooks["worker-start"] === true`。
- **入参**：

```json
{
  "session_id": "01a2c6e7-61f4-76a7-ae2a-b0f3cc475070",
  "cwd": "/repo/project",
  "agent_id": "pi-worker-9f1c...",
  "agent_type": "feature-builder"
}
```

- **出参**：

```json
{
  "hookSpecificOutput": {
    "hookEventName": "SubagentStart",
    "additionalContext": "## 核心纪律\n..."
  }
}
```

收到非空 `additionalContext` 时写入独立临时文件，经第二次 `--append-system-prompt <tmpFile>` 追加给子进程。

### 4.3 `worker-stop`（`forge_subagent.execute` 的 `finally` 块）

- **触发条件**：`config.hooks["worker-stop"] === true`（无论子进程正常退出、非零退出还是被 `signal` 中止均无条件调用）。
- **入参**：

```json
{
  "session_id": "01a2c6e7-61f4-76a7-ae2a-b0f3cc475070",
  "cwd": "/repo/project",
  "agent_id": "pi-worker-9f1c...",
  "agent_type": "feature-builder"
}
```

- **出参**：空输出（放行）或 `{ "decision": "block", "reason": "..." }`（记录诊断文本）。

### 4.4 `stop`（`pi.on("agent_before_settle")`）

- **触发条件**：`!isWorker && config.hooks["stop"] === true`。
- **入参**：

```json
{
  "session_id": "01a2c6e7-61f4-76a7-ae2a-b0f3cc475070",
  "cwd": "/repo/project"
}
```

- **出参处理**：
  - 拦停：`{ "decision": "block", "reason": "<待办回执或指令>" }` → 返回：
    ```json
    {
      "entries": [
        "...event.entries",
        {
          "type": "custom_message",
          "customType": "forge-stop-gate",
          "content": "<reason>",
          "display": false
        }
      ],
      "continue": true
    }
    ```
  - 空输出（`Pass`）：返回 `undefined`，主会话正常结束。

---

## 5. `forge_subagent` 白盒工具契约

### 5.1 工具注册与入参 Schema

仅在非 worker 会话（`!process.env.FORGE_AGENT_ID`）注册：

```json
{
  "name": "forge_subagent",
  "label": "Forge Subagent",
  "description": "Spawn an isolated pi worker subprocess with an expert profile to execute a delegated task.",
  "parameters": {
    "type": "object",
    "properties": {
      "subagent_type": {
        "type": "string",
        "description": "Expert profile name (resolved from .pi/agents/<name>.md then user agents dir)."
      },
      "prompt": {
        "type": "string",
        "description": "Task prompt or forge dispatch placeholder (rewritten by pre-tool-use)."
      },
      "cwd": {
        "type": "string",
        "description": "Optional working directory for the worker subprocess; defaults to current session cwd."
      },
      "resume_session_id": {
        "type": "string",
        "description": "Optional worker session_id returned by a previous forge_subagent call to resume context."
      }
    },
    "required": ["subagent_type", "prompt"],
    "additionalProperties": false
  }
}
```

### 5.2 输入校验与专家发现

- **`subagent_type` 校验**：须匹配 `^[a-zA-Z0-9._-]+$` 且不含 `..`，非法立即返回 `isError: true`。
- **`resume_session_id` 校验**：可选；存在时须匹配 `^[a-zA-Z0-9_-]{1,128}$`，拒绝 `/`、`\`、`..` 及空白字符，非法立即返回 `isError: true`，不启动子进程。
- **专家档案查找顺序**：
  1. Project：`<effectiveCwd>/.pi/agents/<subagent_type>.md`
  2. User：若 `PI_CODING_AGENT_DIR` 非空则 `<PI_CODING_AGENT_DIR>/agents/<subagent_type>.md`，否则 `<HOME>/.pi/agent/agents/<subagent_type>.md`
  - 剥离顶部 YAML frontmatter，提取 `tools`、`model` 与正文 `body`；若两级均未找到，返回 `isError: true` 并列出已探测路径。

### 5.3 子进程参数与环境变量装配

- **基础参数**：`["--mode", "json", "-p", "--session-dir", sessionDir]`
  - `sessionDir` = `${PI_CODING_AGENT_DIR || path.join(os.homedir(), ".pi", "agent")}/sessions/forge-subagents`（自动 `mkdirSync(..., { recursive: true })`）。
- **续跑参数**：若传入 `resume_session_id`，追加 `["--session", resume_session_id]`。
- **内置工具隔离（`--tools`）**：
  - 仅从专家 frontmatter `tools` 中过滤属于 `{ read, grep, find, ls, edit, write, bash }` 的子集（去重保序），非空时追加 `["--tools", subset.join(",")]`；
  - **不向 `--tools` 传入任何 `mcp__*` 条目**，保持 Pi 默认放通 MCP 工具，由内核 `pre-tool-use` 统一裁决白名单。
- **模型与思考级别继承**：
  - 专家 frontmatter 指定了 `model` → 追加 `["--model", expert.model]`；
  - 未指定 `model` 且主会话 `ctx.model` 存在 → 追加 `["--model", `${ctx.model.provider}/${ctx.model.id}`]`；
  - `pi.getThinkingLevel?.()` 返回非空字符串 → 追加 `["--thinking", thinkingLevel]`。
- **系统提示词追加**（保留 Pi 默认系统提示词）：
  1. 专家正文非空 → 写入 `tmpDir/expert-prompt.md`，追加 `["--append-system-prompt", expertPromptFile]`；
  2. `worker-start` 返回非空 `additionalContext` → 写入 `tmpDir/worker-core.md`，追加 `["--append-system-prompt", workerCoreFile]`。
- **User Prompt 与 16KB 阈值**：
  - `Buffer.byteLength(params.prompt, "utf8") > 16384` → 写入 `tmpDir/prompt.md`，末尾追加 `@${promptFile}`；
  - 否则末尾追加 `["--", params.prompt]`。
- **环境变量透传**：
  - `FORGE_AGENT_ID`：`pi-worker-<uuid>`
  - `FORGE_AGENT_TYPE`：`params.subagent_type`
  - `FORGE_ROOT_SESSION_ID`：主会话 `ctx.sessionManager.getSessionId()`

### 5.4 流式 `onUpdate` 进度结构

逐行解析子进程 `--mode json` stdout（监听 `session`、`turn_start`、`tool_execution_start`、`message_end`），通过 `onUpdate` 实时上报：

```json
{
  "content": [
    {
      "type": "text",
      "text": "[feature-builder] turn=2 tool=edit tokens=4820 cost=$0.0142"
    }
  ],
  "details": {
    "agentId": "pi-worker-9f1c...",
    "subagentType": "feature-builder",
    "sessionId": "01a2c6e7-7d4c-73b4-b835-96cc5ee931ac",
    "turns": 2,
    "lastTool": "edit",
    "usage": {
      "input": 3100,
      "output": 720,
      "cacheRead": 1000,
      "cacheWrite": 0,
      "totalTokens": 4820,
      "cost": 0.0142
    }
  }
}
```

### 5.5 中止级联、`finally` 清理与返回结果

- **中止级联**：父会话 `signal` 触发 `abort` 时：
  - Unix：先发送 `SIGTERM`，启动宽限计时器（默认 3000ms，`.unref()`），宽限期后子进程仍未退出则发送 `SIGKILL`；
  - Windows：调用进程终止兜底（`proc.kill()` / `taskkill /pid <pid> /T /F`）。
- **`finally` 无条件清理**：
  1. 若 `config.hooks["worker-stop"] === true` 且已调用过 `worker-start`（或已进入 worker 生命周期），调用 `forge hook worker-stop --agent pi`；
  2. `fs.rmSync(tmpDir, { recursive: true, force: true })` 删除本次临时目录。
- **成功返回（`code === 0`）**：

```json
{
  "content": [
    {
      "type": "text",
      "text": "<worker 最后一条 assistant 文本回复>\n\n[forge_subagent session_id=01a2c6e7-7d4c-73b4-b835-96cc5ee931ac]"
    }
  ],
  "details": {
    "ok": true,
    "exitCode": 0,
    "agentId": "pi-worker-9f1c...",
    "subagentType": "feature-builder",
    "session_id": "01a2c6e7-7d4c-73b4-b835-96cc5ee931ac",
    "turns": 3,
    "lastTool": "mcp__forge__submit_task",
    "usage": { "input": 5200, "output": 1100, "cacheRead": 2000, "cacheWrite": 0, "totalTokens": 8300, "cost": 0.0251 }
  }
}
```

- **非零退出 / 异常中止返回（`code !== 0`）**：

```json
{
  "isError": true,
  "content": [
    {
      "type": "text",
      "text": "forge_subagent failed (subagent_type=feature-builder, agent_id=pi-worker-9f1c..., session_id=01a2c6e7-..., exit_code=1, signal=null)\n--- stderr tail ---\n<最后 4096 字节 stderr>"
    }
  ],
  "details": {
    "ok": false,
    "exitCode": 1,
    "signal": null,
    "agentId": "pi-worker-9f1c...",
    "subagentType": "feature-builder",
    "session_id": "01a2c6e7-7d4c-73b4-b835-96cc5ee931ac",
    "stderrTail": "<最后 4096 字节 stderr>",
    "turns": 1,
    "lastTool": "bash",
    "usage": { "input": 1200, "output": 180, "cacheRead": 0, "cacheWrite": 0, "totalTokens": 1380, "cost": 0.0041 }
  }
}
```

---

## 6. 典型调用场景示例（首跑 + 续跑）

### 场景 A：主会话派发任务并获取 `session_id`

1. 主会话调用 `forge_subagent`：
   ```json
   {
     "subagent_type": "feature-builder",
     "prompt": "forge:task:pi-integration:1.1",
     "cwd": "/repo/forge-studio"
   }
   ```
2. `tool_call` 拦截并调 `forge hook pre-tool-use --agent pi`，将 `prompt` 原地改写为完整任务简报。
3. `forge_subagent.execute` 调 `worker-start`、启动 `pi --mode json -p --session-dir ~/.pi/agent/sessions/forge-subagents ...`，实时经 `onUpdate` 回传进度，结束于 `finally` 调 `worker-stop` 并返回 `details.session_id = "01a2c6e7-7d4c-73b4-b835-96cc5ee931ac"`。

### 场景 B：续接同一 Worker 上下文

1. 主会话携带上轮返回的 `session_id` 再次调用：
   ```json
   {
     "subagent_type": "feature-builder",
     "prompt": "请补充缺失的边界测试并重新跑 cargo test。",
     "cwd": "/repo/forge-studio",
     "resume_session_id": "01a2c6e7-7d4c-73b4-b835-96cc5ee931ac"
   }
   ```
2. `forge_subagent` 校验 `resume_session_id` 通过后，以 `--session-dir <dir> --session 01a2c6e7-7d4c-73b4-b835-96cc5ee931ac -p -- <prompt>` 续接会话并回传结果。
