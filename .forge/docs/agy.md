# Antigravity CLI（agy）特性与能力

> 依据 Google Antigravity 官方文档整理，取数日期 2026-12-13。每节末列出信息源。
> 内置项、插件清单字段与同名优先级的取证日期为 2026-12-29，版本为 `agy 1.6.5` / Antigravity App `44.9.1`。
> 文档中的版本号是官方标注的最低版本（CLI 为 `v1.5.x`，App 为 `v2.xx.x`）。
> 任一文档页在去掉末尾斜杠后加 `.md` 即得 Markdown 原文（如 `https://antigravity.google/docs/hooks.md`；带上末尾斜杠会 404）；全量索引见 [llms.txt](https://antigravity.google/llms.txt)。

## 1. 定位

- `agy` 与 Antigravity App 运行同一个 agent，共用同一套定制目录与凭据，差异只在宿主形态。
- 三种使用形态：交互式 TUI、无头模式（`-p`）、ACP 服务（`agy acp`，供编辑器接入）。
- 安装：`irm https://antigravity.google/cli/install.ps1 | iex`，Windows 默认落在 `%LOCALAPPDATA%\agy\bin`；macOS/Linux 为 `~/.local/bin/agy`。

```mermaid
flowchart TB
    agy["agy"] --> tui["交互式 TUI"]
    agy --> p["无头模式 -p<br/>text / json / stream-json"]
    agy --> acp["ACP 服务<br/>agy acp"]
    agy --> sub["管理子命令<br/>mcp · plugin · agents · models<br/>conversations · remote-control · usage"]
    tui & p & acp --> custom["共享定制层<br/>skills · rules · agents · hooks · MCP · plugins"]
    tui & p & acp --> perm["权限与沙箱<br/>执行模式 · allow/ask/deny · 终端沙箱"]
```

信息源：[Feature overview](https://antigravity.google/docs/features/)、[Get started](https://antigravity.google/docs/getting-started/)

## 2. 交互式 TUI

- **提示框**：Enter 提交，Esc 中断或关闭面板；多行输入用 Shift+Enter / Ctrl+J；Ctrl+G 在 `$EDITOR` 里编辑提示。
- **`@` 提及**：引用文件与目录（只传路径，不贴内容）；提示以 `@<子代理名>` 开头可直接给该子代理发消息。
- **粘贴媒体**：图片（PNG、JPEG、GIF、WebP、BMP、TIFF、SVG）与视频（MP4、MOV、WebM、AVI）。
- **渲染**：内联模式或全屏 alt-screen 模式（`altScreenMode`）。
- **快捷键**：`~/.gemini/antigravity-cli/keybindings.json` 可改；`cli.exit`、`cli.escape`、`cli.enter` 三个不可禁用。

常用键位：

| 键 | 作用 |
|---|---|
| Shift+Tab | 循环执行模式 `default` → `accept-edits` → `auto` → `plan` |
| Ctrl+O | 展开或折叠工具调用细节 |
| Ctrl+R | 打开产物评审面板 |
| Alt+J | 跳到下一个等待批准的子代理 |
| Ctrl+K | 快速批准当前待批动作 |
| Alt+S | 全屏打开 swarm 看板 |
| F5 / F6 | 语音听写 / 语音对话 |
| Esc ×2 | 空提示时打开 transcript 模式（`v1.5.19+`） |

信息源：[CLI settings and tips](https://antigravity.google/docs/cli/using/)、[Prompting and interaction](https://antigravity.google/docs/cli/prompting/)、[Mentions and quoting](https://antigravity.google/docs/at-mentions/)

## 3. 斜杠命令

完整表见官方参考，按类别归纳：

| 类别 | 命令 |
|---|---|
| 会话 | `/clear`、`/resume`（`/switch`）、`/rewind`（`/undo`）、`/fork`（`/branch`）、`/compact`、`/rename` |
| 模型与配置 | `/model`、`/effort`、`/config`（`/settings`）、`/keybindings`、`/permissions`、`/statusline`、`/title` |
| 定制管理 | `/skills`、`/agents`、`/mcp`、`/hooks`、`/plugin`、`/agy-customizations` |
| 任务与调度 | `/tasks`、`/schedule`、`/goal` |
| 推理与多 agent | `/plan`、`/grill-me`、`/boost`、`/swarm`、`/teamwork`、`/run-workflow` |
| 浏览器 | `/browser` |
| 工具 | `/diff`、`/artifact`、`/codesearch`（`/cs`）、`/context`、`/btw`、`/copy`、`/add-dir`、`/open` |
| 账号 | `/login`、`/logout`、`/usage`（`/quota`）、`/credits`、`/changelog`、`/feedback` |
| 其它 | `/remote-control`、`/voice`（`/record`）、`/help`、`/exit`（`/quit`） |

- 技能会自动变成斜杠命令：`skills/<name>/SKILL.md` 即 `/<name>`，新增后需 `/skills reload` 或新开会话。
- `/automation` 只在 App 上有，CLI 用 `/schedule` 或系统定时器调 `agy -p`。
- **`/goal`**：进入目标模式，agent 想提前结束时被拦截并要求自查，直到目标完成或被取消；同一会话同时只有一个。
- **`/schedule`**：会话内的单次定时器或 cron 循环，到点以高优先级通知唤醒 agent；不阻塞对话。
- **`/btw`**：后台问旁路问题，不打断主对话。

信息源：[CLI commands](https://antigravity.google/docs/cli/reference/)、[Goal command](https://antigravity.google/docs/commands/goal/)、[Schedule command](https://antigravity.google/docs/commands/schedule/)、[Skills](https://antigravity.google/docs/skills/)

## 4. 会话管理

- **工作区隔离**：会话历史按启动目录归属，只显示和恢复当前仓库的会话。
- **恢复**：`/resume`、`/resume <id 或唯一前缀>`、`agy -c`、`agy --conversation <id>`。
- **分叉**：`/fork` 把当前历史复制成新会话并切过去，可带 `<project_id>` 分叉到另一个项目；只分叉对话，不分叉 Git 工作树；无头模式不可用。
- **回退**：`/rewind` 回退对话并**同时撤销之后的文件改动**；transcript 模式里的回退只动对话。
- **压缩**：`/compact` 把历史摘要成检查点，可后接指令继续。
- **磁盘管理**：

| 子命令 | 作用 |
|---|---|
| `agy conversations list` | 列出会话、占用空间、是否活跃 |
| `agy conversations clean` | 按时间、体积或 ID 删除，支持 `--dry-run`、`--keep-recent`、`--yes` |
| `agy conversations compact` | 离线压缩闲置会话库，原文件留作备份，可 `--undo` |

- **项目**：无参数启动落在 `default-cli-project`；`--project=<id>` 指定项目，`--new-project` 新建，`--add-dir` 追加目录。

信息源：[Managing conversations](https://antigravity.google/docs/cli/conversations/)、[Fork conversations](https://antigravity.google/docs/fork/)、[Projects](https://antigravity.google/docs/projects/)

## 5. 产物与变更评审

- **产物**：实现计划、代码 diff、架构图、媒体文件。
- **`/artifact`**（Ctrl+R）：清单式审批，`y`/`n` 单个批准或拒绝，Shift+A / Shift+R 批量；详情视图可按 `c` 加行内评论、按 `m` 切换 mermaid 渲染（Kitty 图像、ASCII、源码）。
- **`/diff`**：查看工作区改动、提交历史、每一轮 agent 的改动，可逐行评论。
- **`artifactReviewPolicy`**：`asks-for-review`（默认）、`agent-decides`、`always-proceed`。

信息源：[Reviewing artifacts](https://antigravity.google/docs/cli/artifacts/)、[CLI commands](https://antigravity.google/docs/cli/reference/)

## 6. 子代理与多 agent

- **内置子代理**：`research`、`browser`、`image-generator`、`self`。
- **自定义子代理**：`.agents/agents/<name>/agent.md` 或 `~/.gemini/config/agents/<name>/agent.md`（每位专家一个目录，文件名固定 `agent.md`；App 的 Agents 面板与 CLI 同一布局，2026-12-13 真机核对），YAML frontmatter 含 `name`、`description`、`tools`、`model`（`inherit`/`flash`/`pro`）、`commandExecutionPolicy`、`mainAgent`、`subagent`。
- **生命周期**：running → idle（收到消息可唤醒）→ killed；嵌套上限 10 层；子代理继承父 agent 的权限范围。
- **`/agents` 面板**：监控与终止子代理、查看其完整推理日志、切换主 agent。
- **编排器**：
  - `/boost`：难问题的迭代实现、挑战、修复流水线（付费计划）。
  - `/swarm`：按文件或模块拆给多个 worker 加一个 verifier，共享消息板。
  - `/teamwork`：长周期多里程碑项目，带里程碑审计门（付费计划）。
  - `/run-workflow`：agent 写一段 Python 脚本编排多 agent。
  - Orchestrator 模型：规划模型加执行模型配对（付费计划）。
- **已知缺陷**：`tools` 里写了未映射或拼错的工具名会导致子代理挂起。
- **没有待办工具**：内置工具表里没有 TodoWrite 的对应项（[SDK Tools](https://antigravity.google/docs/sdk/tools/)）。官方 Claude Code 迁移表把 `Bash` 映射为 `run_command` 与 `manage_task`，后者管后台命令与定时器（[Migrate from Claude Code](https://antigravity.google/docs/migration/claude-code/)）。

- **2026-12-29 取证**：`agy agents` 在 `agy 1.6.5` 下输出为空，且无 `--json`；无 CLI 注册表读面。

信息源：[Custom subagents](https://antigravity.google/docs/subagents/)、[Agents command](https://antigravity.google/docs/cli/commands/agents/)、[Feature overview](https://antigravity.google/docs/features/)

## 7. 执行模式、权限与沙箱

**执行模式**（`--mode` 或 `agentMode`）：

| 模式 | 文件改动 | 命令执行 |
|---|---|---|
| `default` | 逐个 diff 确认 | 逐个确认 |
| `accept-edits` | 工作区内自动 | 逐个确认 |
| `auto` | 工作区内自动 | 沙箱内自动；沙箱外自动评估，危险动作仍询问 |
| `plan` | 只分析不写 | 只分析 |

- `v1.5.7+` 起在可用处默认 `auto`。`auto` 需要终端沙箱：macOS/Linux `v1.3.5+`，Windows `v1.4.4+`（Win11 24H2 加 2026 年 8 月更新）；商业与企业账号不可用。

**权限规则**（`settings.json` 的 `permissions.allow` / `ask` / `deny`，优先级 Deny > Ask > Allow）：

- 动作：`read_file`、`write_file`、`read_url`、`execute_url`、`command`、`unsandboxed`（仅商业账号）、`mcp`。
- 目标写法：`command(git)`、`command(regex:npm run (build|lint|test))`、`mcp(server/*)`、`read_file(/abs/path)`，`(*)` 匹配全部。
- Windows shell 下的命令默认要求整行精确匹配（`v1.5.8+`），前缀匹配需用 `regex:`。
- 默认行为：工作区内读写自动放行，其余（含未配置的 MCP 工具、联网）默认 `Ask`。
- `toolPermission` 全局档：`request-review`（默认）、`proceed-in-sandbox`、`always-proceed`（即 `--dangerously-skip-permissions`）、`strict`。

**终端沙箱**：

- 实现依平台：Linux 内核命名空间、macOS `sandbox-exec`、Windows AppContainer。
- 可写工作区、临时目录、构建缓存；默认屏蔽 `~/.ssh`、`.env` 等敏感路径；默认无网络，`read_url` 放行的域名进沙箱出站白名单。
- 沙箱不可用时：`--sandbox` 无效，`proceed-in-sandbox` 退化为 `request-review`，`auto` 不提供。

信息源：[Choose an execution mode](https://antigravity.google/docs/cli/modes/)、[Agent permissions](https://antigravity.google/docs/permissions/)、[Terminal sandbox](https://antigravity.google/docs/sandbox/)

## 8. 无头模式

- **单次运行**：`agy -p "<prompt>"`，stdout 出结果，stderr 出诊断；用缓存凭据，未登录时报错退出。
- **输出格式**：

| `--output-format` | 形态 |
|---|---|
| `text`（默认） | 纯文本回答 |
| `json` | 单个 JSON：`conversation_id`、`status`、`response`、`error`、`duration_seconds`、`num_turns`、`usage` |
| `stream-json` | NDJSON：`init` → `step_update`… → `result` |

- **多轮流式**：`--input-format stream-json`（必须配 `--output-format stream-json`），stdin 逐行写 `{"event":"user","message":{"content":"..."}}`，每个 prompt 一个 `result`；关 stdin 结束会话。
- **`init` 事件**：带 `cwd`、`tools`、`permission_mode`、`model`、`agent`。
- **`step_update`**：`step_type` 为 `user_input` / `agent_response` / `tool` / `checkpoint`，工具步带 `tool_info`，子代理步带 `subagent_info`。
- **结构化输出**：`--json-schema` 约束回答形状，结果在 `structured_output`。
- **选型**：`--model <slug>`（`agy models` 列出）、`--effort`、`--agent <name>`（`agy agents` 列出）。
- **续接**：`--continue`、`--conversation <id>`。
- **终态**：`SUCCESS`、`ERROR`、`CANCELED`、`INTERRUPTED`、`INVALID`、`WAITING`、`RUNNING`。
- **注意**：
  - `--print-timeout` 默认 `0s`（不限时），脚本应显式设置。
  - 需要批准却拿不到的工具调用会被软拒绝：进程仍退出 `0`，只在 stderr 留提示。
  - `--model` 写错直接退出 `1`。
  - 流式会话里发 `/model` 等由 CLI 自答的命令会报错并结束会话。
  - `--disable-slash-commands` 把 `/` 开头的提示原样发给模型。

信息源：[Headless mode](https://antigravity.google/docs/cli/headless/)

## 9. ACP 服务

- `agy acp` 启动 Agent Client Protocol 服务，stdio 上走 JSON-RPC，协议版本 1。
- 客户端能力：流式 diff、权限请求、elicitation 表单问答、运行中 steering、取消、会话加载/恢复/列表/分叉、多根工作区。
- 会话选项：`model`、`thought_level`、`mode`。
- 标志：`--process-per-session`、`--add-dir`、`--agent`、`--sandbox`、`--dangerously-skip-permissions`、`--ide-mcp-port`、`--login`、`--log-file`。
- 鉴权：`oauth-personal`、`gemini-api-key`、`agent-platform`（ADC）、`terminal-login`。
- 复用 CLI 的 `hooks.json`、权限规则与凭据；hook 命令经 shell 执行，工作目录是 `hooks.json` 所在目录。
- 只能看到 CLI 保存的会话，App 或 IDE 保存的会话不可加载。

信息源：[ACP server (agy acp)](https://antigravity.google/docs/cli/acp/)、[Agent Client Protocol (ACP)](https://antigravity.google/docs/ide/extensions/acp/)

## 10. 定制层

两类作用域共用同一布局：

| 作用域 | 位置 |
|---|---|
| 工作区 | `<repo>/.agents/`，加 `AGENTS.md` / `GEMINI.md`；向上找到仓库根为止 |
| 个人 | `~/.gemini/config/`；全局规则另可放 `~/.gemini/AGENTS.md`、`~/.gemini/GEMINI.md`、`~/.gemini/config/AGENTS.md`、`~/.gemini/config/GEMINI.md` |

| 类型 | 路径（相对 `.agents/` 或 `config/`） | 要点 |
|---|---|---|
| 技能 | `skills/<name>/SKILL.md` | frontmatter 必含 `name`、`description`；单次读取上限 800 行 / 45 KiB |
| 规则 | `AGENTS.md`、`rules/*.md` | `rules/` 下的文件必须带 `trigger`（`always_on` / `model_decision` / `glob` / `manual`），否则静默丢弃；单文件 24 KB 上限 |
| 子代理 | `agents/<name>.md` | 见第 6 节 |
| Hooks | `hooks.json` | 见第 11 节 |
| MCP | `mcp_config.json` | 见第 12 节 |
| 插件 | `plugins/<name>/` | `plugin.json` 加上述任意组件 |

- 扫描深度一层；更深的需在 `skills.json` / `rules.json` / `agents.json` / `plugins.json` 清单里登记。
- CLI 额外读 `~/.gemini/antigravity-cli/skills/` 与 `~/.gemini/skills/`，App 不读。
- **内置技能**：磁盘不可见。2026-12-29 取证名单为 `agy-customizations`、`antigravity-guide`、`migrate-workflows`、`migrate-agent-settings`、`env-setup`；官方文档分别点名相关技能或命令，其中 `env-setup` 见 Remote Agents 文档。
- **内置项编译位置证据**：App 44.9.1 的 `language_server.exe` 含前四项技能与四个内置子代理名字字符串；`env-setup` 未在该二进制中命中，内置技能在磁盘上无独立技能目录。
- 同名时优先级：仓库内个人目录 > 工作区 > `~/.gemini/config/` > `~/.agents/skills` > 内置。
- 规则与技能每轮重读，改动下一条消息生效。
- 预算：规则合计 20,000 token；技能、子代理、MCP 工具合计另 20,000 token。

信息源：[Customization discovery](https://antigravity.google/docs/customization-discovery/)、[Skills](https://antigravity.google/docs/skills/)、[Rules](https://antigravity.google/docs/rules/)、[Plugins](https://antigravity.google/docs/plugins/)、[Build plugins](https://antigravity.google/docs/build-plugins/)、[Customizations command](https://antigravity.google/docs/commands/agy-customizations/)、[Antigravity guide command](https://antigravity.google/docs/commands/antigravity-guide/)、[Workflows to skills migration](https://antigravity.google/docs/migration/workflows-to-skills/)、[Migrate from Codex](https://antigravity.google/docs/migration/codex/)、[Remote Agents](https://antigravity.google/docs/remote-agents/)

## 11. Hooks

- 位置：`.agents/hooks.json`（工作区）、`~/.gemini/config/hooks.json`（全局）、插件内。`settings.json` 里的 `hooks` 键不加载。
- 只支持 `type: "command"`：stdin 收 JSON，stdout 回 JSON，非零退出码按失败放行（fail-open）。
- 命令的工作目录是 `hooks.json` 所在目录；Windows 上经 `cmd` 执行。

| 事件 | 触发时机 | 可返回 |
|---|---|---|
| `SessionStart` | 新会话开始、首次调用模型前 | `injectSteps` |
| `PreToolUse` | 工具执行前 | `decision`（allow / auto_approve / deny / ask / force_ask / deny_unless_prior_grant）、`overwrite`、`permissionOverrides` |
| `PostToolUse` | 工具执行后 | `overwriteResult`（`v1.5.21+`） |
| `PreInvocation` | 调用模型前 | `injectSteps`、`terminationBehavior` |
| `PostInvocation` | 模型调用后 | `injectSteps`、`terminationBehavior`（`force_continue` / `terminate`） |
| `Stop` | 执行循环结束时 | `decision: "continue"` 阻止停止 |

- `PreToolUse` / `PostToolUse` 用 `matcher` 正则匹配工具名：`run_command`、`read_file`、`write_file`、`edit_file`、`call_mcp_tool|mcp_.*`、`invoke_subagent` 等。
- 公共输入字段：`conversationId`、`rootConversationId`（`v1.5.22+`，子代理中与前者不同）、`cwd`、`workspacePaths`、`transcriptPath`、`modelName`、`lastUserInput`。
- `Stop` 输入含 `fullyIdle`（后台任务是否全部结束）与 `continuationActive`（防死循环）。
- `timeout` 默认 30 秒。

信息源：[Hooks](https://antigravity.google/docs/hooks/)

## 12. MCP

- 传输：本地 `stdio`，或远程 Streamable HTTP（不支持旧版 SSE）。
- 位置：`~/.gemini/config/mcp_config.json`（全局）、`<workspace>/.agents/mcp_config.json`、插件内。
- 管理：`/mcp` 面板，或 `agy mcp add|remove|list|enable|disable`。
- 服务条目字段：`command`、`args`、`env`、`cwd`、`serverUrl`、`headers`、`authProviderType`、`oauth`、`disabled`、`enabledTools`、`disabledTools`、`tools.<name>.eager`、`timeoutSeconds`（默认调用 180 秒、连接 300 秒）。
- **加载方式**：
  - 默认懒加载：schema 缓存到 `~/.gemini/antigravity-cli/mcp/<server>/<tool>.json`，模型经 `call_mcp_tool` 调用。
  - `"eager": true`：直接注册为 `mcp_<server>_<tool>`。
- 鉴权：Google ADC、OAuth（PKCE，支持 CIMD 与动态注册）、自定义 header。
- 支持服务端 `notifications/tools/list_changed` 热更新。
- 未配置的 MCP 工具默认 `Ask`，放行需 `mcp(<server>/*)` 规则。
- 全局与工作区同名时，先运行的服务占住名字。

信息源：[MCP](https://antigravity.google/docs/mcp/)

## 13. 插件

- 目录：`plugin.json`（或 `.antigravity-plugin/plugin.json`）加 `skills/`、`agents/`、`rules/`、`hooks.json`、`mcp_config.json`。
- **清单字段**：`skills` 为额外技能目录的字符串或数组，默认还扫描 `skills/`；`agents` 为子代理名单；`disabled = true` 表示插件禁用。
- **`plugin list --json` 字段**：`name`、`enabled`、`version`、`source`、`path`、`skills`、`agents`、`rules`、`mcpServers`、`hooks`（官方）。
- **插件内子代理路径**：按 `agents/<name>.md` 或 `agents/<name>/agent.md` 解析；两路径并存时取后者。该同名优先级是本仓假设，官方未给规则。
- 位置：`~/.gemini/config/plugins/<name>/`，或 `<workspace>/.agents/plugins/<name>/`；App 安装的插件会同步到 CLI。
- 管理：`agy plugin install|uninstall|list|enable|disable|validate|import`；`list --json` 出组件明细，`validate --strict --json` 用于 CI。
- 插件内 MCP 服务名加前缀 `<plugin>_<server>`；路径变量 `${PLUGIN_ROOT}`、`${PLUGIN_DATA}`。
- 可声明 `variables` 让用户安装时填凭据；声明后插件默认禁用，填完才启用。
- `agy plugin import claude` 可从 `~/.claude/plugins/` 导入。
- 限制：`.mcp.json` 与根目录 `AGENTS.md` 被忽略；`SKILL.md` 的 `name` 必须与目录名一致；`globs` 是逗号分隔字符串。

信息源：[Plugins](https://antigravity.google/docs/plugins/)、[Build plugins](https://antigravity.google/docs/build-plugins/)、[Migrate from Claude Code](https://antigravity.google/docs/migration/claude-code/)

## 14. 配置与可观测

**`~/.gemini/antigravity-cli/settings.json`**：只保存与默认不同的值，启动时归一化重写；未知键保留；有错时进 Settings Error 屏幕。Schema：`https://antigravity.google/schemas/v1/settings.json`。

| 键 | 说明 |
|---|---|
| `agentMode` | 默认执行模式 |
| `toolPermission` | 全局权限档 |
| `artifactReviewPolicy` | 产物评审策略 |
| `enableTerminalSandbox`、`allowNonWorkspaceAccess` | 沙箱、工作区外访问 |
| `permissions` | allow / ask / deny 规则 |
| `model`、`modelProvider`、`customModelsConfig`、`gcp` | 模型与提供方 |
| `statusLine`、`title` | 自定义状态栏、窗口标题脚本 |
| `usageIndicators` | `context` / `quota` / `reset` 指示 |
| `queuedMessages` | 工作中收到消息是排队还是立即发送 |
| `trustedWorkspaces` | 已信任的工作区 |
| `verbosity` | `low` / `medium` / `high` |

**状态栏脚本**：`statusLine.command` 经 `sh -c`（Windows `cmd /c`）运行，stdin 收会话状态 JSON（`conversation_id`、`transcript_path`、`model`、`context_window`、`quota`、`agent_state`、`subagents`、`cost` 等）；至多每 300 ms 一次，单次超 5 秒终止，连续失败 30 次后停用。

**终端进度条**：OSC 9;4，需输入时黄、出错时红；`AGY_CLI_OSC94=on|off` 可覆盖。

**凭据**：系统密钥环静默登录；SSH 下走手动 URL 加验证码；或 `modelProvider: "gemini"` 加 `GEMINI_API_KEY`；或 `AGY_ADC_AUTH=true` 走 ADC。

信息源：[Settings](https://antigravity.google/docs/settings/)、[Status line customization](https://antigravity.google/docs/cli/statusline/)、[Authenticate](https://antigravity.google/docs/install/)

## 15. 远程

- **Remote Control**：`/remote-control` 或 `agy --remote-control` 为当前会话开反向隧道，在 antigravity.google.com 用桌面 UI 操作；`agy remote-control start|status|stop` 注册常驻后台服务（`--name` 命名）。
- **Remote Agents**：`agy --remote-agent` 在 Google 托管的云端环境跑会话；仅支持 Marketplace 插件与 HTTPS MCP，本地 stdio 不可用。
- **语音**：`agy mic-serve` 把本机麦克风流给远端 CLI 会话。

信息源：[Remote Control](https://antigravity.google/docs/remote-control/)、[Feature overview](https://antigravity.google/docs/features/)

## 16. 命令行速查

```text
agy                                   交互式 TUI
agy -i "<prompt>"                     带首条提示的交互会话
agy -p "<prompt>" [--output-format text|json|stream-json] [--json-schema S]
                                      [--model M] [--effort E] [--agent A] [--print-timeout T]
                                      [--input-format stream-json] [--continue | --conversation ID]
agy --mode=default|accept-edits|auto|plan [--sandbox] [--dangerously-skip-permissions]
agy --project=<id> | --new-project | --add-dir <dir>
agy acp [--process-per-session] [--login]
agy agents | models | usage [--json] | changelog | update | install
agy mcp add|remove|list|enable|disable
agy plugin install|uninstall|list|enable|disable|validate|import
agy conversations list|clean|compact
agy remote-control start|status|stop
```

信息源：[CLI commands](https://antigravity.google/docs/cli/reference/)

## 17. 仅 App 具备、CLI 没有的能力

- MCP Apps（`ui://` 交互界面，App `v2.34.0+`）
- Sidecars 与 `/automation`（常驻后台进程与定时自动化）
- 多目录项目、原生 Git worktree 模式
- 内置浏览器、语音模式（CLI 只有听写与对话）
- `/generative_ui`
- Rules 的 `@` 提及与历史会话 `@` 引用（CLI 只能 `@` 文件、目录、子代理）

信息源：[Feature overview](https://antigravity.google/docs/features/)、[MCP Apps](https://antigravity.google/docs/mcp-apps/)、[Sidecars](https://antigravity.google/docs/sidecars/)、[Mentions and quoting](https://antigravity.google/docs/at-mentions/)
