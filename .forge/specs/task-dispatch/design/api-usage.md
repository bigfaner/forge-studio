# 调度工具使用说明（调度技能作者、装 forge-cli 的开发者、接宿主 hook 的人读本即可）

上游内核的十一个任务工具见 [task-kernel/design/api-usage.md](../../task-kernel/design/api-usage.md)，本文不重复。本文覆盖调度域新增的 **5 个对外工具**、**4 个 hook 专用工具**，以及 `task_stats` 的调度扩展面。

调用前只需知道四件事：

- **回执驱动**：`claim_task` 的回执有七种，每种自带「下一步该做什么」。照回执行动，不需要另记流程图；回执自足，不要求先读过调度技能。
- **工人槽**：同一容器同时只允许 1 张任务处于进行中（首期固定）。被占时领取不生效，回执告诉你占槽的任务。
- **编排链**：一个项目至多一条开链；链外的容器领不到。没建链时任何容器都能领。
- **hook 不是你调的**：`hook_` 前缀的四个工具由宿主在固定事件上自动调用，模型与人都不要手动调（`hook_bind_session` 被手动调用会改写本连接的绑定）。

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
| `project_path` | string | 否 | 项目路径；缺省取绑定会话工作目录，再缺省取 MCP 进程工作目录 |
| `slug` | string | 是 | 容器 slug |

### 成功回执：七种形态

回执含 `kind` 字段，七取一。每种都带下一步指令文本；除「领到」外不改变任何任务状态。

| kind | 场景 | 关键字段 | 该做什么 |
|---|---|---|---|
| `claimed` | 领到 | `taskKey{slug,localId}`、`expert`、`briefPath`、`expertMissing?`（true 时另给 `genericWorker` 名）、`instruction` | 按回执给的专家名派原生 subagent，提示写执行哪张任务、读简报路径。专家未安装时改派回执给的通用 worker 名 |
| `triage_required` | 受阻任务要求处置 | `taskKey`、`promptPath`（处置提示词文件） | 派 `triage-analyst`，读提示词产出决策 JSON，然后调 `submit_triage` |
| `triage_in_progress` | 处置进行中 | `taskKey` | 等 triage 结果，不要重复派；下次领取会再判定 |
| `slot_busy` | 工人槽被占 | `taskKey`（在飞任务）、`inFlightFor`（已进行时长） | 在飞任务已结束却没结算时，经用户同意后用 `transition_task` 转已中断，再领 |
| `chain_rejected` | 被编排门拒 | `code`（removed-from-chain / prev-not-retro-done / not-head）、`head`（当前链头） | 转达不绕过；按 `head` 先推进链头容器 |
| `pending` | 运行待人 | `pendingItems[]` | 转达待人事项并停 |
| `no_tasks` | 没有任务 | `closingGuidePath`（收口指引文件） | 按指引执行收口三步：逐张 `review_task_ac` → 有修复卡再 `claim_task` → 记 `retro-done` |

### 拒绝与错误

| code | 场景 | 怎么做 |
|---|---|---|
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
| `project_path` | string | 否 | 同 claim_task |
| `slug` / `local_id` | string | 是 | 受阻任务 |
| `decision.action` | string | 是 | `add-fix / split-remainder / wait-external / escalate` 四取一 |
| `decision.brief` | string | add-fix/split 必填 | 修复卡/余量卡的简报 |
| `decision.title` / `decision.expert` / `decision.tiers` / `decision.acceptance_criteria` | — | add-fix/split 必填 | 同 `add_tasks` 单项形制 |
| `decision.external_container` | string | wait-external 必填 | 等待的外部容器 slug，须存在 |
| `decision.escalation_note` | string | escalate 必填 | 上报内容，随任务保存 |
| `report` | string | 是 | triage 报告正文，不合格被拒 |

### 成功回执

`{ action, applied: {...} }`：add-fix 给新建修复卡 `fix-<n>` 与被阻塞的源任务；split 给余量卡；wait-external 给挂起结果；escalate 给待人标记。末尾指引：**回 claim_task 继续。**

### 拒绝

| code | 场景 | 怎么做 |
|---|---|---|
| `ERR_TRIAGE_ACTION_INVALID` | action 不在四种之内 | 改为四种之一 |
| `ERR_TRIAGE_REPORT_INVALID` | 报告不合格（空、不成结构） | 重派 triage-analyst；本次已计次 |
| `ERR_TRIAGE_ATTEMPTS_EXCEEDED` | 三次用尽，任务已标处置超限 | 任务按待人转达给用户；不要再提交 |
| `ERR_CHAIN_DEPTH_EXCEEDED` | add-fix 将超修复链深度 | 改拆余量卡（split-remainder） |
| `ERR_EXTERNAL_CONTAINER_NOT_FOUND` | wait-external 指向的容器不存在 | 核对 slug 或改用其它动作 |
| `ERR_TRIAGE_EXECUTION_FAILED` | 校验过了但执行失败（首次会缓存决策） | 直接回 `claim_task`：有缓存决策会自动重放；回执 `pending` 说明重放再败已升级待人 |
| `ERR_TASK_NOT_FOUND` | 受阻任务键不对 | 核对 |

**先后关系**：`claim_task` 回执要求处置之后；处置簿的任何一次提交都终结在途状态。

---

## 3. create_schedule —— 建编排链（主 agent）

**用途**：按给定顺序给项目建一条编排链。同项目已有开链时被新链替换。
**何时调**：多个容器需要按序推进时。链至少一个节点，空清单被拒。

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `project_path` | string | 否 | 同 claim_task |
| `slugs` | string[] | 是 | 顺序即执行序；每项为容器 slug；至少 1 项 |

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

### 成功回执
`{ chain: { open: false, reason } }`。末尾指引：**各容器可独立 claim_task。**

### 拒绝
`ERR_SCHEDULE_CLOSED`（本就无开链）、`ERR_REASON_REQUIRED`。

---

## 6. task_stats —— 扩展响应面（入参不变）

**用途**：在一览统计之上返回调度面：运行状态、调度表（谁在驱动）、尝试记录、待人事项、就绪计数、编排链。
**何时调**：人查进度；主 agent 收口前盘点；排查「为什么领不到」。

### 参数
与内核版相同：`slug`（可选，缺省整项目）。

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

`run.status`：有待人事项即 `awaiting`；有结束时间即 `ended`；其余 `running`。无调度登记时这些键缺省（任务域阶段不出现）。

---

## 7. hook 专用工具（宿主自动调用，模型不要调）

四个工具由 `install` 写进 Claude Code 的 `settings.json`（附录 A 示意），事件触发时宿主以 `mcp_tool` 型直接调用。**描述首行都写明由宿主自动调用。**

### 7.1 hook_bind_session（PreToolUse，绑定会话）

- **触发**：主 agent 或子代理调任一 `mcp__forge__*` 工具之前。
- **入参来源**：hook 输入的 `session_id`、`cwd`；`agent_id` 出现即表示本次调用来自子代理。
- **效果**：主 agent 的调用把会话号与工作目录绑到当前连接（后到生效），并标记本次调用者类别为主 agent；子代理的调用**不改绑定**，只把本次调用者类别标记为 worker（worker 结算时内核据此拒绝它调 `review_task_ac`）。
- **返回**：无内容，放行。
- 会话号由此进入调度表（带 agent 前缀，形如 `claude-code:<会话号>`）。核实「连接与会话不一一对应」后，改记连接标识并标注来源。

### 7.2 hook_record_worker_start（SubagentStart，注入 worker 纪律）

- **触发**：子代理启动。
- **入参**：`session_id`、`agent_id`、`agent_type`。
- **匹配**：`agent_type` 等于本会话最近领取的容器里某个在飞尝试的专家名或通用 worker 名，才算该尝试的 worker；对不上时不注入，进度记一笔偏差，返回空。
- **返回**（匹配时）：

```json
{
  "hookSpecificOutput": {
    "hookEventName": "SubagentStart",
    "additionalContext": "<worker 恒定核心段>\n<本档质量门禁>\n任务目录：<路径>\n先读简报：<路径>"
  }
}
```

- 同一尝试的重复启动事件返回相同内容；长度低于宿主单字段上限（一万字符）。

### 7.3 hook_check_worker_stop（SubagentStop，未结算拦停）

- **触发**：子代理结束前。
- **入参**：`session_id`、`agent_id`、`agent_type`（宿主内部子代理可能为空）。
- **判定**：按 `agent_id` 找到对应在飞尝试：
  - 任务已结算 → 返回空，放行；
  - 未结算且本次尝试未被拦过 → 返回拦停，理由为「先调 submit_task 结算」，并在尝试记录标记已拦；
  - 同一尝试第二次未结算停止 → 返回空放行，并把任务标为跑完未结算（此后主 agent 可 `transition_task` 转已中断）；
  - 不属于任何在飞尝试 → 返回空。
- **返回（拦停时）**：`{ "decision": "block", "reason": "<一句话>" }`。**放行时绝不返回任何内容**——子代理结束事件上返回任何内容都会让它继续干。

### 7.4 hook_check_stop（Stop，收尾守卫）

- **触发**：主 agent 结束响应前（每个宿主会话都会触发，未绑定的连接零开销返回）。
- **入参**：`session_id`、`cwd`。
- **判定顺序**（全部满足才拦停）：
  1. 本连接绑定过会话，且调度表里有一条未结束的驱动行、其会话号等于绑定会话号（即「本会话在调度」）；取该会话最近领取的容器；
  2. 工人槽空闲、运行不待人、运行未结束；
  3. 该容器有下一步（与 `claim_task` 同一套计算，不会说该继续却领不到）。
- **返回（拦停时）**：`{ "decision": "block", "reason": "<容器名> 还有 N 张就绪任务，调 claim_task" }`——只有一句。其余一切情况返回空，主 agent 正常结束。

### hook 安装要点（装 forge-cli 的开发者）

- `install --agent claude` 把附录 A 的四个事件条目写入 `settings.json`，条目带本应用标记；重复 install 不重复写入，uninstall 只摘带标记的条目。
- MCP 登记（`claude mcp add` / `.mcp.json`）必须带 `env: { "FORGE_AGENT": "<agent 名>" }`，服务进程启动时读它作 agent 标识；缺了它调度表记不出谁在驱动。
- hook 输入里 `${session_id}`、`${cwd}`、`${agent_id}`、`${agent_type}` 由宿主在调用时替换，安装资产原样写入占位符。
- 三项待真机核实（连接同一性、连接↔会话一一对应、worker 定义 `tools` 能否写 MCP 工具名）的结论只影响绑定来源与 worker 工具收窄的写法，不影响上表判定逻辑；核实不到时按 spec 3.6 的处置降级。
