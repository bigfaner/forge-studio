# 任务工具使用说明（MCP 客户端作者与技能作者读本即可调用）

十一个任务工具的名字与参数与 dsh 内置工具一致。调用前只需知道三件事：

- **项目寻址**：工具入参不带项目路径；服务按当前项目解析。每张任务卡由 `(slug, local_id)` 定位：`slug` 是容器 slug（特性目录名或提案 slug），`local_id` 是容器内的局部任务键。
- **八种状态**：`pending`（待领取）、`in_progress`（进行中）、`completed`（已完成）、`blocked`（受阻）、`suspended`（挂起）、`interrupted`（已中断）、`skipped`（已跳过）、`rejected`（已拒绝）。
- **下一步指引**：写工具的成功回执末尾都带至少一条动词性指令；照做即可推进流程，不需要另记流程图。

成功回执统一形状：一个 JSON 对象（各工具字段见下）+ 一段模型可见文本（首行 `✓`，末行为下一步指引）。失败统一为工具失败信封：`code`（错误码）、`message`（原因）、`fix_hint`（改法）。**所有错误按 code 判断，不要按 message 文案匹配。**

先看一个完整场景（自检好不好用）：

1. 规格批准后，主 agent 调 `add_tasks` 一次提交整批 → 回执指引：派 task-reviewer 复核。
2. 复核有阻断级意见 → 主 agent 调 `update_task` 修订 → 复审通过。
3. 主 agent 调度工具领取（不在本文十一个工具内），worker 执行后调 `submit_task` 结算。
4. 结算受阻 → 内核自动建修复卡并阻塞源任务；修复卡被领取，worker 修复后 `submit_task` 成功。
5. 容器收口时主 agent 逐张调 `review_task_ac` 交叉评审，`record_impl_checkpoint` 记 `retro-done`。

---

## 1. add_tasks —— 建任务卡（整批一次调用）

**用途**：向容器提交一批任务卡。单张 = 一项的批次。
**何时调**：规格拆解完成、或需要补卡/建修复卡时。**必须单次调用提交全批，禁止散调拼批**——整批先校验后落库，任一项不合格整批拒绝、零落库，且全部问题一次性返回。

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `slug` | string | 是 | 容器 slug，批内每项共用 |
| `tasks` | object[] | 是 | 至少 1 项；单项字段见下 |

任务项字段（全部可选项的合法性都在执行点收集校验，不要指望前置短路逐项报）：

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `local_id` | string | 是 | 批内唯一；带 `fix_of` 且 `block_source=true` 时须为 `fix-<n>` 形，商议卡为 `disc-<n>` 形 |
| `title` | string | 是 | 非空 |
| `expert` | string | 是 | 专家键，形制 `^[a-z][a-z0-9-]*$`；专家注册表在场时须存在且启用（本期 Studio 只校形制） |
| `tiers` | string[] | 是 | 非空；六档词表 `ui / public-api / internal-api / function / chore / docs`；规格在场时须是规格档位集的子集 |
| `acceptance_criteria` | string[] | 是 | 非空且无空白条目；从规格判据拆解时**逐字照抄**，禁转述 |
| `brief` | string | 否 | worker 简报正文（估算、破坏性标记、覆盖期望写这里） |
| `priority` | string | 否 | `P0 / P1 / P2`，领取顺序权重 |
| `complexity` | string | 否 | `low / medium / high` |
| `scope` | object | 否 | `{created[], modified[], removed[]}`，相对路径正斜杠；未知键、绝对路径、同路径跨列表都拒 |
| `context` | string[] | 否 | `KEY=VALUE` 项，键唯一非空 |
| `depends_on` | string[] | 否 | 前置 local_id 整批声明；可指批内成员或同容器既有任务；悬空或成环整批拒 |
| `fix_of` | object | 否 | `{slug, local_id, block_source?}`；`block_source` 缺省 true：挂等待边并阻塞源任务（源已受阻时给 true；true 拒绝进行中与终态的源） |

### 成功回执

```json
{ "ok": true, "slug": "…",
  "results": [ { "localId": "1", "status": "added", "taskId": "…", "slug": "…" } ],
  "summary": { "added": 2, "reused": 0 } }
```
`status` 可能是 `added` 或 `reused`（修复请求与既有未终态卡同来源同简报同上下文时复用）。末尾指引：**派 task-reviewer 复核整批；修订只经 update_task；复核问题出在规格自身时停下呈给用户。**

### 拒绝

| code | 场景 | 调用方怎么做 |
|---|---|---|
| `ERR_BATCH_INVALID` | 整批不合格的信封外壳 | 读 `errors[]` 逐条改，**一次调用**重交全批 |
| `ERR_DUP_LOCAL_ID` / `ERR_FIELD_REQUIRED` / `ERR_AC_REQUIRED` / `ERR_TIERS_REQUIRED` / `ERR_TIERS_INVALID` / `ERR_TIERS_OUTSIDE_SPEC` / `ERR_CONTEXT_INVALID` / `ERR_SCOPE_*` / `ERR_EXPERT_INVALID` / `ERR_EXPERT_UNAVAILABLE` | 逐项字段校验 | 按 `field` 与 `fix_hint` 修正该项 |
| `ERR_DEPENDENCY_DANGLING` / `ERR_DEPENDENCY_CYCLE` | 依赖悬空/成环（含批内环，回报完整环路径） | 调整 depends_on 去掉环，再整批重交 |
| `ERR_TASK_NOT_FOUND` | fix_of 源任务不存在 | 核对 slug/local_id |
| `ERR_BLOCK_SOURCE_IN_PROGRESS` / `ERR_BLOCK_SOURCE_TERMINAL` / `ERR_BLOCK_SOURCE_REQUIRED` / `ERR_FIX_LOCAL_ID_FORM` / `ERR_CHAIN_DEPTH_EXCEEDED` | 修复链条件不满足 | 深度超限时改拆商议卡（`disc-<n>`，block_source=false）或另起容器 |
| `ERR_CONTAINER_SLUG_INVALID` | slug 形制非法 | 修正 slug |

**先后关系**：先于一切领取与结算；之后用 `list_tasks` / `query_task` 核对，`update_task` 修订。

---

## 2. update_task —— 修订任务卡

**用途**：修订字段或增量调整依赖。
**何时调**：复核意见修订、补判据、改优先级。**只有待领取、受阻、挂起三种状态可改**；修复来源与链深不可改。

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `slug` / `local_id` | string | 是 | 定位任务 |
| `title` / `brief` | string | 否 | 新值 |
| `expert` | string | 否 | 形制同 add_tasks |
| `priority` / `complexity` | string | 否 | 词表同 add_tasks |
| `acceptance_criteria` | string[] | 否 | 整体置换；非空 |
| `tiers` | string[] | 否 | 整体置换；非空六档词表 |
| `scope` / `context` | object / string[] | 否 | 整体置换，形制同 add_tasks |
| `depends_on` | object | 否 | `{add[], remove[]}` 增量；至少一键非空；同 id 同时出现在两键拒；remove 不在现有前置里拒；改后成环拒且依赖不变 |

### 成功回执
更新后任务快照（taskId/status/…/tiers）+ `prerequisites[]`（每条边带 origin：manual / fix-chain）。末尾指引：**改完交同一复核专家复审。**

### 拒绝

| code | 场景 | 怎么做 |
|---|---|---|
| `ERR_TASK_NOT_FOUND` | 无此卡 | 核对键 |
| `ERR_TASK_LOCKED` | 状态不在三种可改态 | 用 `transition_task` / `requeue_task` 先纠偏 |
| `ERR_CYCLE_DETECTED` | 依赖成环 | 去边重调 |
| `ERR_AC_REQUIRED` / `ERR_TIERS_REQUIRED` / `ERR_TIERS_INVALID` / `ERR_EXPERT_*` / `ERR_CONTEXT_INVALID` | 字段校验 | 按 fix_hint 修 |
| `ERR_INPUT_CONTRACT` | depends_on 形制非法 | 按提示补 add/remove |

---

## 3. list_tasks —— 轻量列卡

**用途**：按容器、关键词、状态过滤列出任务卡（不含简报与判据）。
**何时调**：查看池子、找修复卡、核对建卡结果。

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `slug` | string | 否 | 容器范围；缺省 = 整个项目 |
| `search` | string | 否 | 自由文本，服务端子串匹配 |
| `status` | string[] | 否 | 八态词表过滤；空或缺省 = 全部 |

### 成功回执
`{ "cards": [ { slug, localId, taskStatus, priority, title, prerequisites[], sessionCount, sourceTask? } ] }`，活跃任务在前。查询类工具回执无写动作指引，末尾按当前池况给一句可选建议（如「有 3 张就绪任务」）。

### 拒绝
`ERR_CONTAINER_SLUG_INVALID`（slug 非法）。过滤词表外的 status 由参数前置校验拒绝。

---

## 4. query_task —— 单任务详情

**用途**：读一张卡的四节全量：任务快照（含 tiers）、前置、等待我的、执行记录时间线、会话挂接、最近一次结算。
**何时调**：结算前核对判据原文（`submit_task` 的 ac_results 要与定义侧逐条对齐）、复核前取历史结算项、排查状态。

### 参数

| 名 | 类型 | 必填 |
|---|---|---|
| `slug` | string | 是 |
| `local_id` | string | 是 |

### 成功回执
`{ task, container, prerequisites[], waitingOnMe[], records[], sessions[], latestSettlement? }`；时间线渲染截断到最近 50 行，域内完整。记录行含动词、前后状态、原因、操作者、会话号、时间。查询工具无写动作指引。

### 拒绝
`ERR_TASK_NOT_FOUND`。

---

## 5. task_stats —— 池子统计

**用途**：八态分布 + 未满足前置的待领取数（`unmetPending`）+ 总数。
**何时调**：判断池子是否还有活、收口前盘点。

### 参数

| 名 | 类型 | 必填 |
|---|---|---|
| `slug` | string | 否（缺省整项目） |

### 成功回执
`{ total, byStatus(八态含零), unmetPending }`。**响应面后续由调度域扩展**（调度表、尝试记录、编排链等字段），入参不变；本阶段没有这些键。无写动作指引。

---

## 6. submit_task —— 结算（worker 的收尾义务）

**用途**：worker 干完后提交结算。结果只有 `success` 与 `blocked` 两种。
**何时调**：任务执行完（成功或受阻）时，由 worker 自己调用。**没有「等待」「无需处理」形态**——遇到这两种情况不要调本工具，在摘要里说明并结束。

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `slug` / `local_id` | string | 是 | 定位任务 |
| `result` | string | 是 | `success` / `blocked` |
| `summary` | string | result=success 时必填 | 一句话结果 |
| `ac_results` | object[] | 有判据时必填 | 与定义侧判据**同条数同顺序**逐项 `{met, evidence}`；met=true 需证据；任一条未达成不能 success；evidence 一行（长输出落盘只给路径）；不要复述判据原文 |
| `evidence` | object | 按 tier | 真机证据：`{face(ui/public-api), artifacts[](路径须在盘上), tiers{integration[], unit[]}, note}`；tiers 声明了 `internal-api` 则 integration 非空，声明 `function` 则 unit 非空；**每个 tiers 路径必须出现在 artifacts 里** |
| `evidence_debt` | object | 欠账申报 | `{suite, specs[], note}`；只对 tiers 含 `ui` 或 `public-api` 的卡开放；specs 须是端到端旅程规格文件且在检出中存在 |
| `files` | object | 改动文件 | `{created[], modified[], removed[]}`；**顶层清单必须等于分组并集减删除项** |
| `commit_hash` | string | 有 files 时必填 | 提交哈希 |
| `gate` | object | 否 | `{compile, fmt, lint, test, coverage?}` 四布尔同给同缺（all-or-none），coverage 0–1 |
| `blocked` | object | result=blocked 时必填 | `{reason(非空), kind(new-problem/same-family-recurrence), recurrence_of?}`；kind 缺省 new-problem |
| `key_decisions[]` / `notes` | — | 否 | 决策与备注 |

### 成功回执
结算行（只追加，含序号、判据核销快照、提交哈希、证据全文）+ 任务终态。末尾指引按结果分支：
- success 且申报了欠账：**欠账卡已自动派生，不要手工建卡；下一轮领取会带上。**
- blocked：**源任务已被阻塞并自动建修复卡 `<slug>/fix-N`；等待修复卡被领取即可，不要直接改源任务。**

### 拒绝（任一门不过零落库）

| code | 场景 | 怎么做 |
|---|---|---|
| `ERR_AC_NOT_MET` / `ERR_AC_REQUIRED` / `ERR_FIX_TASK_AC_REQUIRED` | 判据门：未达成/未逐条给结论/修复卡判据未核销 | 改以 `blocked` 结算，或补齐证据后重交 |
| `ERR_AC_CRITERIA_MISMATCH` | 条数或文本对齐不符 | 与 `query_task` 的定义侧逐字对齐（全半角/首尾空白漂移容忍；前缀对齐要求短边 ≥ 长边六成） |
| `ERR_RUNTIME_EVIDENCE_REQUIRED` / `ERR_EVIDENCE_TIER_NOT_IN_ARTIFACTS` | 档位门：缺真机证据/测试路径不在产物里 | 补证据或申报欠账；tiers 路径收进 artifacts |
| `ERR_EVIDENCE_DEBT_SPEC_FILE_INVALID` / `ERR_EVIDENCE_DEBT_CHECKOUT_ROOT_UNAVAILABLE` | 欠账门：非旅程规格文件/检出不可用 | 换合法欠账文件或改带真机证据 |
| `ERR_DELIVERY_COMMIT_REQUIRED` / `ERR_FILES_UNION_MISMATCH` | 提交物门：缺提交哈希/顶层清单≠分组并集−删除 | 修 files 或补 commit_hash |
| `ERR_SUMMARY_REQUIRED` / `ERR_BLOCK_CLASSIFICATION_REQUIRED` / `ERR_BLOCK_SOURCE_REQUIRED` | 形状缺失 | 按 fix_hint 补 |
| `ERR_TASK_LOCKED` / `ERR_INVALID_TRANSITION` | 任务不在可结算态 | 查状态，走纠偏工具 |

**先后关系**：领取之后；成功/受阻都终结本次尝试，下一张由调度工具领取。

---

## 7. review_task_ac —— 判据复核（只有主 agent 能调）

**用途**：「做完没做对」的对账关口，容器收口时随交叉评审逐张执行。
**何时调**：收到「没有任务」回执、进入收口流程后，对本容器已完成且带判据的任务逐张调用。**worker 角色调用会被拒。**

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `slug` / `local_id` | string | 是 | 定位任务 |
| `results` | object[] | 是 | 每条判据一个 `{criterion, met, evidence, sources?}`；criterion 必须逐字命中定义侧判据或历史结算项（容忍全半角与首尾空白漂移）；sources = 本条吸收的历史结算项原文数组 |
| `note` | string | 否 | 复核备注（落为结算行摘要） |

### 成功回执
`{ verdicts[](逐条 matched/alignedTo/alignment), unaligned[], absorbed[], settlementSeq, result, derivedFixTaskRef? }`。全部 met → result=success；否则任务转已中断并自动派生修复卡（`derivedFixTaskRef` 给出 slug/localId）。末尾指引：**未达成时按修复卡重新派发；有更多待复核任务则继续逐张调用。**

### 拒绝

| code | 场景 | 怎么做 |
|---|---|---|
| `ERR_REVIEW_CALLER_FORBIDDEN`（Studio 新增） | 调用者身份为 worker | worker 不复核；收口评审由主 agent 做 |
| `ERR_AC_CRITERIA_MISMATCH` | 结论未命中定义侧或历史结算项 | 从 `query_task` 取原文逐字引用 |
| `ERR_EVIDENCE_TIER_NOT_IN_ARTIFACTS`（复核路径复用为覆盖校验） | sources 并集未覆盖最新结算的不可对齐项 | 回执已列未覆盖项，补 sources 或改判 |
| `ERR_TASK_NOT_FOUND` / `ERR_INVALID_TRANSITION` | 无此卡/状态不可复核 | 核对 |

---

## 8. transition_task —— 人工纠偏流转（主 agent）

**用途**：非正常路径的状态纠偏。
**何时调**：worker 跑完没提交（转已中断）、挂起恢复、误判驳回等。**必须带理由。**

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `slug` / `local_id` | string | 是 | 定位任务 |
| `to_status` | string | 是 | `pending / suspended / blocked / skipped / rejected / interrupted`；**completed 与 in_progress 不是合法目标**（完成走 submit_task，进行中只来自领取） |
| `reason` | string | 是 | 非空，落审计时间线 |

工具面可达边（其余一律拒）：
- pending → suspended / blocked / skipped / rejected
- in_progress → suspended / interrupted
- blocked → pending / skipped / rejected
- interrupted → pending / suspended / skipped / rejected
- suspended → pending / skipped / rejected
- skipped → pending / rejected；rejected → pending；completed 无出边

### 成功回执
转移后任务快照。interrupted 末尾附注：不自动恢复；suspended 附注：由调度续跑恢复 pending。

### 拒绝

| code | 场景 | 怎么做 |
|---|---|---|
| `ERR_INVALID_TRANSITION` | 目标不在工具面边表（含人工专属边——经 MCP 一律拒） | 改走合法边或对应工具 |
| `ERR_REASON_REQUIRED` | 理由空 | 补 reason |

**注意**：入参里不存在任何「声明校验面」的参数；即使构造出来也不生效，MCP 调用恒按工具面校验。

---

## 9. requeue_task —— 修订简报重排

**用途**：把**没有在飞 worker** 的进行中任务（跑飞了没结算）或已中断任务，修订简报后排回待领取。
**何时调**：worker 结束但未结算且拦停已放行后；中断卡需要改简报重跑时。正常在飞任务不要调。

### 参数

| 名 | 类型 | 必填 |
|---|---|---|
| `slug` / `local_id` | string | 是 |
| `brief` | string | 是，替换简报（与重排同事务） |
| `reason` | string | 是，落审计 |

### 成功回执
更新后快照，状态 pending。末尾指引：**下一轮领取会读到新简报。**

### 拒绝
`ERR_TASK_LOCKED`（仍在飞占用或状态不符）——在飞时先经 `transition_task` 转已中断再重排；`ERR_TASK_NOT_FOUND`。

---

## 10. record_impl_checkpoint —— 记检查点（主 agent）

**用途**：给容器追加一行只追加的检查点（飞轮四计数、基准提交、波次由服务端现算——**不要自己传**）。
**何时调**：全部任务首次过完记 `first-pass-complete`；一次修正波结束记 `review-wave-N`；容器收口记 `retro-done`；其余按需 `stabilized` / `merged` / `derived-to-child`。

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `slug` | string | 是 | 容器 |
| `mark` | string | 是 | `first-pass-complete / retro-done / stabilized / merged / derived-to-child` 之一，或 `review-wave-<n>`（存为 review-wave-N 并用该序数；不带序数时波次自动取当前最大+1） |

### 成功回执
`{ checkpoint: { mark, waveSeq?, baseCommitHash, tasksTotal, commitsTotal, fixesTotal, evidenceDebtsTotal } }`。末尾指引：retro-done 后**该容器收口完成，可按编排链推进下一容器**。

### 拒绝
同一里程碑键（容器+标记+波次）重复登记被拒并回报名与波次（`derived-to-child` 不在唯一键内，可重复）；slug 非法 `ERR_CONTAINER_SLUG_INVALID`。

---

## 11. query_impl_checkpoints —— 查检查点与指标

**用途**：读检查点流水与四项飞轮指标（首过率、返工比、评审波次、修复密度）。
**何时调**：收口复盘、跨容器盘点。

### 参数

| 名 | 类型 | 必填 | 约束 |
|---|---|---|---|
| `slug` | string | 否 | 给 = 单容器时间线 + 指标；不给 = 跨容器清单 |
| `marks` | string[] | 否 | 标记词表过滤 |

### 成功回执
slug 形态：`{ checkpoints[], metrics }`；无 slug 形态：`{ checkpoints[], failedContainers? }`（单容器读取失败不影响其它容器，失败容器逐个列出）。查询工具无写动作指引。

### 拒绝
`ERR_CONTAINER_SLUG_INVALID`。

---

## 附：错误码总表

| 错误码 | 一句话语义 |
|---|---|
| `ERR_BATCH_INVALID` | add_tasks 整批拒绝外壳，内含逐项错误 |
| `ERR_DUP_LOCAL_ID` / `ERR_FIELD_REQUIRED` / `ERR_INPUT_CONTRACT` | 入参形状 |
| `ERR_AC_REQUIRED` / `ERR_AC_NOT_MET` / `ERR_AC_CRITERIA_MISMATCH` / `ERR_FIX_TASK_AC_REQUIRED` | 判据门族 |
| `ERR_TIERS_REQUIRED` / `ERR_TIERS_INVALID` / `ERR_TIERS_OUTSIDE_SPEC` | 档位声明族 |
| `ERR_RUNTIME_EVIDENCE_REQUIRED` / `ERR_EVIDENCE_TIER_NOT_IN_ARTIFACTS` | 证据/测试路径族 |
| `ERR_EVIDENCE_DEBT_SPEC_FILE_INVALID` / `ERR_EVIDENCE_DEBT_CHECKOUT_ROOT_UNAVAILABLE` | 欠账申报族 |
| `ERR_DELIVERY_COMMIT_REQUIRED` / `ERR_FILES_UNION_MISMATCH` | 提交物一致性族 |
| `ERR_SUMMARY_REQUIRED` / `ERR_BLOCK_CLASSIFICATION_REQUIRED` / `ERR_BLOCK_SOURCE_REQUIRED` | 结算形状族 |
| `ERR_DEPENDENCY_DANGLING` / `ERR_DEPENDENCY_CYCLE` / `ERR_CYCLE_DETECTED` | 依赖族 |
| `ERR_TASK_NOT_FOUND` / `ERR_TASK_LOCKED` / `ERR_TASK_EXISTS` | 定位与占用族 |
| `ERR_INVALID_TRANSITION` / `ERR_REASON_REQUIRED` | 流转族（人工专属边经 MCP 一律落此码） |
| `ERR_REVIEW_CALLER_FORBIDDEN` | worker 调判据复核（Studio 新增） |
| `ERR_CHAIN_DEPTH_EXCEEDED` / `ERR_FIX_LOCAL_ID_FORM` / `ERR_BLOCK_SOURCE_IN_PROGRESS` / `ERR_BLOCK_SOURCE_TERMINAL` | 修复链族 |
| `ERR_CONTAINER_SLUG_INVALID` / `ERR_CONTEXT_INVALID` / `ERR_SCOPE_INVALID` / `ERR_SCOPE_ABSOLUTE_PATH` / `ERR_SCOPE_CROSS_ARRAY_DUP` / `ERR_SCOPE_UNKNOWN_KEY` / `ERR_EXPERT_INVALID` / `ERR_EXPERT_UNAVAILABLE` | 字段形制族 |
