# Codex 调度接入：hooks.json 与四入口适配（SubagentStart 合并注入）

> 总纲：[forge-studio/spec.md](../forge-studio/spec.md)。本 spec 承接轻量级任务调度（主 agent + 原生 subagent + hook 自动步进）在 OpenAI Codex（`0.177.4+`）上的接入。
> 前置：[codex-install/spec.md](../codex-install/spec.md)（交付 `Agent::Codex`、落点表、`agents/*.toml` 与 `forge codex` 启动器）与 [task-dispatch/spec.md](../task-dispatch/spec.md)（交付 `forge-dispatch` 调度内核、四入口 `forge hook` 与 `install` 的 hooks 安装基础设施）。
> 真机核销依据：[../../spikes/codex-hook-dispatch/README.md](../../spikes/codex-hook-dispatch/README.md)（2026-12-15，基于 `codex-cli 0.177.4`）。

## 1. 用户旅程与使用场景

```mermaid
sequenceDiagram
    participant U as 开发者
    participant M as Codex 主 agent
    participant H as forge hook --agent codex
    participant W as Codex 专家子代理
    participant D as forge-dispatch / forge.db

    U->>M: 发起「调度 <容器>」
    M->>H: PreToolUse(mcp__forge__claim_task)
    H-->>M: updatedInput 注入 session_id(codex:...) · cwd
    M->>D: claim_task → 绑定会话 · 返回极简回执（零简报正文）
    M->>W: spawn_agent(agent_type=<expert>, ...)
    W->>H: SubagentStart(session_id · agent_id · agent_type · cwd)
    H->>D: 内核合并现拼「恒定纪律 + 任务简报/处置提示词」· 记 worker_started<br/>（>8000 字符时简报原子落盘至运行时 TASK_DIR/dispatch-brief.md）
    H-->>W: additionalContext 一次注入
    W->>H: PreToolUse(mcp__forge__submit_task)
    H-->>W: updatedInput 注入 session_id · agent_id · agent_type · cwd
    W->>D: submit_task → 过四道门结算
    W-->>H: 未结算欲退 → SubagentStop 首次 block 拦停
    M->>H: 主会话回合结束 → Stop 触发 claim_step
    H-->>M: 命中下张任务/处置/收尾 → block+reason 原样返回回执
```

**根本需求界定**：将 Codex（`0.177.4+`）接入 `task-dispatch` 轻量级调度闭环：通过 `forge install --agent codex` 一并管理 `hooks.json`，在 `forge-dispatch` 内核增加 Codex `SubagentStart` 合并注入（含 8,000 字符防截断溢出落盘兜底）入口，并在 `forge hook <entry> --agent codex` 中实现四个调度入口的归一与渲染，同步升级 `ExpertProbe` 支持按调用宿主动态探测专家目录，使 Codex 完整支持主 agent 步进领取、原生 subagent 执行结算与自动续接。

**意图**：`enhancement`。在 `codex-install` 与 `task-dispatch` 既有落点表、hook 入口与调度内核上扩展第三个调度宿主 `Agent::Codex`。

**不做的事**：

- 不实现无头执行器（`codex exec` / `codex app-server`）、效果队列与定时趟（归完整路线图节点 13）。
- 不尝试解密或经 `PreToolUse` `updatedInput` 改写 `collaborationspawn_agent.message`（Spike 已证伪该字段为 Fernet 密文，强写明文会导致子代理卡在 `running`）。
- 不在 `forge codex` 启动器中默认注入 `--dangerously-bypass-hook-trust`。
- 不修改 `forge-dispatch` 状态机、并发上限、结算四道门或 `dispatch_events` 表结构。
- 不改动 dsh-forge 仓库的任何代码。

## 2. 方案

### 2.1 `hooks.json` 落点与管理

沿用 `forge install --agent codex [--scope user|project]` 与 `forge uninstall --agent codex [--scope user|project]`，在同一张宿主落点表上追加 `hooks_file`：

| 作用域 | `hooks.json` 路径 |
|---|---|
| 用户级（`--scope user`） | `~/.codex/hooks.json` |
| 项目级（`--scope project`） | `<项目>/.codex/hooks.json` |

在顶层 `"hooks"` 键下写入 4 条命令型 hook：

| 事件 | `matcher` | 命令 |
|---|---|---|
| `PreToolUse` | `"mcp__forge__.*"` | `"<forge 绝对路径>" hook pre-tool-use --agent codex` |
| `SubagentStart` | 无 | `"<forge 绝对路径>" hook worker-start --agent codex` |
| `SubagentStop` | 无 | `"<forge 绝对路径>" hook worker-stop --agent codex` |
| `Stop` | 无 | `"<forge 绝对路径>" hook stop --agent codex` |

- **前置校验零落盘**：在 `install` 编排执行任何文件写入之前，先校验目标 `hooks.json` 合法性（空文件或纯空白视同空对象；非空非法 JSON fail-closed 报错且整条安装不写入任何文件）。
- **按命令特征幂等识别**：本应用 hook 条目按命令包含 `hook <entry> --agent codex` 特征识别（不绑死 `forge` 绝对路径），确保二进制移动路径后重复安装仍幂等替换、卸载不漏删；其余非 Forge 事件与条目在 JSON 语义上保持不变。
- **卸载落态**：卸载仅移除本应用写入的 4 条 hook 条目；移除后若 `"hooks"` 下已无其余条目，保留 `{"hooks":{}}`（不删用户文件）；文件不存在时返回 Absent 且不创建文件。
- **Hook 信任闸提示**：Codex 对非托管本地/项目 `hooks.json` 按内容 hash 做信任审查，安装输出明确提示用户在 Codex 中执行一次 `/hooks` 确认信任。

### 2.2 四入口输入归一、内核编排与输出渲染（`forge hook <entry> --agent codex`）

遵循 `task-dispatch` §2.5 分层原则：**入口层（`crates/forge-cli/src/hook/`）只做 JSON 归一与信封渲染，规则判定、简报/处置拼装与事件落盘全部收在 `crates/forge-dispatch` 内核**。经 Spike 真机核销，`codex-cli 0.177.4` 的输入字段与输出 JSON 信封与 Claude Code 同构：

- **`pre-tool-use`（`PreToolUse`）**：
  - 命中 `mcp__forge__*` 工具调用时，保留原 `tool_input` 其余字段，强制覆盖并入带 `codex:` 前缀的 `session_id` 与事件自带的 `cwd`（子代理调用另强制覆盖并入 `agent_id` 与 `agent_type`），渲染为 `{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"allow","updatedInput":...}}`。
  - 对 `collaborationspawn_agent` 及所有非 Forge 工具原样放行（标准输出为空），绝不解析或改写加密 `message`。
- **`worker-start`（`SubagentStart` — `forge-dispatch` 内核合并注入入口 + 8,000 字符防截断兜底）**：
  - **上下文解析与对账**：按 `codex:<session_id>` 查活跃容器绑定并核对 `cwd` 解析出的 `project_key` 与绑定容器一致（不一致时放行并写标准错误诊断；`BriefPaths` 的 `project_root` 取自 `cwd` 解析出的项目根）；无活跃绑定（如主会话已调 `stop_task_loop` 写 `run.driver_detached`）时，沿用 `task-dispatch` §2.5 按 `(codex:<session_id>, agent_id)` 回落 `attempt` 流查找已绑定未结束尝试。
  - **编码任务支路**：命中匹配 `agent_type`（或通用 `forge-worker`）的在途尝试时，由 `forge-dispatch` 现拼「恒定工作纪律（dsh 核心段八节 + `submit-task` 指引）+ 任务专属简报（含 `TASK_ID`、`PROJECT_ROOT`/`TASK_DIR`/`RESUME_FILE`/`SPEC_FILE`/`DESIGN_DIR` 绝对路径、按复杂度选的质量门禁与 `<resume>` 段）」：
    - **防中段截断规则（Spike Experiment 4 核销）**：合并文本 UTF-8 字符数 `<= 8,000` 时直接内联返回给 `additionalContext`；`> 8,000` 时由内核将任务简报原子写入该任务运行时卷宗目录 `TASK_DIR/dispatch-brief.md`（不在项目仓库内），`additionalContext` 仅注入「恒定工作纪律 + 必先读取 `TASK_DIR/dispatch-brief.md` 的绝对路径指令」，保证任意长度均零截断。
    - **幂等事件落盘**：仅当该在途尝试尚未记录 `attempt.worker_started` 时记 `attempt.worker_started(worker_agent_id)`；同一 `agent_id` 重复触发 `SubagentStart` 时不重复落事件。
  - **处置支路**：容器处于处置待提交且 `agent_type == "triage-analyst"` 时，现拼完整处置提示词（同用 8,000 字符防截断规则，超长落盘 `TASK_DIR/triage-prompt.md`）经 `additionalContext` 注入；不注入编码纪律、不记 `attempt.agent_type_mismatch`；同一次处置重复派发时 `triage.analyst_dispatched` 幂等只记一次。
  - **非匹配子代理**：放行（空输出），不注入；若容器恰有 1 条在途尝试则记 `attempt.agent_type_mismatch`。
- **`worker-stop`（`SubagentStop`）**：
  - 优先按 `(codex:<session_id>, agent_id)` 查 `attempt` 流（不依赖 `run` 活跃绑定）；若因 `SubagentStart` 异常未记 `worker_agent_id` 且容器恰有 1 条未结算在途尝试，按单尝试回落（多条在途尝试时不猜测、放行并写标准错误诊断）。
  - 首次未结算返回 `{"decision":"block","reason":...}` 并记 `attempt.submit_reminded`；二次未结算放行（空输出）并记 `attempt.worker_stopped(settled=false, exited_without_submit=true)`。
- **`stop`（`Stop`）**：
  - 命中本会话活跃 task-loop 绑定时执行同款 `claim_step`：命中 `claimed` / `triage_required` / `no_claimable_tasks`（及新触发 `awaiting_human` / `schedule_blocked`）按拦停预算返回 `{"decision":"block","reason": <claim_task 回执>}`；命中 `concurrency_limit_reached`（worker 在途）或 `triage_in_progress` 或未绑定会话直接放行（空输出）。
- **失败退出纪律**：任何归一失败、JSON 解析失败或运行期异常，进程退出码恒为 `0`，原因写标准错误，标准输出为空（不留半截 JSON）。

### 2.3 跨宿主动态 `ExpertProbe` 与 `run-tasks` 技能补齐

- **动态 `ExpertProbe`**：`forge mcp` 是宿主无关的常驻进程，启动时不带 `--agent`。升级 `ExpertProbe` 为按调用上下文判定——由 `handle_claim_task` / `hook stop` 传入 `session_id` 前缀（`claude-code:` / `agy:` / `codex:`）与 `project_root`，动态探测该宿主的用户级与项目级 agents 目录及对应文件名布局（Claude `<name>.md`、Antigravity `<name>/agent.md`、Codex `<name>.toml`），消除仅装 Codex 时把全部专家误判为未安装的缺陷。
- **`run-tasks` 技能与错误文案**：在 `crates/forge-cli/assets/skills/run-tasks/SKILL.md` 补齐 Codex 派发工具映射（`spawn_agent(agent_type=<type>, message=...)` + `wait_agent`），并在 `crates/forge-mcp/src/tools/claim_tools.rs` 的 `ERR_SESSION_CONTEXT_MISSING` 提示文案中补入 `codex`。

## 3. 改动范围（事实）

### 3.1 触点清单

| 路径 | 内容 |
|---|---|
| `crates/forge-dispatch/src/`（改） | 增 Codex `SubagentStart` 合并注入内核入口（含 8,000 字符溢出原子落盘 `TASK_DIR/dispatch-brief.md` / `triage-prompt.md`、解绑回落、`cwd` 对账与幂等去重） |
| `crates/forge-mcp/src/tools/claim_tools.rs`、`crates/forge-mcp/src/server.rs`（改） | `ExpertProbe` 升级为按宿主前缀 + `project_root` 动态探测三宿主用户级/项目级目录与布局；`ERR_SESSION_CONTEXT_MISSING` 补 `codex` |
| `crates/forge-cli/src/install/{host.rs,hooks.rs,mod.rs}`（改） | Codex 落点表增 `hooks_file`（`~/.codex/hooks.json` / `.codex/hooks.json`），前置合法性校验、按命令特征幂等读写/卸载与 `/hooks` 信任提示 |
| `crates/forge-cli/src/hook/{normalize.rs,render.rs,mod.rs}`（改） | 补齐 `Agent::Codex` 四入口归一、渲染与调用 `forge-dispatch` 合并注入入口（替换 `codex-install` 期不支持分支） |
| `crates/forge-cli/assets/skills/run-tasks/SKILL.md`、`crates/forge-cli/tests/skills.rs`（改） | 补齐 Codex `spawn_agent` 派发映射与断言 |
| `crates/forge-cli/tests/install_codex_hooks.rs`、`hook_codex.rs`（新） | Codex `hooks.json` 安装卸载单测、四入口归一/渲染单测、CLI 进程级契约测试与进程内调度闭环集成测试 |

lint 文件不动。

### 3.2 复用核销与真机核销结论

- **复用核销**：状态机、并发上限、简报/处置合成、拦停预算与 `dispatch_events` 表复用 `forge-dispatch`；hook 输出信封复用 Claude Code 渲染结构；`hooks.json` 读写复用 `task-dispatch` 交付的 `install/hooks.rs`。
- **真机核销结论**（2026-12-15，`codex-cli 0.177.4`，详见 [`.forge/spikes/codex-hook-dispatch/README.md`](../../spikes/codex-hook-dispatch/README.md)）：
  - 主会话与子代理调用 `mcp__*` 时 `PreToolUse` 均触发，`updatedInput` 实测改写成功；子代理调用携带父 `session_id`、`agent_id`、`agent_type`、`cwd`。
  - `SubagentStart` 携带父 `session_id`、`agent_id`、`agent_type`、`cwd`，短文本 `additionalContext` 完整送达；**13,602 字符（36,258 字节）长文本被 Codex 中段截断**（`HEAD` 与 `TAIL` 存在、`MID` 丢失），由此确立 8,000 字符阈值 + 运行时 `TASK_DIR/dispatch-brief.md` 原子落盘兜底方案。
  - `SubagentStop` 与 `Stop` 均支持 `{"decision":"block","reason":"..."}` 首次拦停、`stop_hook_active=true` 二次放行。
  - `PreToolUse` 拦到 `collaborationspawn_agent` 时 `tool_input.message` 为 Fernet 密文，不可解析且不可覆写；`UserPromptSubmit` 不在子代理上触发。

### 3.3 测试缝、替身声明与真机取证方式

- **测试缝与替身声明（正式路径零测试后门）**：
  - `install` 沿用 HOME 根 / 项目根参数缝；整条 `install` 编排测试验证非法 `hooks.json` 时零文件落盘。
  - `hook` 集成测试在测试组合根直接构造 `hook::Kernel`，注入真实临时 SQLite 文件库与测试侧 `ExpertProbe`；生产 `assemble()` 零测试开关与测试环境变量。
  - `HostAgentDirProbe` 经构造参数接受 HOME 根与 `project_root` 临时目录，不依赖真实 `$HOME`。
  - CLI 进程级契约测试通过真实子进程调用 `forge hook <entry> --agent codex` 喂入非法 stdin，验证退出码 0、stderr 有诊断、stdout 为空。
- **真机取证**：使用本机 `/opt/homebrew/bin/codex`（`0.177.4+`）与真实 `~/.codex`：
  1. 确认 `~/.codex/hooks.json` 含非 Forge 基线条目（留基线快照），执行 `forge install --agent codex --scope user`，确认 4 条 Forge hook 写入且基线条目完好；
  2. 在 Codex 交互界面经 `/hooks` **人工确认信任**一次（遵循 Q4 不在启动器注入 `--dangerously-bypass-hook-trust`）；
  3. 在 `.forge/tmp/` 一次性测试项目中运行主会话 `claim_task` → `spawn_agent` 拉起专家，使用完整拼装的真实纪律与简报（分别覆盖 ≤8,000 字符内联与 >8,000 字符溢出落盘路径），验证首、中、尾关键段完整送达子代理；
  4. 确认专家调 `submit_task` 自动注入身份并结算成功；验证未结算退出被 `SubagentStop` 拦停一次；验证主会话 `Stop` 自动步进领取下张任务或进入收尾；
  5. 执行 `forge uninstall --agent codex --scope user`，对照基线确认 `~/.codex/hooks.json` 无本应用残留且原有基线 hook 完好。

## 4. 裁决记录

| # | 事项 | 结论 |
|---|---|---|
| Q1 | 接入层次 | 轻量级调度（主 agent + 原生 subagent + 4 个 hook，对齐 `task-dispatch`），不含无头执行器 |
| Q2 | 规格组织 | 新建独立 Spec `codex-dispatch`，前置依赖 `codex-install` 与 `task-dispatch` |
| Q3 | 任务简报投递通道 | 由 `forge-dispatch` 在 `SubagentStart`（`worker-start`）经 `additionalContext` 合并注入；合计 ≤8,000 字符内联，>8,000 字符简报原子落盘至运行时 `TASK_DIR/dispatch-brief.md` 并在 `additionalContext` 注入纪律 + 必读路径 |
| Q4 | Codex Hook 信任闸 | 安装输出提示用户在 Codex 中经 `/hooks` 确认信任一次，`forge codex` 不默认注入 `--dangerously-bypass-hook-trust` |

## 5. 交付档位

`public-api`（`forge hook --agent codex` CLI 进程契约与真实 `codex-cli` 端到端调度走通）、`internal-api`（进程内装配 `forge-dispatch` + 真实临时 SQLite 文件库的四入口闭环与溢出落盘集成测试）、`function`（`hooks.json` 读写、四入口 JSON 归一与信封渲染、跨宿主动态 `ExpertProbe`、`run-tasks` 技能渲染）、`chore`（`cargo gate`）。

## 6. 目标与验收判据

各判据所属档位见方括号。

### 目标 1：Codex hooks.json 安装与卸载
- 用户级安装将 4 条 Forge hook 写入 HOME 根下 .codex/hooks.json 的 hooks 键。〔function〕
- 项目级安装将 4 条 Forge hook 写入项目的 .codex/hooks.json 的 hooks 键。〔function〕
- PreToolUse 条目的 matcher 为 mcp__forge__.* 且命令指向 forge 绝对路径的 hook pre-tool-use --agent codex。〔function〕
- SubagentStart、SubagentStop、Stop 三条目的命令分别指向 hook worker-start、worker-stop、stop --agent codex。〔function〕
- hooks.json 已有其他事件或同事件下的非 Forge 条目时，安装后其余条目在 JSON 语义上保持不变。〔function〕
- 重复安装（含 forge 二进制路径变更后）按命令特征幂等替换本应用 4 条 hook，不产生重复条目。〔function〕
- hooks.json 为空文件或纯空白文件时按空对象处理。〔function〕
- hooks.json 不是合法 JSON 时，整条 install 编排前置校验报错且不写入任何文件。〔function〕
- 卸载仅移除本应用写入的 4 条 hook 条目，其余条目保持不变；无其余条目时保留 {"hooks":{}}。〔function〕
- hooks.json 不存在时卸载返回 Absent 且不创建文件。〔function〕
- 安装输出提示用户在 Codex 中执行 /hooks 确认信任。〔function〕

### 目标 2：forge hook --agent codex 四入口归一、渲染与 CLI 契约
- 主会话调用 mcp__forge__* 工具时，pre-tool-use 输出 hookSpecificOutput.permissionDecision="allow" 且 updatedInput 注入带 codex: 前缀的 session_id 与 cwd。〔function〕
- 子代理调用 mcp__forge__* 工具时，pre-tool-use 的 updatedInput 额外注入 agent_id 与 agent_type。〔function〕
- pre-tool-use 的 updatedInput 完整保留原 tool_input 其余字段，且覆盖模型自填的伪造 session_id、cwd、agent_id、agent_type 字段。〔function〕
- PreToolUse 收到 collaborationspawn_agent 或非 Forge 工具时，pre-tool-use 原样放行（空输出）且不改写 message。〔function〕
- worker-start 正确归一 SubagentStart 入参中的 session_id、agent_id、agent_type 与 cwd。〔function〕
- worker-start 注入结果渲染为 hookSpecificOutput.hookEventName="SubagentStart" 与 additionalContext 字段。〔function〕
- worker-stop 拦停结果渲染为 decision="block" 与 reason 字段。〔function〕
- stop 拦停结果渲染为 decision="block" 与 reason 字段。〔function〕
- 四入口放行时标准输出为空。〔function〕
- 归一函数收到非法 JSON 或缺必填字段时返回结构化错误。〔function〕
- forge hook <entry> --agent codex 子进程收到非法 stdin 时以退出码 0 退出、标准错误输出诊断且标准输出为空。〔public-api〕
- run-tasks 技能按 Codex 渲染包含 spawn_agent 派发映射，ERR_SESSION_CONTEXT_MISSING 提示包含 codex。〔function〕

### 目标 3：forge-dispatch 合并注入、跨宿主探针与调度闭环集成
- 编码在途尝试匹配专家或 forge-worker 且合并正文 ≤ 8,000 字符时，worker-start 经 additionalContext 直接内联恒定工作纪律与完整任务简报并记 attempt.worker_started。〔internal-api〕
- 编码在途尝试合并正文 > 8,000 字符时，内核将任务简报原子写入运行时 TASK_DIR/dispatch-brief.md，additionalContext 仅注入恒定纪律与必读简报绝对路径。〔internal-api〕
- 同一 agent_id 重复触发 worker-start 时不重复写入 attempt.worker_started；主会话解绑（run.driver_detached）后已绑定 worker 触发 worker-start 按 (session_id, agent_id) 回落 attempt 流。〔internal-api〕
- worker-start 校验 cwd 解析的 project_key 与活跃绑定一致，不一致时不注入并输出标准错误诊断。〔internal-api〕
- 容器处于处置待提交且子代理为 triage-analyst 时，worker-start 经 additionalContext 注入完整处置提示词（不注入编码纪律、不记 agent_type_mismatch），且同一次处置重复派发时 triage.analyst_dispatched 仅记一次。〔internal-api〕
- 非匹配子代理类型启动时，worker-start 不注入内容，且在容器恰有 1 条在途尝试时记 attempt.agent_type_mismatch。〔internal-api〕
- 未结算子代理首次触发 worker-stop 时返回拦停并记 attempt.submit_reminded（含单尝试未绑定回落）。〔internal-api〕
- 未结算子代理第二次触发 worker-stop 时放行并记 attempt.worker_stopped(settled=false, exited_without_submit=true)。〔internal-api〕
- 主会话绑定活跃 task-loop 后触发 stop，命中 claimed、triage_required 或 no_claimable_tasks 时按拦停预算返回 decision="block" 与原样回执。〔internal-api〕
- 主会话绑定活跃 task-loop 且 worker 在途（concurrency_limit_reached）或未绑定会话触发 stop 时直接放行。〔internal-api〕
- ExpertProbe 按调用方宿主前缀（claude-code:/agy:/codex:）与 project_root 动态探测用户级与项目级 agents 目录（含 Codex 的 agents/<name>.toml）。〔function〕

### 目标 4：Codex 真机调度走通与工程质量门
- 真实 codex CLI 经 /hooks 信任后，主会话调用 claim_task 绑定会话并经 spawn_agent 拉起专家，子代理完整收到真实拼装纪律与任务简报（首、中、尾关键段无截断，覆盖 ≤8,000 内联与 >8,000 落盘路径）。〔public-api〕
- 专家子代理调用 submit_task 时经 PreToolUse 自动注入身份并成功结算。〔public-api〕
- 未调 submit_task 欲结束的专家子代理被 SubagentStop 拦停一次。〔public-api〕
- 主会话回合结束触发 Stop 后自动步进领取下一张任务或进入收尾。〔public-api〕
- 卸载后真实 ~/.codex/hooks.json 无本应用残留且原有非 Forge 基线 hook 完好无损。〔public-api〕
- cargo gate 通过。〔chore〕
