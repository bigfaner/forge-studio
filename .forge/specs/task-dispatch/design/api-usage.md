# 调度工具使用说明（调度技能作者、装 forge 的开发者、接宿主 hook 的人读本即可）

上游内核的任务工具见 [task-kernel/design/api-usage.md](../../task-kernel/design/api-usage.md)，本文不重复。本文覆盖调度域新增的 **5 个对外工具**、`task_stats` 的调度扩展面，以及 **4 个 hook 入口**（`forge hook <入口> --host <宿主>` 子命令，不是 MCP 工具）与两个宿主的安装。

调用前只需知道五件事：

- **回执驱动**：`claim_task` 的回执有七种，每种自带「下一步该做什么」。照回执行动，不需要另记流程图；回执自足，不要求先读过调度技能。
- **工人槽**：同一容器同时只允许 1 张任务处于进行中（首期固定）。被占时领取不生效，回执告诉你占槽的任务。
- **编排链**：一个项目至多一条开链；链外的容器领不到。没建链时任何容器都能领。
- **hook 不是你调的**：`forge hook <入口>` 的四个入口由 `install` 写进宿主 hook 配置，宿主在固定事件上自动调该子命令；模型经 MCP 看不到它们，人也不要手动调。
- **会话参数不供模型填写**：依赖身份的工具靠 hook 并入的会话参数工作，详见第 6 节。

失败统一为工具失败信封：`code`（错误码）、`message`（原因）、`fix_hint`（改法）。**所有错误按 code 判断，不要按 message 文案匹配。**

一个完整场景（自检）：

1. 用户说「调度某容器」→ 主 agent 调 `claim_task` → 领到，回执给专家名与简报路径。
2. 主 agent 按专家名派原生 subagent，提示只写「读简报文件，执行哪张任务」。
3. worker 干完调 `submit_task`（内核结算），成功后 Studio 自动做结算后处理。
4. worker 返回后主 agent 只记摘要，回到第 1 步领下一张。
5. 领不到时回执给收口指引，按指引交叉评审 → 记 `retro-done`。

---

## 1. claim_task —— 步进领取（主 agent）

**用途**：领下一张任务。领取、工人槽、编排门、受阻处置判定都在这一次调用里完成。
**何时调**：开始调度时；每张任务结算结束后；收口流程里有修复卡要重跑时。不要并发调（两个并发领取恰有一个生效，另一个回执被占）。

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `project_path` | string | 否 | 项目路径；缺省取调用携带的会话工作目录（hook 并入），再缺省取 MCP 进程工作目录 |
| `slug` | string | 是 | 容器 slug |
| 会话参数 | — | **是** | `session_id`、`cwd`（子代理另带 `agent_id`、`agent_type`）。**由 hook 并入，不供模型填写**；缺席即被拒，见第 6 节 |

### 成功回执：七种形态

回执含 `kind` 字段，七取一。每种都带下一步指令文本；除「领到」外不改变任何任务状态。

| kind | 场景 | 关键字段 | 该做什么 |
|---|---|---|---|
| `claimed` | 领到 | `taskKey{slug,localId}`、`expert`、`briefPath`、`expertMissing?`（true 时另给 `genericWorker` 名）、`instruction` | 按回执给的专家名派原生 subagent，提示写执行哪张任务、读简报路径。专家未安装时改派回执给的通用 worker 名 |
| `triage_required` | 受阻任务要求处置 | `taskKey`、`promptPath`（处置提示词文件） | 派 `triage-analyst`，读提示词产出决策 JSON，然后调 `submit_triage` |
| `triage_in_progress` | 处置进行中 | `taskKey` | 等 triage 结果，不要重复派；下次领取会再判定 |
| `slot_busy` | 工人槽被占 | `taskKey`（在飞任务）、`inFlightFor`（已进行时长） | 在飞任务已结束却没结算时，经用户同意后用 `transition_task` 转已中断，再领 |
| `chain_rejected` | 被编排门拒 | `code`（removed-from-chain / prev-not-retro-done / not-head）、`head`（当前链头） | 转达不绕过；按 `head` 先推进链头容器 |
| `pending` | 运行待裁决 | `pendingItems[]` | 转达待裁决事项并停 |
| `no_tasks` | 没有任务 | `closingGuidePath`（收口指引文件） | 按指引执行收口三步：逐张 `review_task_ac` → 有修复卡再 `claim_task` → 记 `retro-done` |

### 拒绝与错误

| code | 场景 | 怎么做 |
|---|---|---|
| `ERR_SESSION_CONTEXT_MISSING` | 调用没带会话参数（hook 未装或未生效） | 按 `fix_hint` 安装/检查 hook；**不要自己猜会话号或手填会话参数** |
| `ERR_SLOT_BUSY` | 并发领取时槽被另一领取占住 | 稍后再领；由胜者的回执推进 |
| `ERR_CONTAINER_SLUG_INVALID` | slug 非法 | 修正 slug |
| `ERR_BRIEF_WRITE_FAILED` | 简报落盘失败（领取已回退） | 排除磁盘/路径问题后重领；任务回到领取前状态，无残留 |
| `ERR_PROJECT_NOT_FOUND` | 项目路径解析不到 | 带 `project_path` 重调 |

**先后关系**：建卡与复核（内核工具）之后；worker 执行前。worker 返回不要调本工具结算——结算归 worker 自己的 `submit_task`。

---

## 2. submit_triage —— 提交处置决策（主 agent，代 triage-analyst 提交）

**用途**：把 triage-analyst 的决策交给内核校验并执行。程序只做解析、校验与执行，语义判断在 triage 子代理。
**何时调**：`claim_task` 回执 `triage_required`、triage-analyst 产出决策 JSON 之后。每次提交都计次，同任务至多三次（自该任务最近一次成功结算起算），报告不合格被拒也计一次。

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| 会话参数 | — | **是** | 同 claim_task |
| `project_path` | string | 否 | 同 claim_task |
| `slug` / `local_id` | string | 是 | 受阻任务 |
| `decision.action` | string | 是 | `add-fix / split-remainder / wait-external / escalate` 四取一 |
| `decision.brief` | string | add-fix/split 必填 | 修复卡/余量卡的简报 |
| `decision.title` / `decision.expert` / `decision.tiers` / `decision.acceptance_criteria` | — | add-fix/split 必填 | 同 `add_tasks` 单项形制 |
| `decision.external_container` | string | wait-external 必填 | 等待的外部容器 slug，须存在 |
| `decision.escalation_note` | string | escalate 必填 | 上报内容，随任务保存 |
| `report` | string | 是 | triage 报告正文，不合格被拒 |

### 成功回执

`{ action, applied: {...} }`：add-fix 给新建修复卡 `fix-<n>` 与被阻塞的源任务；split 给余量卡；wait-external 给挂起结果；escalate 给待裁决标记。末尾指引：**回 claim_task 继续。**

### 拒绝

| code | 场景 | 怎么做 |
|---|---|---|
| `ERR_SESSION_CONTEXT_MISSING` | 会话参数缺席 | 同 claim_task |
| `ERR_TRIAGE_ACTION_INVALID` | action 不在四种之内 | 改为四种之一 |
| `ERR_TRIAGE_REPORT_INVALID` | 报告不合格（空、不成结构） | 重派 triage-analyst；本次已计次 |
| `ERR_TRIAGE_ATTEMPTS_EXCEEDED` | 三次用尽，任务已标处置超限 | 任务保持受阻态，按待裁决转达给用户；不要再提交 |
| `ERR_CHAIN_DEPTH_EXCEEDED` | add-fix 将超修复链深度 | 改拆余量卡（split-remainder） |
| `ERR_EXTERNAL_CONTAINER_NOT_FOUND` | wait-external 指向的容器不存在 | 核对 slug 或改用其它动作 |
| `ERR_TRIAGE_EXECUTION_FAILED` | 校验过了但执行失败（首次会缓存决策） | 直接回 `claim_task`：有缓存决策会自动重放；回执 `pending` 说明重放再败已升级待裁决 |
| `ERR_TASK_NOT_FOUND` | 受阻任务键不对 | 核对 |

**先后关系**：`claim_task` 回执要求处置之后；任务记录上的任何一次处置提交都终结在途状态。

---

## 3. create_schedule —— 建编排链（主 agent）

**用途**：按给定顺序给项目建一条编排链。同项目已有开链时被新链替换。
**何时调**：多个容器需要按序推进时。链至少一个节点，空清单被拒。

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `project_path` | string | 否 | 同 claim_task |
| `slugs` | string[] | 是 | 顺序即执行序；每项为容器 slug；至少 1 项 |

（只读工具，不需要会话参数。）

### 成功回执
`{ chain: { open: true, slugs[], head } }`。末尾指引：**从链头容器开始 claim_task。**

### 拒绝
`ERR_SCHEDULE_EMPTY`（空清单）、`ERR_CONTAINER_SLUG_INVALID`（某个 slug 非法）。

---

## 4. update_schedule —— 改编排链（主 agent）

**用途**：向开链追加或移除节点；已收口清单收敛到新清单内。
**何时调**：链推进中需要增删容器时。对已关闭的链不生效。

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `project_path` | string | 否 | 同 claim_task |
| `append` | string[] | 否 | 追加到链尾 |
| `remove` | string[] | 否 | 从链移除；两键至少一非空 |

（只读工具，不需要会话参数。）

### 成功回执
更新后的链快照（同 create_schedule）。末尾指引按新链头给。

### 拒绝
`ERR_SCHEDULE_CLOSED`（链已关闭）、`ERR_SCHEDULE_EMPTY`（改后为空）、`ERR_CONTAINER_SLUG_INVALID`。

---

## 5. stop_schedule —— 停编排链（主 agent）

**用途**：关闭开链并记原因。关闭后编排门恒过（回到无链状态）。
**何时调**：放弃编排、或需要临时脱离链序时。

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `project_path` | string | 否 | 同 claim_task |
| `reason` | string | 是 | 非空，落编排事件 |

（只读工具，不需要会话参数。）

### 成功回执
`{ chain: { open: false, reason } }`。末尾指引：**各容器可独立 claim_task。**

### 拒绝
`ERR_SCHEDULE_CLOSED`（本就无开链）、`ERR_REASON_REQUIRED`。

---

## 6. 会话身份与项目寻址

- **会话参数由 hook 并入工具参数，不供模型填写**：`install` 写入的 `PreToolUse` hook 在每次 Studio 工具调用前，把会话号、工作目录、子代理标识与类型并入工具参数后放行；并入的值覆盖模型自填的同名值。工具定义的参数描述里写明这些参数不供模型填。
- **MCP 连接不承载身份**：没有连接级绑定状态，身份与连接、进程的生命周期无关。
- **会话参数的可信来源只有 hook**：服务端分不清参数是 hook 并入的还是模型填的，以「本次调用带没带」为准。依赖身份的三个工具——`claim_task`、`submit_task`、`review_task_ac`——调用没带会话参数时拒绝（`review_task_ac` 另有 task-kernel 交付的调用者身份入参，hook 并入的值覆盖自填值），错误码 `ERR_SESSION_CONTEXT_MISSING`，`fix_hint` 指向安装 hook；**不要猜会话号，也不要让模型手填会话参数**。只读工具（本文件的 3/4/5 与 `task_stats`）不受影响。
- **项目寻址缺省顺序**：调用携带的会话工作目录（hook 并入）→ MCP 进程工作目录。
- **会话号形制**：任务记录里的领取行记带 agent 前缀的标识，形如 `claude-code:<会话号>`；agent 前缀来自 hook 条目的 `--host` 参数，由 `install --agent` 写入。

## 7. task_stats —— 扩展响应面（入参不变）

**用途**：在一览统计之上返回调度面：运行状态、谁在驱动（各会话的领取情况）、在飞尝试、待裁决事项、就绪计数、编排链。
**何时调**：人查进度；主 agent 收口前盘点；排查「为什么领不到」。

### 参数
与内核版相同：`slug`（可选，缺省整项目）。只读工具，不需要会话参数。

### 响应新增键（调度域提供，内核原键不动）

```json
{
  "total": 0, "byStatus": {}, "unmetPending": 0,
  "run": { "status": "running|awaiting|ended", "startedAt": "", "endedAt": "",
           "driver": { "agent": "claude-code", "sessionId": "claude-code:<id>", "lastClaimAt": "" } },
  "attempts": [ { "slug": "", "localId": "", "expert": "", "sessionId": "", "claimedAt": "",
                  "workerStartedAt": "", "workerStoppedAt": "", "terminalStatus": "",
                  "interceptedOnce": false, "misdispatched": false } ],
  "pendingNotices": [ { "kind": "", "subject": "", "raisedAt": "" } ],
  "chain": { "open": true, "slugs": [], "head": "", "done": [] }
}
```

`run.status`：有待裁决事项即 `awaiting`；有结束时间即 `ended`；其余 `running`。无调度登记时这些键缺省（任务域阶段不出现）。

---

## 8. hook 入口集（宿主自动调用，模型不要调）

### 8.0 公共约定

- **承载**：四个入口统一是 `forge hook <入口> --host <宿主>` 子命令，入口名 `bind-session`、`record-worker-start`、`check-worker-stop`、`check-stop`（下文小节标题用的是内核里的入口标识）。宿主 hook 配置在事件上起这个进程，**标准输入收宿主的 JSON**，子命令在进程内直接装配调度域、打开与 MCP 服务同一个库文件（不经 MCP 调用），**标准输出回宿主约定的 JSON**。
- **退出码恒为 0**，失败原因写标准错误（诊断行）；这样宿主无论把非零退出当什么，hook 都不会被打断。
- **归一与渲染分离**：入口层只做两件事——把宿主输入归一成调度域的输入结构（四个入口的输入结构定义在调度域，`forge` 只做映射），再把内核输出按宿主渲染。拦不拦、注入什么都在内核。
- **内核输出宿主无关**：注入类返回 `{"inject": "<正文>"}`，拦停类返回 `{"stop_reason": "<一句话>"}`，放行返回 `{}`。必填项（如 Antigravity 的 `decision`）由渲染层按宿主补。
- **每次 Studio 工具调用付一次 `forge` 进程启动与开库的开销**；库是 WAL 加忙等待，hook 写径都是短事务，与 MCP 进程并发安全。
- `hook_bind_session` 是唯一有副作用的入口，副作用只是改本次工具调用的参数；三个检查入口只读（「跑完未结算」标记除外）。

### 8.1 hook_bind_session —— 并入会话参数

| | Claude Code | Antigravity |
|---|---|---|
| 宿主事件 | `PreToolUse`，matcher `mcp__forge__` | `PreToolUse`，matcher `call_mcp_tool\|mcp_forge_.*\|invoke_subagent` |
| 输入字段 | 公共：`session_id`、`cwd`；子代理触发另带 `agent_id`、`agent_type`；工具名与原工具输入 | 公共：`conversationId`、`rootConversationId`、`cwd`、`workspacePaths`、`transcriptPath`、`hookEventName`、`modelName`、`lastUserInput`；工具名与原工具参数。`call_mcp_tool` 的参数是 `ServerName`、`ToolName`、`Arguments`；`invoke_subagent` 的参数是 `Subagents` 数组（每项 `Prompt`、`Role`、`TypeName`） |
| 内核做的事 | 把会话号、工作目录（子代理另带标识与类型）并入工具参数后放行 | 同左；另在主会话拦到 `invoke_subagent` 时，按 `Subagents` 每项的 `TypeName` 在任务记录上记一行派发类型，作为该尝试的期望类型 |
| 内核输出 | 放行 `{}`（附带并入后的参数集） | 同左 |

### 8.2 hook_record_worker_start —— 注入 worker 纪律

| | Claude Code | Antigravity |
|---|---|---|
| 宿主事件 | `SubagentStart`（无 matcher） | `SessionStart`（无子代理启停事件；凭 `rootConversationId` ≠ `conversationId` 认出 worker 会话） |
| 输入字段 | `session_id`、`agent_id`、`agent_type` | 同 8.1 公共字段（worker 会话上 `rootConversationId` ≠ `conversationId`） |
| 判定 | 子代理类型（`agent_type` / `TypeName`）等于该会话最近领取的容器里某个在飞尝试的专家名或通用 worker 名，才算这个尝试的 worker；对不上时不注入，在任务记录上记一行偏差 | |
| 内核输出（匹配时） | `{"inject": "<worker 恒定核心段>\n<本档质量门禁>\n任务目录：<路径>\n先读简报：<路径>"}`；不匹配时 `{}` | 同左 |
| 压缩后 | 宿主压缩丢弃这段后，下次启动事件会再注入，每次返回相同内容 | 待真机核实（3.6 第 3 项）：Antigravity 子代理会话是否触发 `SessionStart` 未核实；降级时纪律改写入任务目录下独立的纪律文件，worker 启动后先读 |

注入正文低于宿主单字段上限（Claude Code `additionalContext` 一万字符），简报正文因此不注入、只给路径。

### 8.3 hook_check_worker_stop —— worker 未结算拦停

| | Claude Code |
|---|---|
| 宿主事件 | `SubagentStop`（无 matcher） |
| 输入字段 | `session_id`、`agent_id`、`agent_type`、`stop_hook_active`（宿主内部子代理也触发，`agent_type` 可能为空） |
| 判定 | 按 `agent_id` 找在飞尝试：已结算 → 放行；未结算且本尝试未被拦过 → 拦停一次并标记「被拦」；同尝试第二次未结算停止 → 放行并把任务标为跑完未结算；不属于任何在飞尝试 → 放行 |
| 内核输出 | 拦停 `{"stop_reason": "<一句话>"}`；放行 `{}` |
| **Antigravity** | **没有本入口对应的事件**。worker 会话的结束语义由 `Stop` 上的 `hook_check_stop` 按「`rootConversationId` ≠ `conversationId`」分流承载：记结束时间、只拦一次、跑完未结算的标记，与左侧一致。3.6 第 3 项落空时（子代理会话不触发 `Stop`），worker 结束走不了本语义：守卫无输出、不拦也不标记，任务靠下一次 `claim_task` 回执 `slot_busy` 后由主 agent 转已中断 |

### 8.4 hook_check_stop —— 收尾守卫（与 Antigravity 的 worker 分流）

| | Claude Code | Antigravity |
|---|---|---|
| 宿主事件 | `Stop`（无 matcher） | `Stop` |
| 输入字段 | `session_id`、`cwd` | 公共字段 + `fullyIdle`、`continuationActive`、`terminationReason` |
| 分流 | 只承载主会话收尾守卫 | 先看 `rootConversationId` ≠ `conversationId`：是 worker 会话走 8.3 的 worker 结束语义；是主会话走收尾守卫 |
| 防死循环 | 宿主续跑上限 8 次，每调一次工具清零 | 输入带 `continuationActive`，为真时不拦停；宿主是否有续跑上限未载，以主会话上的拦停次数自兜底——同一运行内累计 8 次后不再拦 |
| 判定（主会话收尾守卫） | 全部满足才拦停：① 本会话在调度——该会话在容器的任务记录里有领取行，且最新一行领取之后还没有终态行，取该会话最近领取的容器；② 工人槽空闲、运行不待裁决、运行未结束；③ 该容器有下一步（与 `claim_task` 同一套计算，不会守卫说该继续、领取却拿不到） | 同左 |
| 内核输出 | 拦停 `{"stop_reason": "<容器名> 还有 N 张就绪任务，调 claim_task"}`（只有一句，不重复回执全文）；其余一切情况 `{}` | 同左 |

没调度过 Studio 工具的会话无效果（任务记录里没有任何领取行属于它）；别的会话在调度与本会话无关；一个会话调度多个容器时守卫取最近领取的容器。

### 8.5 渲染：同一份内核输出在各宿主上的 JSON

**Claude Code**（`PreToolUse` 回 `updatedInput`、`SubagentStart` 回 `additionalContext`、`Stop`/`SubagentStop` 回 `block`）：

```jsonc
// hook_bind_session（PreToolUse，放行 + 并入参数）
{ "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": "allow",
  "updatedInput": { …原工具输入…, "session_id": "…", "cwd": "…", "agent_id": "…?", "agent_type": "…?" } } }

// hook_record_worker_start（SubagentStart，注入）
{ "hookSpecificOutput": { "hookEventName": "SubagentStart",
  "additionalContext": "<worker 恒定核心段>\n<本档质量门禁>\n任务目录：<路径>\n先读简报：<路径>" } }

// hook_check_worker_stop / hook_check_stop（拦停）
{ "decision": "block", "reason": "<一句话>" }
// 放行：输出空（不写任何 JSON）。子代理结束事件上返回任何内容都会让它继续干，收尾守卫同理只在拦停时输出。
```

**Antigravity**（`PreToolUse` 回 `overwrite`、`SessionStart` 回 `injectSteps`、`Stop` 回 `decision: continue` 阻止停止；`PreToolUse` 与 `Stop` 的输出里 **`decision` 必填，放行时渲染层也带**）：

```jsonc
// hook_bind_session（PreToolUse，放行 + 并入参数）
{ "decision": "allow", "overwrite": { "session_id": "…", "cwd": "…" } }

// hook_record_worker_start（SessionStart，注入）
{ "injectSteps": { "systemMessage": "<worker 恒定核心段>\n<本档质量门禁>\n任务目录：<路径>\n先读简报：<路径>" } }

// hook_check_stop（拦停——worker 未结算或收尾守卫）
{ "decision": "continue" }
// 放行：{ "decision": "<非 continue 的值>" }。具体取值官方文档只载明 continue 阻止停止，
// 放行值渲染层按官方 hooks 页为准（见下「官方所述 / 待核实」）。
```

**官方文档所述 / 待真机核实**：

- 官方所述（Claude Code）：hook 公共输入、command 型经 stdin/stdout、`PreToolUse` 的 `updatedInput`、`Stop` 的 `decision: block` + 8 次续跑上限、`SubagentStart` 的 `additionalContext` 与压缩后再注入、`SubagentStop` 可拦停、注入上限一万字符。其中 Claude Code 的真机实测覆盖了 `mcp_tool` 型 hook 与 `SubagentStart`/`SubagentStop`/`Stop` 的行为（spike `.forge/spikes/claude-hook-mcp-tool/`）；**command 型 `PreToolUse` 的 `updatedInput` 对 MCP 工具生效、子代理发起的调用也触发，属 3.6 第 1 项待真机核实**（核实不到时会话参数到不了内核，三个依赖身份的工具按第 6 节拒绝，不猜会话号）。
- 官方所述（Antigravity）：`hooks.json` 位置、只支持 command 型、事件集无子代理启停、公共输入与 `rootConversationId` 语义、`PreToolUse` 的 `decision` 必填与 `overwrite` 浅合并、`Stop` 的 `decision: continue` 与 `continuationActive`、MCP 懒加载与 `eager`。**待真机核实**（本期不做 Antigravity 真机，3.6 第 2/3/5/6 项，真机补验归能力管理节点）：`overwrite` 对 Studio 工具生效与否；子代理会话是否触发 `SessionStart`/`Stop`；非零退出是否按失败放行、hook 命令的工作目录（处置措施不依赖其结论——退出码恒为 0、命令写绝对路径照做）；`Stop` 放行的 `decision` 具体取值与是否有续跑上限。

### 8.6 hook 配置要点与摘除规则（装 forge 的开发者）

- **Claude Code**：`install --agent claude` 把四个事件条目写入用户级 `~/.claude/settings.json` 或项目级 `<项目>/.claude/settings.json` 的 `hooks` 键（示意见 spec 附录 A）：`PreToolUse` matcher `mcp__forge__`，`SubagentStart`、`SubagentStop`、`Stop` 无 matcher；全部 command 型，命令为 `"<forge 绝对路径>" hook <入口> --host claude-code`，`timeout: 10`。`hooks` 是 `settings.json` 的唯一入口，条目跨层级合并而非替换。
- **Antigravity**：`install --agent agy` 把三个事件条目写入用户级 `~/.gemini/config/hooks.json` 或项目级 `.agents/hooks.json` 的 `forge-studio` 键下：`PreToolUse` matcher `call_mcp_tool|mcp_forge_.*|invoke_subagent`，`SessionStart`、`Stop` 无 matcher；命令为 `"<forge 绝对路径>" hook <入口> --host agy`，`timeout: 10`。本期不装 Antigravity 的 worker 定义、专家、技能与 MCP 条目（裁决 40，归能力管理节点）。
- **不碰别人的内容**：所有写入条目带本应用标记；重复 install 不产生重复条目；uninstall 只摘带标记的条目，配置文件其余内容不动。
- **Antigravity 的两处处置**：退出码恒为 0、失败落诊断；命令写 `forge` 绝对路径（官方未载明非零退出语义与工作目录，处置不依赖其结论）。

### 8.7 从安装到第一次拦停（最短步骤）

**Claude Code**：

1. `forge install --agent claude`（写 `settings.json` hook 条目、专家定义、技能）并登记 MCP 服务（`claude mcp add` 或 `.mcp.json` 的 `forge` 条目，`args: ["mcp"]`）。
2. 新开 Claude Code 会话，说「调度 <容器>」。主 agent 调 `claim_task`：`PreToolUse` hook 先把会话参数并入工具参数，任务记录落一行领取行。
3. 主 agent 按回执专家名派 subagent：`SubagentStart` 触发 `hook_record_worker_start`，worker 上下文开头被注入纪律（先于首条提示）。
4. 让 worker 不调 `submit_task` 直接结束：`SubagentStop` 触发 `hook_check_worker_stop`，返回 `{"decision":"block","reason":"先调 submit_task 结算"}`——worker 被拦停继续干，这就是第一次拦停。第二次仍未结算则放行，任务标为跑完未结算。

**Antigravity**（本期只到契约，真机走通归能力管理节点）：

1. `forge install --agent agy`（只写用户级 `~/.gemini/config/hooks.json` / 项目级 `.agents/hooks.json` 的 hook 条目；不装 worker 定义、专家、技能与 MCP 条目）。
2. 新开会话。子代理会话启动触发 `SessionStart` → `hook_record_worker_start` 凭 `rootConversationId` ≠ `conversationId` 认出 worker，回 `injectSteps.systemMessage` 注入纪律。
3. 主会话调 `invoke_subagent` 时 `PreToolUse` → `hook_bind_session` 回 `{"decision":"allow","overwrite":{…}}`，并按 `TypeName` 在任务记录上记一行派发类型。
4. worker 会话结束前触发 `Stop` → `hook_check_stop` 分流到 worker 结束语义，未结算则回 `{"decision":"continue"}` 拦停——这就是第一次拦停。主会话提前收尾同理走收尾守卫；`continuationActive` 为真时不拦。
