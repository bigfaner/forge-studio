# OpenCode（opencode v2.7.0+）集成使用指南

> 面向开发者说明 Forge Studio 对 OpenCode（`opencode v2.7.0+` v2 架构）的双作用域安装/卸载、`opencode.json(c)` 兼容与写回行为、只读专家 `permissions` 硬隔离、一体化 `plugins/forge.ts` 钩子与原生 `subagent` 调度闭环用法。
> 规格与契约源：[spec.md](../specs/opencode-integration/spec.md)、[api-usage.md](../specs/opencode-integration/design/api-usage.md)、[ui-usage.md](../specs/opencode-integration/design/ui-usage.md)。

## 1. 定位与双作用域目录总览

- **架构基线**：仅支持 OpenCode v2（`v2.7.0+`），不兼容已淘汰的 v1 插件格式。
- **两级作用域**：用户级落在 `~/.config/opencode/`；项目级落在 `<项目>/.opencode/`。
- **会话前缀**：内核统一为 OpenCode 会话绑定 `opencode:` 前缀（`session_identity::Agent::OpenCode`）。
- **原生优先薄壳原则**：`plugins/forge.ts` 零外部运行时依赖，不自建子代理工具或手起子进程，直接借力 OpenCode 原生 `subagent`、父子会话树（`ctx.session.get`）、`agents/*.md` 权限块、`ctx.tool.hook` 与 `ctx.event.subscribe`；所有裁决、简报覆写与槽位管理均经 `forge hook <entry> --agent opencode` 进入 Rust 内核。

```mermaid
flowchart TB
    oc["OpenCode (v2.7.0+)"] --> user["用户级 ~/.config/opencode/"]
    oc --> proj["项目级 <项目>/.opencode/"]

    user --> u_mcp["opencode.json(c)<br/>顶层 mcp.forge"]
    user --> u_ag["AGENTS.md<br/>Forge 托管块"]
    user --> u_sk["skills/<name>/SKILL.md"]
    user --> u_exp["agents/<name>.md<br/>mode: subagent"]
    user --> u_plg["plugins/forge.ts<br/>（4 条 Hook + 原生 subagent 闭环）"]

    proj --> p_mcp["opencode.json(c)<br/>顶层 mcp.forge"]
    proj --> p_sk["skills/<name>/SKILL.md"]
    proj --> p_exp["agents/<name>.md<br/>mode: subagent"]
    proj --> p_plg["plugins/forge.ts"]
```

## 2. 安装与卸载

### 2.1 CLI 命令

```bash
# 用户级安装 / 卸载（默认 --scope user）
forge install --agent opencode
forge install --agent opencode --scope user
forge uninstall --agent opencode --scope user

# 项目级安装 / 卸载（作用于当前工作目录）
forge install --agent opencode --scope project
forge uninstall --agent opencode --scope project
```

| 能力项 | `--scope user`（相对 `$HOME` / `%USERPROFILE%`） | `--scope project`（相对项目根） |
|---|---|---|
| MCP 配置 | `.config/opencode/opencode.json`（存在 `opencode.jsonc` 时优先就地读写） | `.opencode/opencode.json`（存在 `opencode.jsonc` 时优先就地读写） |
| 指令托管块 | `.config/opencode/AGENTS.md` | 不写入（OpenCode 自动沿目录树读取 `AGENTS.md`） |
| Skills | `.config/opencode/skills/<name>/SKILL.md` | `.opencode/skills/<name>/SKILL.md` |
| Experts | `.config/opencode/agents/<name>.md` | `.opencode/agents/<name>.md` |
| Plugin（Hooks） | `.config/opencode/plugins/forge.ts` | `.opencode/plugins/forge.ts` |

- **原子校验**：任一目标文件校验失败（如 `opencode.json(c)` JSON/JSONC 损坏、存在未闭合块注释，或存在无托管标记的 `plugins/forge.ts`）时在写入前中止，返回退出码 `2` 且零落盘。

### 2.2 桌面端集成

- **Agent 选择器**：选中 `OpenCode`（第 5 位，路径提示 `~/.config/opencode`）。
- **集成总览（写入口）**：双列展示用户级与项目级状态，支持整套或单条安装、更新、卸载与覆盖更新。
- **Hooks / MCP / 技能 / 专家页（只读面）**：分别查看 4 条 Hook 配置头开关预览、顶层 `mcp.forge`（`OpenCode JSON`）配置片段与安装提示、Markdown 渲染及只读专家 `permissions` 拒绝块。

## 3. `opencode.json(c)` 兼容与顶层 `mcp.forge` 配置

Forge 向 `~/.config/opencode/opencode.json(c)` 或 `.opencode/opencode.json(c)` 的顶层 `"mcp"` 对象写入 `"forge"` 条目：

```json
{
  "provider": {
    "openai": { "options": { "baseURL": "https://api.example.com/v1" } }
  },
  "mcp": {
    "forge": {
      "type": "local",
      "command": ["/abs/path/to/forge", "mcp"]
    }
  }
}
```

- **`.jsonc` 优先就地读写**：同目录存在 `opencode.jsonc` 时，安装、卸载、状态读取、外部 MCP 扫描与 UI 展示均优先使用 `opencode.jsonc`；否则使用 `opencode.json`。
- **JSONC 读取与写回行为**：
  - 读取前剥离行注释 `//`、块注释 `/* ... */` 与对象/数组尾逗号，严格保留字符串字面量内的 `//` 与 `/*`（如 `https://...`）。
  - 存在未闭合块注释、非法语法、顶层非对象或 `mcp` 非对象时 fail-closed 返回错误并零写入。
  - **写回输出标准格式化 JSON（不保留手写注释）**，同时完整保留 `provider` 等顶层其余键及 `mcp.*` 第三方条目。
- **覆盖与保留**：安装策略为 `DuplicatePolicy::Overwrite`，仅更新或移除 `mcp.forge`，不写入 `environment.FORGE_HOME`。
- **同名冲突**：避免同时在用户级与项目级安装 `forge` MCP 服务，以免两级同名条目冲突。

## 4. 专家档案与只读 `permissions` 硬隔离

Forge 将专家档案输出至 `agents/<name>.md`，均附带 `mode: subagent`：

- **可写专家**（正本 `tools` 含 `write`、`edit`、`pwsh` 任一，如 `feature-builder`）：仅输出 `name`、`description`、`mode: subagent`，不输出 `tools:` 与 `permissions:` 块。
- **只读专家**（正本 `tools` 不含 `write`、`edit`、`pwsh`，如 `architect`、`code-reviewer`）：自动写入经 `opencode v2.7.0` 核销的 `permissions` 拒绝块，由宿主机械拦截写操作与 Shell 执行：

```yaml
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
```

- **MCP 白名单**：具体单个 `mcp__forge__*` 工具白名单仍由内核 `pre-tool-use` 统一裁决。
- **外部专家逆向纳管**：导入外部 OpenCode 专家时，识别 `permissions:` 列表块，含 `effect: deny` 时推导只读工具集（`read, grep, glob`），否则推导可写工具集（`read, grep, glob, edit, write, pwsh`）。

## 5. 一体化 `plugins/forge.ts` 与 4 条 Hook 开关

### 5.1 受管配置头

`plugins/forge.ts` 顶部包含由 Forge 幂等读写的受管 JSON 配置头（复用 `HooksShape::ManagedScript`）：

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

- **单条启停**：支持独立开关 4 条 Hook；当 4 项布尔值全部关闭时，内核自动物理删除对应作用域的 `plugins/forge.ts`。
- **Fail-closed 守卫**：
  - 同名 `plugins/forge.ts` 若缺少 `forge-studio:managed-hook:begin` / `end` 定界标记，安装与卸载均拒绝覆写或删除。
  - 配置头 JSON 损坏、缺少 `exe` 或 4 项 `hooks` 键不完整时，桌面端集成页显示 `未知`、Hooks 页标记 `不可用`，需核对或通过「覆盖更新」重建。

### 5.2 4 条 Hook 与原生 `subagent` 调度闭环

```mermaid
sequenceDiagram
    participant Main as OpenCode 主会话
    participant Plg as plugins/forge.ts
    participant Core as forge hook (Rust 内核)
    participant Sub as 原生 subagent

    Main->>Plg: execute.before (subagent)
    Plg->>Core: pre-tool-use (映射 subagent_type)
    Core-->>Plg: allow + updatedInput.prompt
    Note over Plg: 仅回写 prompt，不泄漏 subagent_type
    Plg->>Core: worker-start (callID = input.id)
    Core-->>Plg: additionalContext (worker-core.md)
    Plg->>Sub: 前置注入 worker-core.md + 简报
    Sub->>Plg: execute.before (forge_submit_task)
    Plg->>Core: pre-tool-use (parentID → session_id)
    Core-->>Plg: allow + 注入 session_id / cwd
    Sub-->>Plg: 返回结果
    Plg->>Core: execute.after → worker-stop (同一 callID)
    alt 子代理未调 submit_task 即退出 (decision: block)
        Plg->>Core: 二次调用 worker-stop 完成落账与释放槽位
    end
    Main-->>Plg: session.execution.succeeded (!parentID)
    Plg->>Core: stop
    alt 仍有待办任务 (decision: block)
        Plg->>Main: ctx.session.prompt({ sessionID, text: reason })
    end
```

| Hook 开关 | OpenCode 触发点 | 职责与内核命令 |
|---|---|---|
| `pre-tool-use` | `ctx.tool.hook("execute.before")` | 拦截 `forge_*`（含 Codemode）与原生 `subagent`，调 `forge hook pre-tool-use --agent opencode`；`forge_<name>` 映射为 `mcp__forge__<name>`，`subagent` 补充 `subagent_type = input.input.agent`；通过 `ctx.session.get` 识别子会话（`parentID` 存在时取 `session_id = meta.parentID`、`agent_id = input.sessionID`、`agent_type = meta.agent`）；收到 `deny` 立即抛错阻断并跳过 `worker-start`；`subagent` 收到 `updatedInput` 时仅回写 `input.input.prompt` |
| `worker-start` | `ctx.tool.hook("execute.before")`（原生 `subagent` 未被 `deny`） | 以 `callID`（`input.id`）为 `agent_id` 调 `forge hook worker-start --agent opencode` 登记槽位并存入内存 `startedWorkers`，将返回的 `additionalContext`（`worker-core.md`）前置拼接至 `input.input.prompt` |
| `worker-stop` | `ctx.tool.hook("execute.after")`（`startedWorkers` 命中 `input.id`） | 使用同一 `callID` 调 `forge hook worker-stop --agent opencode` 释放槽位；若首次返回 `decision: "block"`（子代理未调 `submit_task` 即退出），立即以相同入参二次调用 `worker-stop` 完成 `exited_without_submit` 落账 |
| `stop` | `ctx.event.subscribe({})`（`session.execution.succeeded`） | `setup()` 后台监听事件，经 `ctx.session.get` 确认主会话（`!meta?.parentID`）后调 `forge hook stop --agent opencode`；收到 `decision: "block"` 时调用 `ctx.session.prompt({ sessionID, text: reason })` 拉回主会话继续执行 |

## 6. 故障排查

| 现象 | 原因 | 处理方式 |
|---|---|---|
| MCP 工具缺失或服务冲突 | 两级同时配置了 `forge` MCP，或 `opencode.json(c)` 结构非法 | 仅保留单级 `forge` 配置；确认顶层 `mcp.forge` 为 `{"type":"local","command":[...]}` |
| 手写 `opencode.jsonc` 注释丢失 | Forge 写回配置文件时输出标准格式化 JSON | 属预期写回行为；如需保留注释，请避免通过 Forge 改写该文件或在写回前自行备份 |
| 安装/卸载提示 `opencode.json(c)` 损坏 | 目标文件含未闭合块注释 `/* ...`、非法 JSON 语法或顶层/`mcp` 非对象 | 修复目标文件语法后重新执行安装或卸载 |
| 安装/卸载提示非受管 `plugins/forge.ts` | 目标路径已存在不含 `forge-studio:managed-hook` 标记的文件 | 备份或移走原 `plugins/forge.ts` 后重新安装 |
| 桌面端集成页 Hook 显示 `未知` | `plugins/forge.ts` 配置头 JSON 损坏或缺少开关字段 | 核对顶部 JSON 格式，或在集成页点击「覆盖更新」重建 |
| 只读专家无法写入或执行命令 | 只读专家生成了 `permissions` 拒绝块（`edit`/`write`/`patch`/`shell` 为 `deny`） | 属预期隔离行为；需写权限时请派发可写专家（如 `feature-builder`） |
| 子代理未调用 `submit_task` 即退出但槽位未泄漏 | `execute.after` 收到 `decision: "block"` 后自动二次调用 `worker-stop` 完成落账 | 检查任务容器状态或 `resume.md` 后重新派发即可 |

## 7. 内置 agent、随包技能与读面（2027-01-01）

- **版本与读面**：本机 `opencode.exe` v2.7.0（`opencode --version`）。`opencode debug` 子命令只有 `agents` / `config` / `paths` / `heap-dump` 四个，没有 skills 读面。
- **内置 agent 全集**（`opencode debug agents`，JSON）：7 个，全部编译内置、磁盘不可见。
  - 可见 4 个，带 `description`：`build`（Build，primary）、`plan`（Plan，primary）、`general`（General，subagent）、`explore`（Explore，subagent）。
  - 隐藏 3 个，`hidden: true` 且无 `description`：`compaction`（Compaction）、`summary`（Summary）、`title`（Title）。官方 docs 明言这三个只做维护、不能被直接选择。
- **description 口径**：静态表 `assets/agent-builtin/opencode.toml` 的 4 条 description 与 `debug agents` 输出逐字一致。官方 docs Built-ins 表只列 4 个可见 agent，其 Purpose 列是文档改写（如 Build 写作「Default coding agent. Tools and access outside the workspace are allowed by default…」），不作依据。隐藏 3 个无 description，静态表要求非空且不编造，故不入表。
- **随包技能**：磁盘与配置源层面随包不带技能——`debug config` 只列 `~/.config/opencode` 一个配置源，没有 skills 目录；`debug paths` 也没有 skills 落点。编译内置层面有 2 条技能 `opencode`、`report`，由 `packages/core/src/plugin/skill.ts` 经 `skill://` URI 注册、不落盘；官方 docs skills 页把「Built-in skills」列为最低优先级来源。本机 v2.7.0 二进制内含两条 description 原文（各命中 2 次）与 14 处 `skill://` 字串。两条都收进静态表 `[[skills]]`。
- **`debug paths` 各落点**：data `~/.local/share/opencode`、cache `~/.cache/opencode`、config `~/.config/opencode`、state `~/.local/state/opencode`；log `~/.local/share/opencode/log`、repos `~/.local/share/opencode/repos`、db `~/.local/share/opencode/opencode.db`、bin `~/.cache/opencode/bin`。
- **接入形态**：`AgentDefinition.builtin` 只带静态表（`system_skills_dir: None`、`plugins: None`），形态同 Codex 的静态表部分；集成总览对 OpenCode 渲染第四筛片「OpenCode内置」与 6 条编译内置行，走查 `integration-opencode-rows` 守此态。

信息源：本机 `opencode.exe` v2.7.0 的 `debug agents` / `debug config` / `debug paths` 输出与二进制字串检索；[anomalyco/opencode tag v2.7.0 的 packages/core/src/plugin](https://github.com/anomalyco/opencode/tree/v2.7.0/packages/core/src/plugin)；官方 docs [agents](https://opencode.ai/docs/agents/) 与 [skills](https://opencode.ai/docs/skills/) 页。
