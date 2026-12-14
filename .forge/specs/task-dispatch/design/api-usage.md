# 调度工具与回执使用说明（调度技能作者、装 forge 的开发者、接宿主 hook 的人读本即可）

上游内核的基础任务工具见 [task-kernel/design/api-usage.md](../../task-kernel/design/api-usage.md)。本文覆盖调度域新增的 **6 个对外工具**、调度场景下面向 worker 与收口的 **3 个联动工具回执**、`task_stats` 扩展面，以及 **4 个 hook 入口**（`forge hook <入口> --host <宿主>` 子命令，不是 MCP 工具）与两宿主安装。

## 0. 整体流程与统一回执形制

```mermaid
flowchart TB
    subgraph S0["① 会话前半段（未绑定）"]
        CHAT["主 agent 正常对话 / 写规格 / 建卡"] --> STOP0["Stop → forge hook stop<br/>无活跃绑定 → 放行"]
    end

    subgraph S1["② 首次绑定与步进领取"]
        U["用户：调度 &lt;容器&gt;"] --> CLAIM["主 agent 首次调 claim_task(slug)"]
        CLAIM --> BIND["写 run.opened 绑定 session_id ↔ task-loop<br/>原子领出任务 1"]
        BIND --> REC1["render_claim_receipt<br/>返回极简回执（零简报正文）"]
    end

    subgraph S2["③ 派发：双通道零文件注入"]
        REC1 --> DISP["主 agent 按专家名派原生 subagent<br/>提示仅写一句：执行 &lt;slug&gt;/&lt;local_id&gt;"]
        DISP --> PRE["PreToolUse · forge hook pre-tool-use<br/>命中当前执行尝试 → 内存现拼完整任务简报<br/>改写为 worker 首条 prompt"]
        PRE --> START["SubagentStart / SessionStart · forge hook worker-start<br/>系统提示注入：dsh 核心段八节（含第 1/5/6 节 submit_task 义务）<br/>+ 本档门禁 + 任务键/目录 + submit-task 技能指引"]
    end

    subgraph S3["④ worker 执行与结算（三层防线）"]
        START --> WORK["worker 按首条 prompt 执行并过质量门<br/>逐条核查 [AC-N]（按需加载 submit-task 技能）"]
        WORK -->|"正常收尾"| SUB["worker 调 submit_task(success / blocked)"]
        WORK -.->|"忘结算欲结束"| WSTOP["SubagentStop / worker Stop · forge hook worker-stop<br/>首次拦停并指名任务键要求调 submit_task；<br/>二次放行并标 exited_without_submit"]
        WSTOP -.->|"补交"| SUB
        SUB --> SETTLE["内核结算四道门 → SettleHook 后处理五步 → 释放并发名额<br/>回执指示 worker 汇报摘要并立即结束回合"]
    end

    subgraph S4["⑤ 主会话 Stop 自动步进、暂离解绑与收尾"]
        SETTLE --> MEND["主 agent 记摘要并结束本轮 → 触发 Stop"]
        MEND -.->|"用户中途暂离"| UNB["主 agent 调 unbind_session<br/>写 run.driver_detached 解绑（不动运行与并发名额）"]
        UNB --> FREE
        MEND --> CSTOP["forge hook stop 命中活跃绑定<br/>先自动退回超时未启动尝试(attempt.released)<br/>再执行同款 claim_step + render_claim_receipt"]
        CSTOP -->|"claimed / triage_required"| NEXT["拦停并原样返回 claim_task 回执<br/>Claude: block+reason / Agy: continue+reason"]
        NEXT --> DISP
        CSTOP -->|"no_claimable_tasks（池空）"| CLOSE["写 run.ended 解绑 · 记 first-pass-complete<br/>拦停一次原样返回内联收尾指引"]
        CLOSE --> REV["主 agent 逐张 review_task_ac<br/>有修复卡再 claim_task 重开；全过记 retro-done"]
        REV --> FREE["收尾后再触发 Stop → 已解绑，直接放行"]
    end
```

### 统一回执形制（对齐 `crates/forge-mcp/src/render.rs`）

全部写工具与 `forge hook stop` 的回执严格遵循四段结构，**自足指导调用方，不假设模型已读过技能**：

1. **首行结论**：状态符（`✓` 成功 / `⚠` 需处置或待裁决 / `⏳` 等待或占用 / `✗` 拒绝）+ 一句话结果。
2. **`json:` 载荷行**：单行紧凑 JSON，供模型与程序精确提取字段（禁止解析中文文案）。
3. **`-` 关键事实行**：只列决策所需事实，不塞简报正文或长输出。
4. **`下一步：` 行动指令行**：写明**角色分工、立即要做的下一步、以及禁止越界的红线**（主 agent 不代为结算、worker 结算后立即汇报结束不续领）。

### 统一错误信封（按 `code` 分支，禁止匹配 `message` 文案）

所有失败统一返回结构化错误，示例：

```json
// 示例 1：未带 hook 并入的会话参数（claim_task / submit_task / review_task_ac 拒收）
{
  "code": "ERR_SESSION_CONTEXT_MISSING",
  "message": "缺少 hook 注入的会话上下文（session_id / cwd）",
  "fix_hint": "请先运行 forge install --agent claude（或 agy）安装 hook 并重启会话；不要手填或猜测 session_id"
}

// 示例 2：worker 结算未过 AC 门（零落库）
{
  "code": "ERR_AC_CRITERIA_MISMATCH",
  "message": "ac_results 条数不符：2 项，任务定义 3 条判据——须同数同序逐条对齐",
  "fix_hint": "对照首条 prompt 中的验收条件清单（或调用 query_task）补齐全部 3 条判据并附证据后重新调用 submit_task"
}

// 示例 3：阻塞处置超过 3 次上限（任务保持 blocked，已落待裁决）
{
  "code": "ERR_TRIAGE_ATTEMPTS_EXCEEDED",
  "message": "任务 task-dispatch/1.3 自最近成功结算起已用尽 3 次处置上限，已标为待裁决（triage_over_limit）",
  "fix_hint": "不要继续提交 submit_triage；请将受阻原因与历次处置结果转达用户并等待裁决"
}
```

---

## 1. claim_task —— 步进领取与首次绑定（主 agent）

**用途**：领下一张任务，并在首次成功进入调度时绑定本会话与该容器的 task-loop。领取、并发上限、编排门、受阻处置判定都在这一次调用里完成。
**何时调**：开始调度某容器时（必调一次以建立绑定）；收尾流程里有修复卡要重跑时；或在 worker 返回后主动提前领取下一张时。不要并发调（两个并发领取恰有一个生效，另一个回执达到并发上限）。

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `project_path` | string | 否 | 项目路径；缺省取调用携带的会话工作目录（hook 并入），再缺省取 MCP 进程工作目录 |
| `slug` | string | 是 | 容器 slug |
| 会话参数 | — | **是** | `session_id`、`cwd`（子代理另带 `agent_id`、`agent_type`）。**由 hook 并入，不供模型填写**；缺席即被拒，见第 7 节 |

### 会话绑定规则

- 回执为 `claimed` 或 `triage_required`：在单表 `dispatch_events` 的 `run` 流写 `run.opened`（首次或重开）或 `run.driver_attached`（接管），把本 `session_id` 绑定为容器的活跃驱动会话。
- 回执为 `schedule_blocked`、他人占满并发名额的 `concurrency_limit_reached`、他会话处置待提交的 `triage_in_progress` 或既成 `awaiting_human`：**不建立也不窃取**活跃绑定。
- 回执为 `no_claimable_tasks`：仅在容器存在未结束运行时写 `run.ended` 解除活跃绑定（从未开启过运行的容器不写孤立 `run.ended`）。
- 同一会话中途对另一容器成功进入调度时自动改绑到最新容器；不新增解绑或停循环工具。

### 成功回执：七种形态与完整原文示例

以下正文由 `forge-mcp` 的单源 `render_claim_receipt` 生成，**`claim_task` 工具与 `forge hook stop` 拦停 `reason` 原样共用**：

#### ① `claimed`（专家已安装 · 正常领取 / 续接已中断任务）

```text
✓ 已领取任务：task-dispatch/1.2（第 1 次尝试）
json: {"kind":"claimed","slug":"task-dispatch","localId":"1.2","attemptSeq":1,"expert":"feature-builder","expertMissing":false,"resumed":false}
- 标题：实现 dispatch_events 单表迁移与按流查询
- 派发子代理：feature-builder
- 注入说明：完整任务简报将由 PreToolUse 自动改写为子代理首条 prompt，工作纪律与门禁由启动 hook 注入系统提示
下一步：立即派发原生子代理（子代理类型必须填 feature-builder，提示只写一句「执行 task-dispatch/1.2」）；不要把简报正文贴进主会话；worker 返回后只记录摘要，绝不代为调用 submit_task
```

*续接 `interrupted` 任务时，标题注明「续接已中断任务」、`resumed` 为 `true`（简报内自动带 `<resume>` 续跑段）。*

#### ② `claimed`（指定专家未安装 · 改派通用 worker）

```text
✓ 已领取任务：task-dispatch/2.1（第 1 次尝试 · 指定专家未安装）
json: {"kind":"claimed","slug":"task-dispatch","localId":"2.1","attemptSeq":1,"expert":"perf-tuner","expertMissing":true,"genericWorker":"forge-worker","resumed":false}
- 标题：核验三条热路径索引查询计划
- 专家状态：指定专家 perf-tuner 未在当前宿主安装，已提供通用 worker：forge-worker
- 注入说明：完整任务简报与工作纪律将由 hook 按通用 worker 自动注入
下一步：立即派发原生子代理（子代理类型填 forge-worker，提示只写一句「执行 task-dispatch/2.1」）；worker 返回后只记录摘要，绝不代为调用 submit_task
```

#### ③ `triage_required`（受阻且无活后继 · 要求处置）

```text
⚠ 需要阻塞处置：task-dispatch/1.3
json: {"kind":"triage_required","slug":"task-dispatch","localId":"1.3","attemptCount":1,"maxAttempts":3,"remainingFixDepth":5}
- 受阻原因：cargo gate 报 forge-dispatch 缺少 rusqlite 白名单登记
- 处置余量：已提交 1 / 3 次；剩余修复链深度 5
- 注入说明：完整处置提示词（简报、阻塞原因、池快照、执行记录、复发链与链深余量）将由 PreToolUse 自动注入为 triage-analyst 首条 prompt
下一步：立即派发原生子代理（子代理类型必须填 triage-analyst，提示只写一句「处置受阻任务 task-dispatch/1.3」）；收到报告与决策 JSON 后调用 submit_triage(slug="task-dispatch", local_id="1.3", decision=..., report=...)；不要自行建卡或绕过处置
```

#### ④ `triage_in_progress`（处置进行中）

```text
⏳ 处置进行中：task-dispatch/1.3
json: {"kind":"triage_in_progress","slug":"task-dispatch","localId":"1.3"}
- 状态：该受阻任务已发起处置，正在等待 submit_triage 提交决策结果
下一步：不要重复派发 triage-analyst；待 triage-analyst 返回报告与决策 JSON 后调用 submit_triage，再继续推进
```

#### ⑤ `concurrency_limit_reached`（达到并发上限）

```text
⏳ 达到并发上限：task-dispatch/1.2 正在进行中
json: {"kind":"concurrency_limit_reached","slug":"task-dispatch","localId":"1.2","elapsedSecs":420,"workerStarted":true,"exitedWithoutSubmit":false}
- 执行中任务：task-dispatch/1.2（已进行 420 秒；worker 已启动；是否未结算退出：否）
- 约束：同一容器同时只允许 1 张任务处于进行中
下一步：等待执行中 worker 完成并由其自行调用 submit_task；若 exitedWithoutSubmit=true（worker 已结束却未结算），须先向用户说明并征得同意，再调用 transition_task(slug="task-dispatch", local_id="1.2", to_status="interrupted", reason="...") 后重新 claim_task；绝不代为调用 submit_task
```

#### ⑥ `schedule_blocked`（被编排门拒）

```text
✗ 编排门拒绝：容器 task-dispatch 暂不可领取
json: {"kind":"schedule_blocked","slug":"task-dispatch","code":"prev_not_completed","head":"task-kernel","prevSlug":"task-kernel","slugs":["task-kernel","task-dispatch"]}
- 原因：上一节点 task-kernel 尚未登记 retro-done 收口（code=prev_not_completed；其余可能值：not_head / not_in_schedule）
- 当前链头：task-kernel
下一步：向用户如实转达编排链顺序并停止领取 task-dispatch，不要绕过编排门；请先推进链头容器 task-kernel 完成收口，或经用户同意后用 update_schedule / stop_schedule 调整编排链
```

#### ⑦ `awaiting_human`（运行待裁决）

```text
⚠ 运行待裁决：容器 task-dispatch 存在需人工介入的事项
json: {"kind":"awaiting_human","slug":"task-dispatch","escalations":[{"kind":"triage_over_limit","localId":"1.3","raisedAt":"2026-12-14T03:10:00.000Z","detail":"处置提交已达 3 次上限"}]}
- 待裁决 1：[triage_over_limit] task-dispatch/1.3 — 处置提交已达 3 次上限（2026-12-14T03:10:00.000Z）
下一步：将上述待裁决事项完整转达给用户并暂停该容器推进，不要继续派发或绕过；待用户裁决并解除对应状态（受阻三类转离 blocked，branch_check_rollback_failed 转离 completed）后再调用 claim_task 恢复
```

#### ⑧ `no_claimable_tasks`（没有可领取任务 · 内联收尾指引）

```text
✓ 没有可领取任务：容器 task-dispatch 本轮执行完毕（已解除活跃会话绑定）
json: {"kind":"no_claimable_tasks","slug":"task-dispatch","runEnded":true,"firstPassRecorded":true,"pendingReview":["1.1","1.2","1.3"]}
- 收尾指引（按序执行，无需另读外部文件）：
  1. 交叉评审：逐张核对本容器已完成且带判据的任务（1.1、1.2、1.3），对照真实代码与测试证据调用 review_task_ac(slug="task-dispatch", local_id="<id>", results=[...])
  2. 返工重跑：若任意任务复核未达成，内核会自动把该任务转已中断并派生修复卡——此时再调用 claim_task(slug="task-dispatch") 重开运行、重新绑定本会话并派发修复卡
  3. 容器收尾：待全部任务复核通过且无待修卡后，调用 record_impl_checkpoint(slug="task-dispatch", mark="retro-done") 落库四项飞轮指标并推进编排链与规格目标
下一步：从第 1 步开始对 1.1、1.2、1.3 逐张执行 review_task_ac；若 pendingReview 为空则直接调用 record_impl_checkpoint(slug="task-dispatch", mark="retro-done")
```

### 拒绝与错误码

| code | 场景 | 怎么做 |
|---|---|---|
| `ERR_SESSION_CONTEXT_MISSING` | 调用没带会话参数（hook 未装或未生效） | 按 `fix_hint` 安装/检查 hook；**不要猜会话号或手填会话参数** |
| `ERR_CONCURRENCY_LIMIT_REACHED` | 并发领取时另一调用先占满并发名额 | 稍后再领；由胜者的回执推进 |
| `ERR_CONTAINER_SLUG_INVALID` | slug 非法 | 修正 slug |
| `ERR_PROJECT_NOT_FOUND` | 项目路径解析不到 | 带 `project_path` 重调 |

---

### 1.x unbind_session —— 解除本会话的活跃绑定（主 agent，裁决 53）

- **何时调**：用户要暂离调度、继续普通对话时调一次。只解除本会话与容器的活跃绑定并记 `run.driver_detached`；容器运行、池里的任务与并发名额都不动，之后结束响应不再自动领取。
- **参数**：`project_path`（可选，同 claim_task 的寻址缺省）、`slug`（可选，缺省取本会话最新的活跃绑定）、会话参数（由 hook 并入，不供模型填写）。
- **成功回执**：`{"kind":"unbound","slug":"…"}`，末尾一句下一步指引：`再调 claim_task 可重新绑定并继续调度`。
- **拒绝**：本会话没有活跃绑定时返回 `ERR_NOT_BOUND`，零写入。

---

## 2. submit_triage —— 提交处置决策（主 agent，代 triage-analyst 提交）

**用途**：把 `triage-analyst` 的决策交给内核校验并执行。程序只做解析、校验与执行，语义判断在 triage 子代理。
**何时调**：收到 `triage_required` 回执、派发 `triage-analyst` 拿到报告与决策 JSON 之后。每次提交都在 `dispatch_events` 的 `triage` 流留痕并计次，同任务至多三次（自最近一次成功结算起算），报告不合格被拒也计一次。

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| 会话参数 | — | **是** | 同 `claim_task` |
| `project_path` | string | 否 | 同 `claim_task` |
| `slug` / `local_id` | string | 是 | 受阻任务 |
| `decision.action` | string | 是 | `add-fix / split-remainder / wait-external / escalate` 四取一 |
| `decision.brief` | string | add-fix/split 必填 | 修复卡/余量卡的简报 |
| `decision.title` / `decision.expert` / `decision.tiers` / `decision.acceptance_criteria` | — | add-fix/split 必填 | 同 `add_tasks` 单项形制 |
| `decision.external_container` | string | wait-external 必填 | 等待的外部容器 slug，须存在 |
| `decision.escalation_note` | string | escalate 必填 | 上报内容，随任务保存 |
| `report` | string | 是 | triage 报告正文，不合格被拒 |

### 成功回执示例（四种动作）

#### ① `add-fix`

```text
✓ 处置已执行：task-dispatch/1.3（add-fix）
json: {"action":"add-fix","slug":"task-dispatch","localId":"1.3","derivedTask":{"slug":"task-dispatch","localId":"fix-1"},"sourceBlocked":true}
- 新建修复卡：task-dispatch/fix-1（源任务 task-dispatch/1.3 保持受阻并等待 fix-1 完成自动恢复）
下一步：调用 claim_task(slug="task-dispatch")（或直接结束本轮由 Stop hook 自动领出修复卡 fix-1）并按回执派发 worker
```

#### ② `split-remainder`

```text
✓ 处置已执行：task-dispatch/1.3（split-remainder）
json: {"action":"split-remainder","slug":"task-dispatch","localId":"1.3","derivedTasks":[{"slug":"task-dispatch","localId":"1.4"}]}
- 新建余量卡：task-dispatch/1.4
下一步：调用 claim_task(slug="task-dispatch")（或直接结束本轮由 Stop hook 自动领取下一张就绪任务）
```

#### ③ `wait-external`

```text
✓ 处置已执行：task-dispatch/1.3（wait-external）
json: {"action":"wait-external","slug":"task-dispatch","localId":"1.3","externalContainer":"task-kernel","suspended":true}
- 处理结果：task-dispatch/1.3 已挂起，等待外部容器 task-kernel 完成
下一步：调用 claim_task(slug="task-dispatch") 继续领取本容器其它就绪任务；若本容器无其它就绪任务，请先推进外部容器 task-kernel
```

#### ④ `escalate`

```text
⚠ 处置已上报待裁决：task-dispatch/1.3（escalate）
json: {"action":"escalate","slug":"task-dispatch","localId":"1.3","escalationKind":"escalated","taskStatus":"blocked"}
- 上报说明：涉及受保护 lints/src/lib.rs 改动，需用户明确授权后方可继续
- 状态：任务保持 blocked 态，已记待裁决（escalated）
下一步：将上述上报说明完整转达给用户并暂停该容器调度，不要继续领取；待用户决定并解除阻塞后再恢复
```

### 拒绝

| code | 场景 | 怎么做 |
|---|---|---|
| `ERR_SESSION_CONTEXT_MISSING` | 会话参数缺席 | 同 `claim_task` |
| `ERR_TRIAGE_ACTION_INVALID` | action 不在四种之内 | 改为四种之一 |
| `ERR_TRIAGE_REPORT_INVALID` | 报告不合格（空、不成结构） | 重派 `triage-analyst`；本次已计次 |
| `ERR_TRIAGE_ATTEMPTS_EXCEEDED` | 三次用尽，任务已标处置超限 | 任务保持受阻态，按待裁决转达给用户；不要再提交 |
| `ERR_CHAIN_DEPTH_EXCEEDED` | `add-fix` 将超修复链深度 | 改拆余量卡（`split-remainder`） |
| `ERR_EXTERNAL_CONTAINER_NOT_FOUND` | `wait-external` 指向的容器不存在 | 核对 slug 或改用其它动作 |
| `ERR_TRIAGE_EXECUTION_FAILED` | 校验过了但执行失败（首次会缓存决策） | 直接回 `claim_task`：有缓存决策会自动重放；回执 `awaiting_human` 说明重放再败已升级待裁决 |
| `ERR_TASK_NOT_FOUND` | 受阻任务键不对 | 核对 |

---

## 3. create_schedule —— 建编排链（主 agent）

**用途**：按给定顺序给项目建一条编排链。同项目已有开链时被新链替换。（不依赖会话身份，不需要会话参数。）

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `project_path` | string | 否 | 同 `claim_task` |
| `slugs` | string[] | 是 | 顺序即执行序；每项为容器 slug；至少 1 项 |

### 成功回执示例

```text
✓ 编排链已创建（共 2 个容器）
json: {"chain":{"open":true,"slugs":["task-kernel","task-dispatch"],"done":[],"head":"task-kernel"}}
- 执行顺序：task-kernel → task-dispatch
- 当前链头：task-kernel
下一步：调用 claim_task(slug="task-kernel") 从链头容器开始调度；未完成当前链头收口前不要跳领后续容器
```

### 拒绝
`ERR_SCHEDULE_EMPTY`（空清单）、`ERR_CONTAINER_SLUG_INVALID`（某个 slug 非法）。

---

## 4. update_schedule —— 改编排链（主 agent）

**用途**：向开链追加或移除节点；已完成节点清单收敛到新清单内。对已关闭的链不生效。（不需要会话参数。）

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `project_path` | string | 否 | 同 `claim_task` |
| `append` | string[] | 否 | 追加到链尾 |
| `remove` | string[] | 否 | 从链移除；两键至少一非空 |

### 成功回执示例

```text
✓ 编排链已更新（共 3 个容器）
json: {"chain":{"open":true,"slugs":["task-kernel","task-dispatch","gui-board"],"done":["task-kernel"],"head":"task-dispatch"}}
- 执行顺序：task-kernel [已完成] → task-dispatch → gui-board
- 当前链头：task-dispatch
下一步：调用 claim_task(slug="task-dispatch") 推进当前链头容器
```

### 拒绝
`ERR_SCHEDULE_CLOSED`（链已关闭）、`ERR_SCHEDULE_EMPTY`（改后为空）、`ERR_CONTAINER_SLUG_INVALID`。

---

## 5. stop_schedule —— 停编排链（主 agent）

**用途**：关闭开链并记原因。关闭后编排门恒过（回到无链状态）。（不需要会话参数。）

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `project_path` | string | 否 | 同 `claim_task` |
| `reason` | string | 是 | 非空，落 `schedule.stopped` 事件 |

### 成功回执示例

```text
✓ 编排链已停止
json: {"chain":{"open":false,"reason":"优先插队修复线上缺陷"}}
- 停链原因：优先插队修复线上缺陷
下一步：编排门已解除，各容器可独立调用 claim_task
```

### 拒绝
`ERR_SCHEDULE_CLOSED`（本就无开链）、`ERR_REASON_REQUIRED`。

---

## 6. 调度联动工具的回执示例（指导 worker 收尾与主 agent 收口）

以下三个工具由 `task-kernel` 提供，在 `task-dispatch` 接入 `SettleHook` 与路由后处理后，回执的 `下一步：` 必须明确区隔 **worker** 与 **主 agent** 的行动边界。

### 6.1 `submit_task` —— 面向 worker 的结算回执（严防 worker 越界续领）

#### ① `result=success`（无欠账）

```text
✓ 结算完成：task-dispatch/1.2 → completed
json: {"taskId":"8c1f...","slug":"task-dispatch","localId":"1.2","status":"completed","settlementId":"a92e...","seq":1}
- settlement: seq 1（id a92e...）
下一步：本任务已结算完成。请直接向主 agent 汇报简洁结果摘要（改动文件、commit 与验证结论）并立即结束本回合，不要继续领取或执行其它任务
```

#### ② `result=success`（申报欠账 · 自动派生欠账卡）

```text
✓ 结算完成：task-dispatch/1.2 → completed（已派生欠账卡）
json: {"taskId":"8c1f...","slug":"task-dispatch","localId":"1.2","status":"completed","settlementId":"a92e...","seq":1,"derivedDebtTask":{"slug":"task-dispatch","localId":"1.5"}}
- settlement: seq 1（id a92e...）
- 欠账派生：已自动建立测试欠账卡 task-dispatch/1.5（依赖 1.2）
下一步：欠账卡已自动派生，不要手工建卡；请直接向主 agent 汇报简洁结果摘要与欠账说明并立即结束本回合
```

#### ③ `result=blocked`（受阻结算 · 交由主会话处置）

```text
✓ 结算完成：task-dispatch/1.3 → blocked
json: {"taskId":"4b7d...","slug":"task-dispatch","localId":"1.3","status":"blocked","settlementId":"c310...","seq":1}
- settlement: seq 1（id c310...）
下一步：任务已记为受阻，后续修复或拆分由主会话与处置流程决定；请直接向主 agent 汇报受阻原因、已提交 commit（若有）与 resume.md 状态并立即结束本回合，不要自行建卡或继续修改代码
```

*若结算后处理回调某一步（如报告回收或规格联动）失败，回执会附加 `- hook diagnostic: [CODE] ...`，但结算本身已落账，worker 仍按上述指令汇报并结束回合。*

### 6.2 `review_task_ac` —— 面向主 agent 的交叉评审回执

#### ① 全部判据达成

```text
✓ 判据复核通过：task-dispatch/1.2（3 / 3 达成）
json: {"slug":"task-dispatch","localId":"1.2","result":"success","settlementSeq":2,"unaligned":[]}
- 核对结论：全部 3 条判据均对齐并核验达成
下一步：继续对下一张待复核任务调用 review_task_ac；若本容器全部已完成任务均已复核通过且无待修卡，调用 record_impl_checkpoint(slug="task-dispatch", mark="retro-done") 完成收口
```

#### ② 存在未达成判据（自动转已中断、派生修复卡并记修正波）

```text
⚠ 判据复核未达成：task-dispatch/1.2（已派生修复卡）
json: {"slug":"task-dispatch","localId":"1.2","result":"blocked","settlementSeq":2,"derivedFixTask":{"slug":"task-dispatch","localId":"fix-1"},"reviewWaveRecorded":1}
- 状态变更：task-dispatch/1.2 已转为 interrupted，自动派生修复卡 task-dispatch/fix-1
- 修正波：已归入本次运行开启的 review-wave-1
下一步：完成其余待复核任务或立即调用 claim_task(slug="task-dispatch") 重开运行、重新绑定本会话并派发修复卡 fix-1
```

### 6.3 `record_impl_checkpoint(mark="retro-done")` —— 面向主 agent 的容器收尾回执

#### ① 编排链中间节点完成（推进下一链头）

```text
✓ 检查点已登记：task-kernel/retro-done
json: {"slug":"task-kernel","mark":"retro-done","baseCommitHash":"52a998c...","flywheel":{"firstPassRate":0.85,"reworkRatio":0.15,"reviewWaves":1,"fixDensity":0.12},"schedule":{"nodeDone":"task-kernel","chainOpen":true,"nextHead":"task-dispatch"},"specLinkage":{"goalsAutoCompleted":9,"specStatus":"awaiting_acceptance"}}
- 飞轮指标（已落库）：一次通过率 0.85 · 返工增量比 0.15 · 修正波次 1 · 修复密度 0.12
- 编排链推进：节点 task-kernel 已完成，下一链头为 task-dispatch
- 规格联动：已自动确认 9 个复核通过的 Goal，规格 task-kernel 进入待验收（awaiting_acceptance）
下一步：向用户汇报 task-kernel 收口指标与待验收状态（验收完成须用户明确授权）；按编排链调用 claim_task(slug="task-dispatch") 推进下一容器
```

#### ② 编排链末节点完成（或无开链收口）

```text
✓ 检查点已登记：task-dispatch/retro-done
json: {"slug":"task-dispatch","mark":"retro-done","baseCommitHash":"a1b2c3d...","flywheel":{"firstPassRate":0.90,"reworkRatio":0.10,"reviewWaves":1,"fixDensity":0.08},"schedule":{"nodeDone":"task-dispatch","chainOpen":false,"closedReason":"chain-completed"},"specLinkage":{"goalsAutoCompleted":10,"specStatus":"awaiting_acceptance"}}
- 飞轮指标（已落库）：一次通过率 0.90 · 返工增量比 0.10 · 修正波次 1 · 修复密度 0.08
- 编排链收口：末节点已完成，编排链已自动关闭（chain-completed）
- 规格联动：10 个 Goal 已自动完成，规格 task-dispatch 进入待验收（awaiting_acceptance）
下一步：向用户汇报交付摘要、飞轮指标与规格待验收状态；不要擅自将规格流转为 completed（人专边，须用户明确授权）
```

---

## 7. 会话身份、绑定边界与项目寻址

- **参数注入 ≠ 循环绑定**：`PreToolUse` 的 `forge hook pre-tool-use` 在 Studio 工具上仅并入会话号、工作目录、子代理标识与类型（覆盖模型自填的同名值），在原生子代理派发工具上改写首条 prompt，**不绑定 task-loop**。只有首次调 `claim_task` 成功进入调度（`claimed` / `triage_required`）时，才在 `dispatch_events` 的 `run` 流建立该会话与容器的活跃绑定。
- **MCP 连接不承载身份**：没有连接级绑定状态，身份与连接、进程的生命周期无关。
- **会话参数的可信来源只有 hook**：服务端分不清参数是 hook 并入的还是模型填的，以「本次调用带没带」为准。依赖身份的三个工具——`claim_task`、`submit_task`、`review_task_ac`——调用没带会话参数时拒绝（`review_task_ac` 另有 task-kernel 交付的调用者身份入参，hook 并入的值覆盖自填值），错误码 `ERR_SESSION_CONTEXT_MISSING`，`fix_hint` 指向安装 hook；**不要猜会话号，也不要让模型手填会话参数**。编排链工具（3/4/5）与只读工具（`task_stats`、`query_task`、`list_tasks`）不受影响。
- **项目寻址缺省顺序**：调用携带的会话工作目录（hook 并入）→ MCP 进程工作目录。
- **会话号形制**：`dispatch_events` 与内核领取行统一记带 agent 前缀的标识，形如 `claude-code:<会话号>` 或 `agy:<会话号>`；agent 前缀来自 hook 条目的 `--host` 参数，由 `install --agent` 写入。

---

## 8. task_stats —— 扩展响应面（入参不变）

**用途**：在一览统计之上返回调度面：运行状态、活跃驱动会话、尝试记录、待裁决事项、就绪计数、编排链（全部由单表 `dispatch_events` 与内核表折叠得出）。
**何时调**：人查进度；主 agent 收口前盘点；排查「为什么领不到」。

### 参数
与内核版相同：`slug`（可选，缺省整项目）。只读工具，不需要会话参数。

### 成功回执示例

```text
✓ 任务池统计：容器 task-dispatch（共 12 张 · 进行中 1 · 待领取 4 · 已完成 7 · 未满足前置 2）
json: {"total":12,"byStatus":{"pending":4,"in_progress":1,"completed":7,"blocked":0,"suspended":0,"interrupted":0,"skipped":0,"rejected":0},"unmetPending":2,"run":{"status":"running","startedAt":"2026-12-14T02:30:00.000Z","endedAt":null,"driver":{"agent":"claude-code","sessionId":"claude-code:sess-9f1a","lastClaimAt":"2026-12-14T02:55:00.000Z"}},"attempts":[{"slug":"task-dispatch","localId":"1.2","attemptSeq":1,"expert":"feature-builder","sessionId":"claude-code:sess-9f1a","claimedAt":"2026-12-14T02:55:00.000Z","workerStartedAt":"2026-12-14T02:55:03.000Z","workerStoppedAt":null,"terminalStatus":null,"submitReminded":false,"agentTypeMismatch":false,"exitedWithoutSubmit":false,"stalled":false}],"openEscalations":[],"chain":{"open":true,"slugs":["task-kernel","task-dispatch"],"head":"task-dispatch","done":["task-kernel"]}}
- 运行状态：running（驱动会话 claude-code:sess-9f1a，最近领取 2026-12-14T02:55:00.000Z）
- 当前执行尝试：task-dispatch/1.2（feature-builder，第 1 次尝试，worker 运行中）
- 待裁决：0 项
- 编排链：task-kernel [已完成] → task-dispatch [当前链头]
建议：当前有 1 张任务执行中，等待 worker 结算完成后继续推进
```

`run.status`：有未解除待裁决事项即 `awaiting_human`；最新运行事件为 `run.ended` 即 `ended`；其余 `running`。容器从未调度时调度扩展键缺省（任务域阶段不出现）。

---

## 9. hook 入口集与注入正文示例（宿主自动调用，模型不要调）

### 9.0 公共约定

- **承载**：四个入口统一是 `forge hook <入口> --host <宿主>` 子命令，入口名 `pre-tool-use`、`worker-start`、`worker-stop`、`stop`（下文小节标题用的是内核里的入口标识）。宿主 hook 配置在事件上起这个进程，**标准输入收宿主的 JSON**，子命令在进程内直接装配调度域、打开与 MCP 服务同一个库文件（不经 MCP 调用），**标准输出回宿主约定的 JSON**。
- **退出码恒为 0**，失败原因写标准错误（诊断行）；这样宿主无论把非零退出当什么，hook 都不会被打断。
- **归一与渲染分离**：入口层只做两件事——把宿主输入归一成调度域的输入结构（四个入口的输入结构定义在调度域，`forge` 只做映射），再把内核输出按宿主渲染。拦不拦、注入什么、改写什么都在内核；`stop` 拦停时复用 `forge-mcp` 的单源 `render_claim_receipt` 渲染回执正文。
- **内核输出宿主无关**：系统提示注入类返回 `{"inject": "<正文>"}`，工具入参改写类返回 `{"rewrite_input": {…}}`，拦停类返回 `{"stop_reason": "<正文>"}`，放行返回 `{}`。必填项（如 Claude Code 的 `permissionDecision`、Antigravity 的 `decision`）由渲染层按宿主补。
- **写副作用**：`hook_pre_tool_use` 改本次工具调用参数（Antigravity 命中当前执行尝试时另写 `attempt.expected_type`）；`hook_stop` 命中活跃绑定时执行同款 `claim_step` 写入路径；`hook_worker_start` 与 `hook_worker_stop` 仅在匹配尝试时追加 `attempt` 事件。全部写入路径走 `BEGIN IMMEDIATE` 短事务，与 MCP 进程并发安全。

### 9.1 hook_pre_tool_use —— 会话参数并入与子代理首条 prompt 改写

| | Claude Code | Antigravity |
|---|---|---|
| 宿主事件 | `PreToolUse`，matcher `mcp__forge__\|^Agent$\|^Task$` | `PreToolUse`，matcher `call_mcp_tool\|mcp_forge_.*\|invoke_subagent` |
| 输入字段 | 公共：`session_id`、`cwd`；子代理触发另带 `agent_id`、`agent_type`；`tool_name` 与 `tool_input`（`Agent`/`Task` 含 `prompt`、`description`、`subagent_type`、`model`） | 公共：`conversationId`、`rootConversationId`、`cwd`、`workspacePaths`、`transcriptPath`、`hookEventName`、`modelName`、`lastUserInput`；`toolCall.name` 与 `toolCall.args`（`call_mcp_tool` 含 `ServerName`/`ToolName`/`Arguments`；`invoke_subagent` 含 `Subagents[{Prompt, Role, TypeName, Workspace?}]`） |
| 内核做的事 | ① 命中 `mcp__forge__*`：并入 `session_id`、`cwd`（子代理另带 `agent_id`、`agent_type`），不绑定 task-loop。<br/>② 命中主会话 `Agent` / `Task`：查本会话活跃绑定容器——若 `subagent_type` 匹配当前执行尝试专家或通用 worker，现拼完整任务简报替换 `prompt`（保留其余未改字段）；若 `subagent_type == "triage-analyst"` 且容器处置待提交，现拼完整处置提示词替换 `prompt`；未绑定或非调度子代理原样放行不改 `prompt` | ① 命中 `call_mcp_tool` / `mcp_forge_*`：同左。<br/>② 命中主会话 `invoke_subagent`：遍历 `Subagents`——若活跃容器存在唯一当前执行尝试且 `TypeName` 匹配专家或通用 worker，记 `attempt.expected_type` 并现拼完整任务简报替换该项 `Prompt`（保留 `Role`/`TypeName`/`Workspace`）；若处置待提交且 `TypeName == "triage-analyst"`，替换该项 `Prompt` 为完整处置提示词；无当前执行尝试且无匹配时不落事件、原样放行 |
| 内核输出 | 改写时返回 `{"rewrite_input": {…}}`；无需改写时返回 `{}` | 同左 |

**改写后的 worker 首条 prompt 示例**（由 `brief.rs` 从库内实时合成，不含工作纪律，不落盘）：

```markdown
# 实现 dispatch_events 单表迁移与按流查询

## 元数据
- TASK_ID: task-dispatch/1.2
- TIERS: internal-api
- FLAGS: priority=P0, complexity=medium
- PREREQUISITES: task-dispatch/1.1 [completed]
- CONTEXT: DOMAIN=forge-studio

## 任务目标
在 crates/forge-dispatch 中实现 v1 迁移（单表 dispatch_events + 3 个复合索引 + 2 个只追加触发器）及按作用域/会话/实体索引查询函数，并通过 EXPLAIN QUERY PLAN 验证无全表扫描。

## 验收条件
- 调度域只在 forge-studio 域下新增 dispatch_events 一张只追加表（带索引与触发器），不修改内核六张表结构、不向 task_records 写非内核 verb、dsh 四个域的版本行不变。〔internal-api〕

## 影响范围
- created: crates/forge-dispatch/src/migrations.rs, crates/forge-dispatch/src/events.rs
- modified: crates/forge-mcp/src/db.rs
```

### 9.2 hook_worker_start —— 向 worker 系统提示注入工作纪律与提交义务

| | Claude Code | Antigravity |
|---|---|---|
| 宿主事件 | `SubagentStart`（无 matcher） | `SessionStart`（无子代理启停事件；凭 `rootConversationId` ≠ `conversationId` 认出 worker 会话） |
| 输入字段 | `session_id`、`agent_id`、`agent_type` | 同 9.1 公共字段（worker 会话上 `rootConversationId` ≠ `conversationId`） |
| 判定 | ① 子代理类型等于活跃绑定容器当前执行尝试的专家名或通用 worker 名 → 写 `attempt.worker_started` 并注入系统提示纪律；<br/>② 容器处于处置待提交且子代理类型为 `triage-analyst` → 放行 `{}`（不注编码纪律、不记偏差）；<br/>③ 容器存在执行中尝试但类型不匹配 → 不注入，写 `attempt.agent_type_mismatch`；<br/>④ 无活跃绑定或无当前执行尝试 → 放行 `{}` | |
| 压缩后 | 宿主压缩丢弃这段后，下次启动事件会再注入，每次返回相同内容 | 待真机核实（3.6 第 3 项）：降级时在 `PreToolUse` 拦 `invoke_subagent` 时将核心纪律前缀并入首条 `Prompt` |

**注入到 worker 系统提示的正文结构示例**（先于首条 prompt；提交指示由核心段第 1/5/6 节承载，字段填写细节由 `submit-task` 技能承载）：

```markdown
## 核心纪律
### 1. 执行骨架
- 动手前先规划：先读任务简报与规格设计，拆成待办清单……
- 回合结束前必须调用 submit_task 结算，这是收尾义务而不是可选项：文本报告、对话里的结论都不代替结算……
- 清单全部 completed 后以 result=success 结算；未完成项如实保留，以 result=blocked 提前结算。
### 2. 高效执行（七条反搅动锚，含改动范围红线）
### 3. 失败处理（简单失败最多 3 次；复杂失败立即 result=blocked）
### 4. 产物落盘（长输出与证据写入任务目录子文件夹，只引用路径）
### 5. 如实上报（门禁零妥协；blocked 固定三步：先 commit → 覆写 resume.md → result=blocked 结算）
### 6. 提交纪律（门禁全过且 AC 逐项核查完成后才调用 submit_task；只提交本任务相关文件）
### 7. 歧义处置（低风险声明假设继续；重大歧义 result=blocked 上报）
### 8. 代码自说明（代码即注释，非必要不写注释）
**AC 逐项核查不变量**：结算前逐条输出 [AC-N] PASS/FAIL 与证据；任何裁剪都不得省略此项。

## 质量门禁
（按任务复杂度 low / medium-high 选入对应门禁条目）

任务键：task-dispatch/1.2（结算时拆为 slug="task-dispatch"、local_id="1.2" 传入 submit_task）
任务目录：Z:\dsh_desktop_data\harness\forge\projects\Z-project-dsh-forge-studio@02e715a6\task-dispatch\1.2
结算字段指南（summary / ac_results / 六档证据 / blocked 三步）：按需加载 submit-task 技能
```

注入正文仅含工作纪律、门禁与三行定位，远低于 Claude Code `additionalContext` 一万字符上限；任务简报不走本通道，走 9.1 的首条 prompt 改写。

### 9.3 hook_worker_stop —— worker 未结算拦停（提交强制层）

| | Claude Code |
|---|---|
| 宿主事件 | `SubagentStop`（无 matcher） |
| 输入字段 | `session_id`、`agent_id`、`agent_type`、`stop_hook_active`（宿主内部子代理也触发，`agent_type` 可能为空） |
| 判定 | 按 `session_id` 与 `agent_id` 找当前执行尝试：已结算 → 写 `attempt.worker_stopped(settled=true)` 并放行；未结算且未见 `attempt.submit_reminded` → 写 `attempt.submit_reminded` 并拦停一次；第二次未结算停止 → 写 `attempt.worker_stopped(settled=false, exited_without_submit=true)` 并放行；不属于任何当前执行尝试 → 放行 |
| 内核输出示例 | `{"stop_reason": "任务 task-dispatch/1.2 尚未结算，请勿直接结束回合。完成目标请调用 submit_task(slug=\"task-dispatch\", local_id=\"1.2\", result=\"success\", ...)；受阻请按三步（提交已过门改动 → 写 resume.md → result=\"blocked\"）结算后再结束（字段填写细则见 submit-task 技能）。"}`；放行 `{}` |
| **Antigravity** | **没有本入口对应的事件**。worker 会话的结束语义由 `Stop` 上的 `hook_stop` 按「`rootConversationId` ≠ `conversationId`」分流承载：记结束时间、只拦一次（返回同上 `reason`）、未结算退出的标记，与左侧一致。3.6 第 3 项落空时任务靠下一次 `claim_task` 回执 `concurrency_limit_reached` 后由主 agent 转已中断 |

### 9.4 hook_stop —— 收尾自动领取自动继续（与 Antigravity 的 worker 分流）

| | Claude Code | Antigravity |
|---|---|---|
| 宿主事件 | `Stop`（无 matcher） | `Stop` |
| 输入字段 | `session_id`、`cwd` | 公共字段 + `executionNum`、`fullyIdle`、`continuationActive`、`terminationReason` |
| 分流 | 只承载主会话主会话结束自动步进 | 先看 `rootConversationId` ≠ `conversationId`：是 worker 会话走 9.3 的 worker 结束语义；是主会话走主会话结束自动步进 |
| 绑定检查 | 查 `dispatch_events` 的 `run` 流，寻找本 `session_id` 最近绑定的、未见 `run.ended` 且当前活跃驱动仍为本 `session_id` 的容器 `(project_key, slug)`；无活跃绑定或无会话号时直接放行（`{}`） | 同左 |
| 步进与回执 | 命中活跃绑定后，直接调用与 `claim_task` 相同的 `claim_step` 并复用单源 `render_claim_receipt`（原文见第 1 节八个示例）：<br/>· `claimed` / `triage_required` → **拦停**并原样返回回执，主 agent 直接派发下一个子代理；<br/>· `no_claimable_tasks` → 已写 `run.ended` 解绑并记 `first-pass-complete`，**拦停一次**原样返回内联收尾指引，收口后再停即放行；<br/>· `concurrency_limit_reached` / `triage_in_progress` → **放行**；<br/>· `awaiting_human` / `schedule_blocked` → 仅本次新触发（且无进展连续拦停 `< 8`）时**拦停一次**原样返回对应回执，已告知过则**放行** | 同左 |
| 防死循环 | 新领取占满并发名额 / 新处置进入待提交 / 收尾解绑天然阻断重复拦停；宿主连续自动继续上限 8 次，每次调工具（如派发 subagent）清零；Studio 另对无新进展连续拦停按 8 次自兜底 | **不**因 `continuationActive == true` 一刀切放行，也**不**按整次运行总次数卡 8 次；有新任务/新处置推进即允许自动继续并清零无进展计数；仅对同一运行内无新进展连续拦停累计 8 次后强制放行 |
| 内核输出 | 拦停 `{"stop_reason": "<第 1 节原样渲染的 claim_task 回执正文>"}`；放行 `{}` | 同左 |

会话前半段未调用过 `claim_task` 时无绑定行，收尾零输出；别的会话接管同一容器后，本会话不再是活跃驱动，收尾零输出；同一会话中途切换到新容器时跟最新活跃绑定容器。

### 9.5 渲染：同一份内核输出在各宿主上的 JSON

**Claude Code**（`PreToolUse` 回 `permissionDecision: allow` + 完整 `updatedInput`、`SubagentStart` 回 `additionalContext`、`Stop`/`SubagentStop` 回 `block` + `reason`）：

```jsonc
// hook_pre_tool_use（PreToolUse 命中 Studio MCP 工具：并入会话参数）
{ "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": "allow",
  "updatedInput": { …原工具输入…, "session_id": "…", "cwd": "…", "agent_id": "…?", "agent_type": "…?" } } }

// hook_pre_tool_use（PreToolUse 命中 Agent/Task 且匹配当前执行尝试/处置待提交：改写首条 prompt）
{ "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": "allow",
  "updatedInput": { …原工具未改字段…, "subagent_type": "feature-builder", "prompt": "<见 9.1 完整任务简报或处置提示词>" } } }

// hook_worker_start（SubagentStart：向系统提示注入工作纪律与提交义务，不含简报）
{ "hookSpecificOutput": { "hookEventName": "SubagentStart",
  "additionalContext": "<见 9.2 系统提示纪律全文>" } }

// hook_worker_stop（worker 未结算拦停）
{ "decision": "block", "reason": "<见 9.3 带任务键的 submit_task 结算提示>" }

// hook_stop（主会话自动步进拦停——reason 原样承载第 1 节 claim_task 回执）
{ "decision": "block", "reason": "<见第 1 节单源渲染的 claim_task 回执全文>" }

// 放行：输出空（不写任何 JSON）。
```

**Antigravity**（`PreToolUse` 回 `decision: allow` + `overwrite`、`SessionStart` 回 `injectSteps`、`Stop` 回 `decision: continue` + `reason`；`PreToolUse` 与 `Stop` 的输出里 **`decision` 必填，放行时渲染层也带**）：

```jsonc
// hook_pre_tool_use（PreToolUse 命中 Studio MCP 工具：并入会话参数）
{ "decision": "allow", "overwrite": { "session_id": "…", "cwd": "…" } }

// hook_pre_tool_use（PreToolUse 命中 invoke_subagent 且匹配当前执行尝试/处置待提交：改写首条 Prompt）
{ "decision": "allow", "overwrite": {
  "Subagents": [ { "Role": "…", "TypeName": "feature-builder", "Prompt": "<见 9.1 完整任务简报或处置提示词>" } ]
} }

// hook_worker_start（SessionStart：向系统提示注入工作纪律与提交义务，不含简报）
{ "injectSteps": [ { "systemMessage": { "systemMessage": "<见 9.2 系统提示纪律全文>" } } ] }

// hook_stop（拦停——worker 未结算为 9.3 结算提示；主会话自动步进原样承载第 1 节 claim_task 回执）
{ "decision": "continue", "reason": "<9.3 结算提示 或 第 1 节 claim_task 回执全文>" }

// 放行：{ "decision": "stop" }（官方文档载明任意非 "continue" 值放行，取值列入 3.6 第 5 项核实）
```

**官方文档所述 / 待真机核实**：

- 官方所述与已核实（Claude Code，依据 [Claude Code Hooks Reference](https://code.claude.com/docs/en/hooks)）：hook 公共输入、command 型经 stdin/stdout、`PreToolUse` 的 `permissionDecision` + `updatedInput`（替换整个输入对象）、内置子代理工具名 `Agent`（别名 `Task`，实测入参含 `prompt`/`description`/`run_in_background`/`subagent_type`/`model`）、`Stop` 的 `decision: block` + `reason` + 8 次自动继续上限（调工具清零）、`SubagentStart` 的 `additionalContext`（首条 prompt 之前、压缩后重注、上限一万字符）、`SubagentStop` 可拦停。command 型 `PreToolUse` 的 `updatedInput` 对 MCP 工具生效、覆盖自填值、子代理触发已真机实测成立（`.forge/spikes/claude-hook-updated-input/README.md`）；command 型 `PreToolUse` 对内置 `Agent` 工具返回 `permissionDecision: "allow"` + `updatedInput.prompt` 改写首条 prompt、与 `SubagentStart` 双通道并存、14.8k 无截断及四种权限模式全过亦已真机实测成立（`.forge/spikes/claude-hook-agent-prompt/README.md`）。
- 官方所述（Antigravity，依据 [Antigravity Hooks](https://antigravity.google/docs/hooks.md)）：`hooks.json` 位置、只支持 command 型、事件集无子代理启停、公共输入与 `rootConversationId` 语义、`PreToolUse` 的 `decision` 必填与 `overwrite` 浅合并、`invoke_subagent` 的 `Subagents[].Prompt`、`SessionStart` 的 `injectSteps` 数组、`Stop` 的 `decision: continue` + 可选 `reason` 与 `executionNum`/`continuationActive`、MCP 懒加载与 `eager`。**待真机核实**（本期不做 Antigravity 真机，3.6 第 2/3/5/6 项，真机补验归能力管理节点）。

### 9.6 hook 配置要点与摘除规则（装 forge 的开发者）

- **Claude Code**：`install --agent claude` 把四个事件条目写入用户级 `~/.claude/settings.json` 或项目级 `<项目>/.claude/settings.json` 的 `hooks` 键（示意见 spec 附录 A）：`PreToolUse` matcher `mcp__forge__|^Agent$|^Task$`，`SubagentStart`、`SubagentStop`、`Stop` 无 matcher；全部 command 型，命令为 `"<forge 绝对路径>" hook <入口> --host claude-code`，`timeout: 10`。`hooks` 是 `settings.json` 的唯一入口，条目跨层级合并而非替换。
- **Antigravity**：`install --agent agy` 把三个事件条目写入用户级 `~/.gemini/config/hooks.json` 或项目级 `.agents/hooks.json` 的 `forge-studio` 键下：`PreToolUse` matcher `call_mcp_tool|mcp_forge_.*|invoke_subagent`，`SessionStart`、`Stop` 无 matcher；命令为 `"<forge 绝对路径>" hook <入口> --host agy`，`timeout: 10`。本期不装 Antigravity 的 worker 定义、专家、技能与 MCP 条目（裁决 40，归能力管理节点）。
- **不碰别人的内容**：所有写入条目带本应用标记；重复 install 不产生重复条目；uninstall 只摘带标记的条目，配置文件其余内容不动。
- **Antigravity 的两处处置**：退出码恒为 0、失败落诊断；命令写 `forge` 绝对路径（官方未载明非零退出语义与工作目录，处置不依赖其结论）。

### 9.7 从安装到第一次自动步进（最短步骤）

**Claude Code**：

1. `forge install --agent claude`（写 `settings.json` hook 条目、专家定义、技能含 `run-tasks` 与 `submit-task`）并登记 MCP 服务（`claude mcp add` 或 `.mcp.json` 的 `forge` 条目，`args: ["mcp"]`）。
2. 新开 Claude Code 会话，先普通对话一轮并结束，确认未绑定时 `Stop` 零输出。
3. 会话中途说「调度 `<容器>`」。主 agent 首次调 `claim_task`：`PreToolUse` 并入会话参数，Studio 在 `dispatch_events` 写 `run.opened` 绑定本会话并领出任务 1（返回第 1 节①极简回执）。
4. 主 agent 按回执专家名调 `Agent` 派发 subagent（提示仅写一句占位）：`PreToolUse` 把完整任务简报改写为 worker 的**首条 prompt**；`SubagentStart` 触发 `forge hook worker-start`，把核心纪律八节（含 `submit_task` 收尾义务）、门禁、任务键/目录与 `submit-task` 指引注入 worker 的**系统提示**。
5. 若 worker 未调 `submit_task` 直接结束：`SubagentStop` 触发 `forge hook worker-stop`，返回带具体 `<slug>/<local_id>` 的结算拦停提示；第二次仍未结算放行并标未结算退出。
6. worker 正常调 `submit_task` 收到第 6.1 节回执，向主 agent 汇报简洁摘要并结束回合；主 agent 结束本轮响应：`Stop` 触发 `forge hook stop`，直接领出任务 2 并原样返回第 1 节①回执，主 agent 直接派发任务 2 的 subagent。

**Antigravity**（本期只到契约，真机走通归能力管理节点）：

1. `forge install --agent agy`（只写用户级 `~/.gemini/config/hooks.json` / 项目级 `.agents/hooks.json` 的三条 hook；不装 worker 定义、专家、技能与 MCP 条目）。
2. 会话中途首次调 `claim_task` 绑定会话与容器，领出任务 1。
3. 主会话调 `invoke_subagent` 时 `PreToolUse` → `forge hook pre-tool-use` 记 `attempt.expected_type`，并经 `{"decision":"allow","overwrite":{"Subagents":[…]}}` 把完整任务简报改写为首条 `Prompt`。
4. 子代理会话启动触发 `SessionStart` → `forge hook worker-start` 凭 `rootConversationId ≠ conversationId` 认出 worker，回 `injectSteps` 向系统提示注入工作纪律、提交义务与任务键/目录。
5. worker 会话结束前触发 `Stop` → `forge hook stop` 分流到 worker 结束语义，未结算则回 `{"decision":"continue","reason":"<9.3 带任务键结算提示>"}` 拦停一次；主会话在 worker 结算后结束本轮触发 `Stop`，`forge hook stop` 自动领出任务 2 并回 `{"decision":"continue","reason":"<第 1 节 claim_task 回执>"}` 驱动直接派发。
