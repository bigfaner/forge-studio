# Codex 调度配置与 Hook 契约使用说明

> 面向人群：安装并启用 Codex 调度的开发者、维护 `run-tasks` 技能的作者、接入或排查 `forge hook --agent codex` 的开发者。
> 上游调度工具与统一回执形制见 [../../task-dispatch/design/api-usage.md](../../task-dispatch/design/api-usage.md)；Codex 基础安装与启动器见 [../../codex-install/design/api-usage.md](../../codex-install/design/api-usage.md)。

## 0. 端到端数据流总览

```mermaid
sequenceDiagram
    participant U as 开发者
    participant M as Codex 主会话
    participant H as forge hook --agent codex
    participant W as Codex 专家子代理
    participant D as forge-dispatch / forge.db

    U->>M: 发起「调度 <容器>」
    M->>H: PreToolUse(mcp__forge__claim_task)
    H-->>M: updatedInput 并入 session_id(codex:...) · cwd
    M->>D: claim_task → 绑定会话 · 返回极简回执
    M->>W: spawn_agent(agent_type=<expert>, message="forge-dispatch: ...")
    Note over M,H: hooks.json matcher 仅限 mcp__forge__.*，不拦截 collaborationspawn_agent
    W->>H: SubagentStart(session_id · agent_id · agent_type · cwd)
    H->>D: worker_start_merged 对账 cwd · 拼装纪律+简报/处置提示词
    alt 合并文本 <= 8,000 字符
        H-->>W: additionalContext 内联全文
    else 合并文本 > 8,000 字符
        H->>D: 原子落盘 TASK_DIR/dispatch-brief.md（或 triage-prompt.md）
        H-->>W: additionalContext 注入纪律 + 必读绝对路径
    end
    W->>H: PreToolUse(mcp__forge__submit_task)
    H-->>W: updatedInput 并入 session_id · cwd · agent_id · agent_type
    W->>D: submit_task → 四道门结算
    W-->>H: 未结算欲退 → SubagentStop 返回 decision=block 拦停一次
    M->>H: 主会话结束回合 → Stop 触发 claim_step
    H-->>M: 命中下张任务/处置/收尾 → decision=block + 原样回执
```

---

## 1. `hooks.json` 配置契约

### 1.1 落点与作用域

通过 `forge install --agent codex [--scope user|project]` 与 `forge uninstall --agent codex [--scope user|project]` 管理：

| 作用域 | 目标路径 |
|---|---|
| 用户级（`--scope user`，默认） | `~/.codex/hooks.json` |
| 项目级（`--scope project`） | `<项目>/.codex/hooks.json` |

### 1.2 写入结构（4 条命令型 Hook）

在顶层 `"hooks"` 对象下写入 4 个事件键，每项为 group 数组（`timeout` 固定 `10` 秒）：

```json
{
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "mcp__forge__.*",
        "hooks": [
          {
            "type": "command",
            "command": "\"/abs/path/to/forge\" hook pre-tool-use --agent codex",
            "timeout": 10
          }
        ]
      }
    ],
    "SubagentStart": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "\"/abs/path/to/forge\" hook worker-start --agent codex",
            "timeout": 10
          }
        ]
      }
    ],
    "SubagentStop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "\"/abs/path/to/forge\" hook worker-stop --agent codex",
            "timeout": 10
          }
        ]
      }
    ],
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "\"/abs/path/to/forge\" hook stop --agent codex",
            "timeout": 10
          }
        ]
      }
    ]
  }
}
```

### 1.3 安装、幂等与卸载规则

- **前置合法性校验（fail-closed 零落盘）**：整条 `forge install --agent codex` 在写入任何文件（含 `config.toml`、`AGENTS.md`、skills、agents）前先校验目标 `hooks.json`：
  - 文件不存在、空文件或纯空白文件按 `{}` 处理。
  - 非空非法 JSON、顶层非对象、或 `"hooks"` 非对象时立即报错退出，**不写入任何文件**。
- **按命令特征幂等识别**：以 `command` 包含 `hook <entry> --agent codex` 识别本应用条目（不绑死 `forge` 绝对路径）；移动 `forge` 二进制路径后重装仍原位替换，不产生重复条目。
- **保留非 Forge 内容**：`hooks.json` 中已有其他事件键、或同事件下非 Forge 的 group 条目，在安装与卸载后 JSON 语义保持不变。
- **卸载落态**：
  - 仅移除本应用 4 条 hook 条目；某事件数组清空后移除该事件键。
  - 若 `"hooks"` 下已无其余条目，写回 `{"hooks":{}}`（不删除用户文件）。
  - 目标 `hooks.json` 不存在或不含本应用条目时返回 `Absent`，不创建也不改写文件。
- **Hook 信任闸（`/hooks`）**：Codex 对非托管本地/项目 `hooks.json` 按内容哈希审查信任。安装成功后 stdout 提示用户在 Codex 交互界面执行一次 `/hooks` 确认信任；`forge codex` 启动器不默认注入 `--dangerously-bypass-hook-trust`。

---

## 2. `forge hook <entry> --agent codex` 四入口契约

### 2.1 公共约定

- **命令形态**：`forge hook <pre-tool-use|worker-start|worker-stop|stop> --agent codex`。
- **传输方式**：stdin 接收宿主传入的单条 JSON 对象；stdout 输出宿主 JSON 信封或为空（放行）。
- **退出码恒为 `0`**：任何 JSON 解析失败、必填字段缺失、对账失败或运行期异常，进程退出码恒为 `0`，诊断信息写 stderr（带 `forge hook: ` 前缀），stdout 严格为空（不留半截 JSON）。
- **会话前缀**：统一写入 `codex:<session_id>`。

### 2.2 `pre-tool-use`（`PreToolUse`）

- **stdin 必填字段**：`session_id`、`tool_name`（其余常用字段：`cwd`、`agent_id`、`agent_type`、`tool_input`）。
- **命中 `mcp__forge__*`（主会话示例）**：
  ```json
  // stdin
  {
    "session_id": "sess-01",
    "cwd": "/repo/forge-studio",
    "tool_name": "mcp__forge__claim_task",
    "tool_input": {
      "slug": "codex-dispatch",
      "session_id": "forged-by-model"
    }
  }
  ```
  ```json
  // stdout（保留原 tool_input 其余字段，强制覆盖 session_id 与 cwd）
  {
    "hookSpecificOutput": {
      "hookEventName": "PreToolUse",
      "permissionDecision": "allow",
      "updatedInput": {
        "slug": "codex-dispatch",
        "session_id": "codex:sess-01",
        "cwd": "/repo/forge-studio"
      }
    }
  }
  ```
- **命中 `mcp__forge__*`（子代理示例）**：输入带 `agent_id` 与 `agent_type` 时，`updatedInput` 额外强制覆盖 `agent_id` 与 `agent_type`：
  ```json
  // stdout
  {
    "hookSpecificOutput": {
      "hookEventName": "PreToolUse",
      "permissionDecision": "allow",
      "updatedInput": {
        "slug": "codex-dispatch",
        "local_id": "1.1",
        "result": "success",
        "session_id": "codex:sess-01",
        "cwd": "/repo/forge-studio",
        "agent_id": "sub-9a",
        "agent_type": "feature-builder"
      }
    }
  }
  ```
- **不拦截 `collaborationspawn_agent` 与任何非 Forge 工具**：`hooks.json` 的 `PreToolUse` `matcher` 严格限定为 `"mcp__forge__.*"`，运行期不会触发 `forge hook` 进程；`normalize` 层对非 `mcp__forge__*` 工具默认归为 `PassThrough`（stdout 为空），仅作防御兜底（绝不读取或改写加密 `tool_input.message`）。

### 2.3 `worker-start`（`SubagentStart` — 合并注入 + 8,000 字符防截断）

- **stdin 必填字段**：`session_id`、`agent_id`、`agent_type`、`cwd`。
  ```json
  // stdin
  {
    "session_id": "sess-01",
    "agent_id": "sub-9a",
    "agent_type": "feature-builder",
    "cwd": "/repo/forge-studio"
  }
  ```
- **分支与输出契约**：

| 场景 | 副作用 | stdout |
|---|---|---|
| 编码在途尝试匹配专家或 `forge-worker`，合并正文 `<= 8,000` 字符 | 幂等记 `attempt.worker_started`（同 `agent_id` 重复触发不重写） | `{"hookSpecificOutput":{"hookEventName":"SubagentStart","additionalContext":"<恒定纪律>\n\n---\n\n<任务简报>"}}` |
| 编码在途尝试匹配，合并正文 `> 8,000` 字符 | 原子写运行时 `TASK_DIR/dispatch-brief.md`；幂等记 `attempt.worker_started` | `{"hookSpecificOutput":{"hookEventName":"SubagentStart","additionalContext":"<恒定纪律>\n\n---\n\n<必先读取 TASK_DIR/dispatch-brief.md 指令>"}}` |
| 容器处置待提交且 `agent_type == "triage-analyst"` | 幂等记 `triage.analyst_dispatched`（同一次处置仅记一次）；超 8,000 字符原子写 `TASK_DIR/triage-prompt.md` | `{"hookSpecificOutput":{"hookEventName":"SubagentStart","additionalContext":"<完整处置提示词 或 必读路径指令>"}}`（不含编码纪律） |
| `cwd` 解析的 `project_key` 与绑定容器不一致 | 无写库、无落盘，stderr 输出诊断 | 空（放行） |
| 非匹配子代理类型 | 容器恰 1 条在途尝试时记 `attempt.agent_type_mismatch`；多条时不猜测并写 stderr | 空（放行） |
| 无活跃绑定且 `(codex:<session_id>, agent_id)` 回落 `attempt` 流无命中 | 无 | 空（放行） |

- **解绑回落**：主会话调用 `stop_task_loop`（写 `run.driver_detached`）后，已绑定的在途 worker 再次触发 `SubagentStart` 时，内核按 `(codex:<session_id>, agent_id)` 回落 `attempt` 流定位原容器，继续完成 `cwd` 对账与合并注入。

### 2.4 `worker-stop`（`SubagentStop`）

- **stdin 必填字段**：`session_id`、`agent_id`（可选：`agent_type`、`cwd`、`stop_hook_active`）。
- **定位顺序**：优先按 `(codex:<session_id>, agent_id)` 查 `attempt` 流（不依赖活跃绑定）；未命中时若活跃绑定容器恰有 1 条未结算在途尝试，按单尝试回落（多条在途尝试时不猜测、放行并写 stderr 诊断）。
- **输出契约**：
  - 首次未结算：记 `attempt.submit_reminded`，返回拦停信封：
    ```json
    {
      "decision": "block",
      "reason": "任务 codex-dispatch/1.1 尚未结算，请勿直接结束回合。完成目标请调用 submit_task(slug=\"codex-dispatch\", local_id=\"1.1\", result=\"success\", ...)；受阻请按三步（提交已过门改动 → 写 resume.md → result=\"blocked\"）结算后再结束（字段填写细则见 submit-task 技能）。"
    }
    ```
  - 二次未结算：记 `attempt.worker_stopped(settled=false, exited_without_submit=true)`，stdout 为空（放行）。
  - 已结算或非本应用在途尝试：已结算记 `attempt.worker_stopped(settled=true)`，stdout 为空（放行）。

### 2.5 `stop`（`Stop`）

- **stdin 必填字段**：`session_id`（可选：`cwd`、`stop_hook_active`）。
- **输出契约**：
  - 命中活跃 task-loop 绑定且 `claim_step` 返回 `claimed` / `triage_required` / `no_claimable_tasks`（或新触发 `awaiting_human` / `schedule_blocked` 且在拦停预算内）：
    ```json
    {
      "decision": "block",
      "reason": "<单源 render_claim_receipt 渲染的纯文本回执>"
    }
    ```
  - 命中 `concurrency_limit_reached`（worker 在途）、`triage_in_progress`、未绑定会话或超拦停预算：stdout 为空（放行）。

---

## 3. 配套 MCP 与技能契约

### 3.1 `ERR_SESSION_CONTEXT_MISSING` 错误信封

当 `claim_task`、`stop_task_loop`、`submit_triage`、`submit_task`、`review_task_ac` 未收到 hook 注入的 `session_id` 时返回：

```json
{
  "code": "ERR_SESSION_CONTEXT_MISSING",
  "message": "缺少 hook 注入的会话上下文（session_id / cwd）",
  "hint": "请先运行 forge install --agent claude（或 agy / codex）安装 hook 并重启会话；不要手填或猜测 session_id"
}
```

### 3.2 `run-tasks` 技能派发映射

回执 `下一步：` 中的宿主无关伪代码 `Agent(type=<type>, prompt=<prompt>)` 在 Codex 下的真实派发映射：

- `spawn_agent(agent_type=<type>, message=<prompt>)`（派发后按需用 `wait_agent` 等待结果）。

---

## 4. 从安装到第一次自动步进（最短路径）

1. 执行 `forge install --agent codex --scope user`（或 `--scope project`），写入 `config.toml`、`AGENTS.md`（用户级）、技能、18 份专家 `.toml` 与 `hooks.json`。
2. 启动 Codex（`forge codex` 或 `codex`），在交互界面执行一次 `/hooks` 确认信任本应用写入的 `hooks.json`。
3. 在对话中发起「调度 `<容器>`」：主会话调用 `claim_task` 绑定会话并领取首张任务，按回执执行 `spawn_agent(agent_type=..., message="forge-dispatch: ...")`。
4. 子代理启动触发 `SubagentStart`，通过 `additionalContext` 一次性收到恒定纪律 + 任务简报（超 8,000 字符自动落盘 `TASK_DIR/dispatch-brief.md` 并注入必读路径）。
5. 子代理完成工作后调用 `submit_task`（`PreToolUse` 自动注入 `codex:<session_id>`、`cwd`、`agent_id`、`agent_type`）结算并结束；未结算欲退会被 `SubagentStop` 拦停一次。
6. 主会话结束本轮响应触发 `Stop`，自动步进领取下一张任务或给出内联收尾指引。
