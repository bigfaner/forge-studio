# Antigravity hooks：与任务调度相关的契约

> 来源：[Antigravity Hooks 官方文档](https://antigravity.google/docs/hooks.md)。抓取日期 2026-12-14。本文全部为**文档所述**，本仓库未做 Antigravity 真机；文末列出待核实项。

## 1. 配置与执行模型

- 配置文件：工作区级 `.agents/hooks.json`、全局 `~/.gemini/config/hooks.json`、插件级 `hooks.json`。CLI 不加载 `~/.gemini/antigravity-cli/settings.json` 里的 hook；CLI 内可用 `/hooks` 查看已加载条目。
- 只支持 `command` 型：stdin 收 JSON，stdout 回 JSON，字段 camelCase；`timeout` 缺省 30 秒。
- 顶层是「hook 名 → 事件数组」的映射，每个 hook 可用 `enabled: false` 停用。事件数组里的元素形状取决于事件：带 `matcher` 的事件（如 `PreToolUse`、`PostToolUse`）是 `{ matcher?, hooks: [handler…] }` 组；无 matcher 的事件（`SessionStart`、`Stop`、`PreInvocation`）直接是 handler 数组（官方示例 `"SessionStart": [{ "type": "command", "command": "./scripts/init-env.sh" }]`）。
- 事件：`SessionStart`、`PreToolUse`、`PostToolUse`、`PreInvocation`、`PostInvocation`、`Stop`；**没有子代理启停事件**。

```json
{
  "forge-studio": {
    "PreToolUse": [{ "matcher": "call_mcp_tool|mcp_forge_.*|invoke_subagent", "hooks": [{ "type": "command", "command": "\"<forge>\" hook pre-tool-use --agent agy", "timeout": 10 }] }],
    "SessionStart": [{ "type": "command", "command": "\"<forge>\" hook worker-start --agent agy", "timeout": 10 }],
    "Stop": [{ "type": "command", "command": "\"<forge>\" hook stop --agent agy", "timeout": 10 }]
  }
}
```

## 2. 公共输入字段

| 字段 | 含义 |
|---|---|
| `conversationId` | 当前 agent 会话 UUID；子代理有自己的 `conversationId` |
| `rootConversationId` | 顶层会话 ID；子代理里不等于 `conversationId`（App v2.38.0+、CLI v1.5.22+） |
| `cwd` | **agent 的默认工作目录**，不是 hook 进程的工作目录；会话无工作区时为空 |
| `workspacePaths` | 挂载的工作区绝对路径 |
| `transcriptPath` | `<app_data_dir>/brain/<conversationId>/.system_generated/logs/transcript.jsonl` |
| `artifactDirectoryPath` | 会话产物目录 |
| `modelName`、`lastUserInput`、`hookEventName` | 模型名、最近一条用户输入、事件名 |

Studio 的用法：`conversationId ≠ rootConversationId` 即子代理会话；`cwd` 用于解析 `project_key`（为空时严格校验必然放行，须写 stderr 诊断）。

## 3. `PreToolUse`

- matcher 按工具名正则匹配；Studio 工具以 `call_mcp_tool`（懒加载）或 `mcp_forge_<tool>`（eager）出现，子代理派发工具为 `invoke_subagent`，入参 `Subagents[]`，每项含 `Prompt`、`Role`、`TypeName`、可选 `Workspace`。`Role` 的合法取值官方页未载明，Studio 示例里的 `"worker"` 仅为占位，待真机核实。
- 输出：

| 字段 | 作用 |
|---|---|
| `decision` | **可省，省略即 `allow`**（`{}` 也合法）；取值 `allow` / `auto_approve` / `deny` / `ask` / `force_ask` / `deny_unless_prior_grant` |
| `reason` | 决定说明 |
| `overwrite` | 浅合并进 `toolCall.args`（顶层合并）；改参时宿主在工具结果前附一条提示，列出被改的键 |
| `permissionOverrides` | 资源级权限覆盖 |

Studio 改写 `Subagents[].Prompt` 时须回填整个数组并保留每项的 `Role`、`TypeName`、`Workspace`。

## 4. `SessionStart` 与 `Stop`

- `SessionStart`：会话开始时触发一次；输出 `injectSteps[].systemMessage.systemMessage` 注入会话。注入的步骤留在历史里，内容不变时不要重复注入。
- `Stop`：

| 输出 | 效果 |
|---|---|
| `{"decision":"continue","reason":"..."}` | 不停止，重新进入执行循环；`reason` 作为 system message 注入会话 |
| `{"decision":"stop"}` 或 `continue` 以外任何值 | 停止 |
| 无输出 / `{}` / 超时 / 非零退出 / 非法 JSON | 停止（见第 5 节失败即放行） |

`Stop` 入参：

| 字段 | 含义 |
|---|---|
| `executionNum` | 本次执行尝试的序号 |
| `terminationReason` | `NO_TOOL_CALL`、`MAX_INVOCATIONS`、`MAX_FORCED_INVOCATIONS`、`MAX_TOKEN_BUDGET_EXCEEDED`、`ERROR`、`USER_CANCELED`、`TERMINAL_STEP_TYPE`、`TERMINAL_CUSTOM_HOOK`、`INJECTED_RESPONSE` |
| `fullyIdle` | 后台任务全部完成才为 `true` |
| `continuationActive` | 本轮已是 `Stop` 续接（`executionNum > 0`）；文档要求据此避免无限循环 |

`MAX_FORCED_INVOCATIONS` 说明宿主对强制继续有上限，次数未载明。

- `PostInvocation` 另有 `terminationBehavior: "force_continue"` / `"terminate"`，是 `Stop` 之外的第二个续跑入口；Studio 不用。

## 5. 失败即放行（文档）

用户级与工作区级 hook 的执行失败——二进制缺失、非零退出、超时、非法 JSON、`PreToolUse` 里无法识别的 `decision`——一律记日志并忽略，agent 按「hook 没有输出」继续。要让决定生效必须**退出码 0 + stdout 合法 JSON**。企业管理的 `PreToolUse` 例外，保持 fail-closed。

对 Studio：要拦停就必须退出码 0；所以 hook 子命令在任何失败路径上都以 0 退出、把诊断写到 stderr。这与「失败即放行」叠加后的净效果是——hook 自身崩溃等价于放行，不会卡住 agent。

## 6. 两宿主并排

| 维度 | Claude Code | Antigravity |
|---|---|---|
| 配置落点 | `settings.json` 的 `hooks` | `hooks.json`（工作区 `.agents/`、全局 `~/.gemini/config/`） |
| 会话标识 | `session_id`；子代理事件另带 `agent_id`/`agent_type` | `conversationId` / `rootConversationId` |
| 工作目录字段 | `cwd` | `cwd`（agent 默认目录，可为空） |
| 改工具入参 | `hookSpecificOutput.updatedInput`（整对象替换）+ `permissionDecision: "allow"` | `overwrite`（顶层浅合并），`decision` 可省 |
| 子代理启动注入 | `SubagentStart` → `additionalContext`（≤10,000 字符） | 子代理会话的 `SessionStart` → `injectSteps` |
| 子代理结束 | `SubagentStop`，可 `block` | 无独立事件；worker 会话的 `Stop` 分流 |
| 主会话放行 | 空输出 | `{"decision":"stop"}`（必填 `decision`） |
| 主会话续跑 | `{"decision":"block","reason"}` | `{"decision":"continue","reason"}` |
| 续跑标记 | `stop_hook_active` | `continuationActive` |
| 后台任务在途标记 | `background_tasks` | `fullyIdle=false` |
| 宿主续跑上限 | 不调工具 8 次；调工具无上限（实测） | 存在（`MAX_FORCED_INVOCATIONS`），次数未载明 |
| 失败语义 | 非 0/2 退出不阻塞；超时无决定 | 一律放行 |

## 7. 待核实（文档未载明）

- hook 命令进程的工作目录是否是 `hooks.json` 所在目录。
- `MAX_FORCED_INVOCATIONS` 的具体次数；`reason` 注入长度上限。
- `Stop` 放行写 `stop` 是否被接受（文档只约束非 `continue` 即放行）。
- 子代理会话是否触发 `SessionStart` 与 `Stop`；上下文压缩后是否再触发 `SessionStart`。
- `overwrite` 对 eager 注册的 MCP 工具与 `invoke_subagent.Subagents[].Prompt` 是否生效；附带的改参提示是否误导模型。
