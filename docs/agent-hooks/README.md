# agent-hooks：Claude Code 与 Antigravity 的 hook 契约

> 面向 Forge Studio 任务调度（[task-dispatch](../../.forge/specs/task-dispatch/spec.md)）用到的宿主 hook 事件。每份文档标注「文档」（官方页面所述）与「实测」（本仓库 spike 真机结果），并附来源 URL 与抓取日期。

- [claude-code.md](claude-code.md)：`PreToolUse` 改参、`SubagentStart` 注入、`Stop`/`SubagentStop` 的继续与停止、连续拦停上限、失败语义。
- [antigravity.md](antigravity.md)：`PreToolUse.overwrite`、`SessionStart` 注入、`Stop` 的 `continue`/`stop`、失败即放行、两宿主并排对照。

## 来源

| 宿主 | 来源 | 抓取日期 | 实测版本 |
|---|---|---|---|
| Claude Code | [Hooks reference](https://code.claude.com/docs/en/hooks) · [Hooks guide](https://code.claude.com/docs/en/hooks-guide) · [Agent SDK hooks](https://code.claude.com/docs/en/agent-sdk/hooks) | 2026-12-14 | 2.1.346，Windows，无头 `claude -p` |
| Antigravity | [Hooks](https://antigravity.google/docs/hooks.md) | 2026-12-14 | 未真机 |

本地实测记录（不入 git）：

- [spikes/claude-hook-stop-mechanics](../../.forge/spikes/claude-hook-stop-mechanics/README.md)：`Stop` 触发时机、拦停上限、前台/后台 subagent、超时与放行形式。
- [spikes/claude-hook-agent-prompt](../../.forge/spikes/claude-hook-agent-prompt/README.md)：`PreToolUse` 改写 `Agent` 首条 prompt、权限模式、长度、与 `SubagentStart` 并存。
- [spikes/claude-hook-updated-input](../../.forge/spikes/claude-hook-updated-input/README.md)：`updatedInput` 对 MCP 工具生效、超时后自填值原样到达。
- [spikes/claude-hook-mcp-tool](../../.forge/spikes/claude-hook-mcp-tool/README.md)：各事件可用性、`SubagentStop` 返回内容会让子代理继续。

## 一张表看懂「继续」与「停止」

| | Claude Code `Stop` | Antigravity `Stop` |
|---|---|---|
| 让主 agent 继续 | `{"decision":"block","reason":"<非空>"}`（退出码 2 等价；`additionalContext` 也会续跑） | `{"decision":"continue","reason":"..."}`，退出码 0 |
| 让主 agent 停止 | 空输出、`{}`、省略 `decision` | `{"decision":"stop"}`（或 `continue` 以外任何值） |
| 失败/超时 | 非 0/2 退出或超时 → 停止 | 任何执行失败 → 停止 |
| 已在续跑中的标记 | `stop_hook_active` | `continuationActive` |
| 后台任务在途 | `background_tasks` | `fullyIdle=false` |
| 宿主续跑上限 | 不调工具 8 次；每轮调工具则无上限（实测） | 存在，次数未载明 |

## 对调度设计的约束

- 续跑由 hook 自己守预算：每次 `Stop` 至多拦停一次，两次拦停之间必须有新进展；worker 在途一律放行（并发名额占满即放行）。不能依赖宿主上限。
- 放行输出必须真的「空」：Claude Code 上任何 `additionalContext` 都会让 agent 继续；Antigravity 上必须显式 `decision: "stop"`。
- 诊断只走 stderr；stdout 只放决定 JSON。
- 续接标记不作放行判据：`stop_hook_active`（Claude Code）与 `continuationActive`（Antigravity）都从第一次被拦起恒为真，调工具也不复位；「见真就放行」等于一个会话最多拦一次。官方建议检查它，针对的是「拦一次补个动作就收工」的 hook。
- 身份字段：Claude Code 靠 `agent_id`/`agent_type` 区分主会话与子代理，Antigravity 靠 `rootConversationId ≠ conversationId`。
