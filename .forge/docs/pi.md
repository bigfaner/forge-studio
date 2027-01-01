# Pi（pi-coding-agent）集成使用指南

> 面向开发者说明 Forge Studio 对 Pi（`@earendil-works/pi-coding-agent`）的双作用域安装/卸载、项目信任、MCP 直连、一体化 `extensions/forge.ts` 与 `forge_subagent` 白盒派发用法。
> 规格与契约源：[spec.md](../specs/pi-integration/spec.md)、[api-usage.md](../specs/pi-integration/design/api-usage.md)、[ui-usage.md](../specs/pi-integration/design/ui-usage.md)。

## 1. 定位与双作用域目录总览

- **两级作用域**：用户级落在 `~/.pi/agent/`（支持 `PI_CODING_AGENT_DIR` 覆盖）；项目级落在 `<项目>/.pi/`。
- **会话前缀**：内核统一为 Pi 会话绑定 `pi:` 前缀（`session_identity::Agent::Pi`）。
- **薄壳原则**：TS 扩展不直连数据库，所有裁决、简报覆写与槽位管理均通过 `forge hook <entry> --agent pi` 进入 Rust 内核。

```mermaid
flowchart TB
    pi["Pi (pi-coding-agent)"] --> user["用户级 ~/.pi/agent/<br/>（或 $PI_CODING_AGENT_DIR）"]
    pi --> proj["项目级 <项目>/.pi/<br/>（需项目信任生效）"]

    user --> u_mcp["mcp.json<br/>exposure: direct"]
    user --> u_ag["AGENTS.md<br/>Forge 托管块"]
    user --> u_sk["skills/<name>/SKILL.md"]
    user --> u_exp["agents/<name>.md"]
    user --> u_ext["extensions/forge.ts<br/>（4 条 Hook + forge_subagent）"]
    user --> u_ses["sessions/forge-subagents/<br/>（worker 续跑会话目录）"]

    proj --> p_mcp["mcp.json<br/>exposure: direct"]
    proj --> p_sk["skills/<name>/SKILL.md"]
    proj --> p_exp["agents/<name>.md"]
    proj --> p_ext["extensions/forge.ts"]
```

## 2. 安装与卸载

### 2.1 CLI 命令

```bash
# 用户级安装 / 卸载（默认 --scope user）
forge install --agent pi
forge install --agent pi --scope user
forge uninstall --agent pi --scope user

# 项目级安装 / 卸载（作用于当前工作目录）
forge install --agent pi --scope project
forge uninstall --agent pi --scope project
```

| 能力项 | `--scope user`（相对 `$HOME`） | `--scope project`（相对项目根） |
|---|---|---|
| MCP 配置 | `.pi/agent/mcp.json` | `.pi/mcp.json` |
| 指令托管块 | `.pi/agent/AGENTS.md` | 不写入（Pi 自动沿目录树读取 `AGENTS.md`） |
| Skills | `.pi/agent/skills/<name>/SKILL.md` | `.pi/skills/<name>/SKILL.md` |
| Experts | `.pi/agent/agents/<name>.md` | `.pi/agents/<name>.md` |
| Extension（Hooks） | `.pi/agent/extensions/forge.ts` | `.pi/extensions/forge.ts` |

- **原子校验**：任一目标文件校验失败（如 `mcp.json` 损坏或存在无托管标记的 `forge.ts`）时在写入前中止，返回退出码 `2` 且零落盘。

### 2.2 桌面端集成

- **Agent 选择器**：选中 `Pi`（路径提示 `~/.pi/agent`）。
- **集成总览（写入口）**：双列展示用户级与项目级状态，支持整套或单条安装、更新、卸载与覆盖更新。
- **Hooks / MCP / 技能 / 专家页（只读面）**：分别查看 4 条 Hook 配置头开关预览、MCP 直连配置片段与安装提示、Markdown 渲染及 Pi 工具映射。

## 3. Pi 项目信任机制

- Pi 对未受信任项目的 `.pi/` 下扩展（`extensions/forge.ts`）与项目级配置（`.pi/mcp.json`）默认不自动生效。
- 项目级安装后，需在项目目录执行以下命令或直接在 Pi 交互界面确认项目信任：

```bash
pi --approve
```

## 4. MCP `exposure: "direct"` 配置

Forge 向 `~/.pi/agent/mcp.json` 或 `.pi/mcp.json` 写入 `mcpServers.forge`：

```json
{
  "mcpServers": {
    "forge": {
      "command": "/abs/path/to/forge",
      "args": ["mcp"],
      "exposure": "direct"
    }
  }
}
```

- **直连暴露**：`"exposure": "direct"` 让 Pi 直接暴露全部 `mcp__forge__*` 工具，而非折叠进 codemode。
- **覆盖与保留**：安装策略为 `DuplicatePolicy::Overwrite`，仅更新 `mcpServers.forge`，保留同文件内其他第三方 `mcpServers.*` 条目；不写入 `env.FORGE_HOME`。
- **同名冲突**：避免同时在用户级与项目级安装 `forge` MCP 服务，以免两级同名条目冲突。

## 5. 一体化 `extensions/forge.ts` 与 4 条 Hook 开关

### 5.1 受管配置头

`extensions/forge.ts` 顶部包含由 Forge 幂等读写的受管 JSON 配置头：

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
```

- **单条启停**：支持独立开关 4 条 Hook；当 4 项布尔值全部关闭时，内核自动删除对应作用域的 `forge.ts`。
- **Fail-closed 守卫**：
  - 同名 `forge.ts` 若缺少 `forge-studio:managed-hook:begin` / `end` 定界标记，安装与卸载均拒绝覆写或删除。
  - 配置头 JSON 损坏、缺少 `exe` 或 4 项 `hooks` 键不完整时，桌面端集成页显示 `未知`、Hooks 页标记 `不可用`，需核对或通过「覆盖更新」重建。

### 5.2 4 条 Hook 与会话身份透传

| Hook 开关 | Pi 触发点 | 职责与内核命令 |
|---|---|---|
| `pre-tool-use` | `pi.on("tool_call")` | 拦截 `mcp__forge__*` 与 `forge_subagent`，调 `forge hook pre-tool-use --agent pi`；按返回的 `updatedInput` 原地覆写 `event.input`，收到 `deny` 时返回 `{ block: true, reason }` |
| `worker-start` | `forge_subagent` 启动子进程前 | 调 `forge hook worker-start --agent pi` 登记工作进程槽位，并将返回的 `additionalContext`（`worker-core.md`）注入子进程 |
| `worker-stop` | `forge_subagent` `finally` 块 | 无论正常退出、异常退出或中止，调 `forge hook worker-stop --agent pi` 注销槽位 |
| `stop` | `pi.on("agent_before_settle")` | 仅非 worker 会话触发；调 `forge hook stop --agent pi`，收到 `block` 时返回 `{ entries: [custom_message], continue: true }` 退回继续执行 |

- **身份透传契约**：
  - 主会话传 `session_id = ctx.sessionManager.getSessionId()`。
  - `forge_subagent` 通过环境变量向子进程传递 `FORGE_AGENT_ID`、`FORGE_AGENT_TYPE`、`FORGE_ROOT_SESSION_ID`。
  - Worker 子进程内 `tool_call` 调 `forge hook pre-tool-use --agent pi` 时，`session_id` 必取 `FORGE_ROOT_SESSION_ID` 并附带 `agent_id`、`agent_type`。

## 6. `forge_subagent` 白盒工具

### 6.1 注册与参数

仅在非 worker 会话（未设置 `FORGE_AGENT_ID`）注册，禁止 worker 嵌套派发：

| 参数 | 必填 | 说明 |
|---|---|---|
| `subagent_type` | 是 | 专家名称，须匹配 `^[a-zA-Z0-9._-]+$` 且不含 `..` |
| `prompt` | 是 | 任务指令或 `forge:task:<slug>:<id>` 占位符（由 `pre-tool-use` 自动覆写为完整简报） |
| `cwd` | 否 | 子进程工作目录，默认继承当前会话 `cwd` |
| `resume_session_id` | 否 | 上轮 `forge_subagent` 返回的 `session_id`，须匹配 `^[a-zA-Z0-9_-]{1,128}$` |

### 6.2 专家发现、工具隔离与模型继承

- **专家发现顺序**：
  1. 项目级：`<cwd>/.pi/agents/<subagent_type>.md`
  2. 用户级：`$PI_CODING_AGENT_DIR/agents/<subagent_type>.md`（未设置时回退 `~/.pi/agent/agents/<subagent_type>.md`）
- **系统提示词**：保留 Pi 默认系统提示词，通过两次 `--append-system-prompt <tmpFile>` 依次追加专家档案正文与 `worker-start` 返回的 `additionalContext`。
- **内置工具隔离与 MCP 透传（`--tools`）**：从专家 frontmatter `tools` 提取 Pi 内置工具子集（`read`、`grep`、`find`、`ls`、`edit`、`write`、`bash`）传给 `--tools`；当专家声明了任意 `mcp__forge__*` 工具时，自动附加 `mcp__forge__*`（实测 Pi 1.12.0 在传入 `--tools` 且未列 `mcp__forge__*` 时会丢弃 MCP 工具），具体单个 MCP 工具白名单仍由内核 `pre-tool-use` 统一裁决。
- **模型与思考继承**：专家未指定 `model` 时自动继承主会话 `provider/id`；存在思考级别时透传 `--thinking`。
- **超长 Prompt**：超过 `16,384` 字节时自动写入临时文件并以 `@<tmpFile>` 传入，避免命令行参数长度超限。

### 6.3 流式进度、会话续跑与中止清理

- **流式进度**：子进程以 `pi --mode json -p` 运行，扩展实时解析 NDJSON 事件并调用 `onUpdate` 上报轮次（`turns`）、最近工具（`lastTool`）、累计 token 与 cost。
- **会话持久化与续跑**：
  - 子进程会话持久化至 `${PI_CODING_AGENT_DIR:-~/.pi/agent}/sessions/forge-subagents`（不污染项目工作区）。
  - 执行成功后结果 `details.session_id` 与正文末尾 `[forge_subagent session_id=...]` 返回会话 ID；传入 `resume_session_id` 时通过 `--session <id>` 续接上下文。
- **中止级联与清理**：
  - 父会话触发 `signal` 中止时，Unix 下先发 `SIGTERM` 并在 3000ms 宽限后发 `SIGKILL`（Windows 直接终止进程）。
  - `finally` 块无条件执行 `worker-stop`（若已启动）并删除本次临时目录。
  - 非零退出时返回 `isError: true`，附退出码、`signal` 及最后 4096 字节 `stderr`。

## 7. 故障排查

| 现象 | 原因 | 处理方式 |
|---|---|---|
| 项目级 `.pi/` 扩展或 MCP 未生效 | 当前项目未在 Pi 中获批信任 | 在项目目录执行 `pi --approve` 或在 Pi 交互界面确认信任 |
| MCP 工具缺失或服务冲突 | 两级同时配置了 `forge` MCP，或缺少 `"exposure": "direct"` | 仅保留单级 `forge` 配置；确认 `mcp.json` 中含 `"exposure": "direct"` |
| 安装/卸载提示非受管 `forge.ts` | 目标路径已存在不含 `forge-studio:managed-hook` 标记的文件 | 备份或移除原 `forge.ts` 后重新安装 |
| 桌面端集成页 Hook 显示 `未知` | `forge.ts` 配置头 JSON 损坏或缺少开关字段 | 核对顶部 JSON 格式，或在集成页点击「覆盖更新」重建 |
| `forge_subagent` 报找不到专家 | `.pi/agents/` 与 `~/.pi/agent/agents/` 均无对应 `<name>.md` | 运行 `forge install --agent pi` 同步专家档案，或核对 `subagent_type` 拼写 |
| `forge_subagent` 非零退出 | `pi` 不在 `PATH`、参数校验失败或子进程异常 | 查看返回体 `stderr tail`；核对 `which pi` 与 `cwd`/`resume_session_id` 合法性 |
