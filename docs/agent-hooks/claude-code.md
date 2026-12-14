# Claude Code hooks：与任务调度相关的契约

> 来源：[Hooks reference](https://code.claude.com/docs/en/hooks)（含 [Stop decision control](https://code.claude.com/docs/en/hooks#stop-decision-control)、[PreToolUse decision control](https://code.claude.com/docs/en/hooks#pretooluse-decision-control)）、[Hooks guide · Stop hook hits the block cap](https://code.claude.com/docs/en/hooks-guide#stop-hook-hits-the-block-cap)、[Agent SDK hooks · Hook timeout](https://code.claude.com/docs/en/agent-sdk/hooks#hook-timeout)。抓取日期 2026-12-14；实测版本 Claude Code 2.1.346（Windows，无头 `claude -p`）。
> 本文只收录 Forge Studio 调度（task-dispatch）用到的事件与字段。「文档」指官方页面所述，「实测」指本仓库 spike 的真机结果。

## 1. 配置与执行模型

- 配置在 `settings.json` 的 `hooks` 键：`~/.claude/settings.json`（用户级）、`.claude/settings.json`（项目级）；各级条目合并而非替换。
- 条目三层：事件 → matcher 组（工具名正则，`mcp__forge__|^Agent$|^Task$`）→ handler。Studio 用 command 型：`{ "type": "command", "command": "...", "timeout": 10 }`。
- 输入经 stdin（JSON），输出经 stdout（JSON）；诊断走 stderr。`timeout` 到点按「无决定」处理。
- 文档：settings 里的 hook 在子代理内同样触发，工具事件入参带 `agent_id`、`agent_type`。

## 2. 公共输入字段（文档）

| 字段 | 含义 |
|---|---|
| `session_id` | 会话标识；子代理内触发时与主会话相同（实测） |
| `agent_id` / `agent_type` | 子代理或 teammate 内触发时出现；主会话不出现 |
| `cwd` | hook 被调用时的工作目录 |
| `transcript_path` | 会话 JSONL 路径；异步写入，可能滞后于当前回合 |
| `permission_mode` | `default` / `plan` / `acceptEdits` / `auto` / `dontAsk` / `bypassPermissions`（Manual 档报 `default`） |
| `hook_event_name` | 事件名 |
| `prompt_id`、`effort`、`scratchpad_dir` | 遥测关联、推理档位、草稿目录 |

Studio 的用法：`--agent` 映射出会话号前缀后与 `session_id` 拼成 `claude-code:<id>`；`agent_id` 只在子代理事件里出现，这是「派发工具只接受主会话发起」守卫的依据。

## 3. `PreToolUse`（文档 + 实测）

决定放在 `hookSpecificOutput` 里（旧的顶层 `decision`/`reason` 已弃用）：

| 字段 | 作用 |
|---|---|
| `permissionDecision` | `allow` / `deny` / `ask` / `defer`；多 hook 冲突时 `deny` > `defer` > `ask` > `allow` |
| `permissionDecisionReason` | `deny` 给模型看；`ask` 给用户看 |
| `updatedInput` | **替换整个** `tool_input`，必须回填全部未改字段；权限规则按改写后的输入评估 |
| `additionalContext` | 随工具结果加入上下文 |

- 退出码 2 等价于 `deny`，stderr 作为拒绝理由；其他非 0/2 退出码按失败处理（不阻塞）。
- 实测（[claude-hook-updated-input](../../.forge/spikes/claude-hook-updated-input/README.md)、[claude-hook-agent-prompt](../../.forge/spikes/claude-hook-agent-prompt/README.md)）：
  - command 型 hook 的 `updatedInput` 对 MCP 工具生效，覆盖模型自填的同名参数；子代理发起的调用同样触发。
  - 内置子代理派发工具真实名为 `Agent`（`Task` 为别名），入参含 `description`、`prompt`、`run_in_background`，`subagent_type`/`model` 由模型显式填时才出现。
  - `allow` + 完整 `updatedInput.prompt` 在 `auto` / `acceptEdits` / `manual` / `bypassPermissions` 四种权限模式都生效；14,868 字符无截断；与 `SubagentStart` 注入可并存。
  - 第三方网关下 `auto` 模式若不返 `permissionDecision: "allow"`，`Agent` 调用会被拒收（`auto_mode_unchecked`）。
  - hook 超时后模型自填的参数原样到达服务端。

## 4. `SubagentStart`（文档 + 实测）

- 不能拦截；退出码 2 只把 stderr 给用户，子代理照常启动。
- `hookSpecificOutput.additionalContext` 作为 system reminder 加在子代理上下文开头、先于首条 prompt。
- 实测：注入生效，子代理能复述；入参带 `agent_id`、`agent_type`，与 `PreToolUse` 同 `session_id`。

## 5. `Stop` 与 `SubagentStop`

### 5.1 决定（文档）

| 输出 | 效果 |
|---|---|
| `{"decision":"block","reason":"<非空>"}` | 不停止，`reason` 告诉模型为何继续 |
| 退出码 2 | 同上，stderr 作为理由 |
| `hookSpecificOutput.additionalContext` | **也会让对话继续**（非错误反馈）；显示为 `Stop hook says: ...` |
| 省略 `decision`、空输出、`{}` | 允许停止 |
| `continue: false` | 结束当前回合，优先于退出码 2 |
| 超时（v2.1.273+） | 按无决定处理，即停止 |

`SubagentStop` 同一套形状：`block` 让子代理继续。

### 5.2 连续拦停上限（文档 + 实测）

- 文档：两轮之间模型**没有调用任何工具**时，连续拦停 8 次后宿主覆盖下一次 block 并结束回合；环境变量 `CLAUDE_CODE_STOP_HOOK_BLOCK_CAP` 可调高；建议脚本检查入参 `stop_hook_active`，为 `true` 时提前退出。
- 实测（[claude-hook-stop-mechanics](../../.forge/spikes/claude-hook-stop-mechanics/README.md)）：

| 情形 | 结果 |
|---|---|
| 空输出 / `{}` / 退出码 1 / 超时 | 触发 1 次，主 agent 停止 |
| 拦 1 次再放行 | 照 `reason` 继续；第 2 次 `stop_hook_active=true`，仍可拦 |
| 每轮拦停、不调工具 | 连续 8 次后强制结束；第 9 次 hook 仍被调用但决定不生效 |
| 每轮拦停、每轮调一次工具 | **无上限**：12 次全部生效；失控样本 100+ 次 |
| 前台派发 subagent | 在途期间主会话 `Stop` 不触发 |
| 后台派发（`run_in_background`） | 主 agent 结束回合时触发，入参 `background_tasks=1`；子代理结束后宿主自动唤醒主会话再触发一次 |

### 5.3 入参（实测）

`stop_hook_active`、`last_assistant_message`、`background_tasks`、`session_crons`、`permission_mode`、`model`、`context_window`、`effort`、`transcript_path`、`cwd`、`prompt_id`。`SubagentStop` 另带 `agent_id`、`agent_type`、`agent_transcript_path`。

## 6. 失败语义与长度上限（文档）

- 退出码 0：成功；2：阻塞；其他：非阻塞错误，动作照常进行（除非 handler 配了 `onFailure: "block"`，该字段对 `Stop`/`SubagentStop` 无效）。
- stdout 只能放 JSON 对象，其他文本会让 JSON 失效。
- `additionalContext`、`systemMessage` 与纯 stdout 单字段上限 10,000 字符；超出时存为文件并以路径 + 前 2,000 字符预览替代。任务简报走 `PreToolUse.updatedInput.prompt`，不受此限（实测 14.8k 完整送达）。

## 7. 对 Studio `forge hook` 的直接约束

- 放行分支输出空字符串；拦停分支只输出 `{"decision":"block","reason":...}`；诊断一律走 stderr。
- `SubagentStop` 放行同样必须输出空——任何 `additionalContext` 都会让子代理继续（实测子代理侧连续拦 10 次才被压住）。
- 防 Stop 风暴只能靠 hook 自己的拦停预算：宿主上限只拦「不调工具」的空转，每轮调工具的循环无上限。
- 不要据 `stop_hook_active=true` 提前放行，它不限制再次拦停；Studio 的放行判据是并发名额与「两次拦停之间有新进展」。
