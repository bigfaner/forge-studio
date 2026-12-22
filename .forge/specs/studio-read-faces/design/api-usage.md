# UI 面读模型 API 使用手册

```yaml
spec: studio-read-faces
adr: ../../adr/2026-12-19-read-model-layering.md（三层读架构：内核全能力 → 工具面投影 / UI 面读模型）
audience: forge-ui 页面实现者；只凭本文能完成每个区块的数据接入
rule: 页面只调用本文列出的读模型；内核 Service 的逐项 API（list_specs / query_task / list_bugs / get_bug …）不在页面装配期直接调用，只在用户点开单条时按本文注明使用
```

## 0. 调用约定

| 项 | 约定 |
|---|---|
| 调用方式 | forge-ui 直调读模型函数（领域 crate 门面），不经 MCP 层；读模型门面以 trait `StudioReader` 暴露，页面经构造参数注入（测试组合根替换为计数装饰器） |
| 入参 | 一律 typed Input 结构体；不认识的字段 / 非法枚举值报错（typed 码），不静默忽略、不回退全量 |
| 分页 | 列表型读模型带 `offset / limit`，返回 `{ rows, total }`；`total` 为过滤后总数、不随窗口变 |
| 排序 | 读模型内固定排序（未完成在前；同序按 `(created_at DESC, id DESC)`），页面不重排 |
| 缓存与失效 | 页面实体持读模型结果缓存；写径成功（流转 / 结算 / 登记）后按 `invalidate(kind, key)` 精确失效，再 `cx.notify()` 重读；不轮询、不在每帧整块重读 |
| 异步 | 后台 Task 一次拉齐一个区块的数据 → 写 state → `notify`；不在 build 时同步读盘 |
| 错误 | 读模型返回 typed 错误码；UI 面对未映射码通用兜底「读取失败，请重试」 |
| 装配成本 | 任一区块装配期的读调用次数为常量（本文每个读模型标注「装配请求数」）；集成测用计数装饰器断言，真实规模夹具（≥ 1000 任务 / ≥ 400 缺陷 / ≥ 50 Spec） |

## 1. 壳与全局

### 1.1 `shell_status(project_keys)` → `ShellStatus`

| 返回字段 | 类型 | 用于 |
|---|---|---|
| `pending_total` | u64 | 图标栏「项目管理」徽标（全项目求和）、状态栏「待裁决 N」 |
| `projects` | `Vec<ProjectStatus { project_key, pending, open_bugs, running_workers }>` | 项目切换弹层每行三类计数 |
| `workers_running` / `max_slots` | u64 | 状态栏「N 个工人运行中 · M 槽位」、概览 KPI 第 5 格 |

装配请求数：**1**（壳挂载一次；项目切换后重读一次）。替代：原先对每项目分别 `list_specs` 状态过滤 + `task_stats` 求和。

### 1.2 `list_projects()` → `Vec<ProjectRow>`

见 spec G2：`project_key / title / worktree_dir` + 三类计数；读 `projects` 表（前置 bug-ledger 迁移）。装配请求数：**1**。

## 2. 概览页（`studio-project-list-overview`）

### 2.1 `overview_summary(project_key)` → `OverviewSummary`

| 字段 | 用于 KPI 格 |
|---|---|
| `pending_decisions` | 待裁决 |
| `awaiting_acceptance_specs` | 待验收规格 |
| `ac_met / ac_total` | AC 达标（全部 Spec 的 Goal AC 投影聚合） |
| `open_bugs` | 未闭环 Bug |
| `running_workers / max_slots` | 正在执行的任务 |

装配请求数：**1**。替代：原先五格各自分项查询。

### 2.2 `pending_decisions(project_key)` → `Vec<DecisionItem>`

见 spec G1；待裁决区直接渲染，`DecisionItem.refs` 即参考文件 chip 的路径序列。装配请求数：**1**。

### 2.3 `active_workers(project_key)` → `Vec<WorkerCard>`

进行中「工人」分段：`WorkerCard { session_id, expert, task_id, task_title, status, started_at }`；点击工人后右栏用 `worker_detail(session_id)`。装配请求数：**1**。

### 2.4 `worker_detail(session_id)` → `WorkerDetail`

右栏工人态：`{ status, task_id, session_id, started_at, events: Vec<TraceEvent { tool, target, out, at }> }`（dispatch 事件流按 attempt 折叠）。装配请求数：**1**（仅在选中工人时调用）。

### 2.5 `list_attempts(project_key, offset, limit)` → `AttemptPage`

进行中「尝试」分段：`AttemptRow { attempt_id, task_id, expert, created_at, result, status, worker_id }`。装配请求数：**1 / 页**。

### 2.6 `list_timeline(project_key, filter, offset, limit)` / `list_audit(project_key, offset, limit)`

见 spec G3；进行中「时间线」「审计」分段。装配请求数：各 **1 / 页**。

### 2.7 `spec_cards(project_key, milestone: Option<MilestoneId>, offset, limit)` → `SpecCardPage`

规格进度列表（列表读面加性扩面，禁止逐行补读详情）：

| 字段 | 用于行 |
|---|---|
| `slug / title / status` | 标题列、状态 pill |
| `roadmap_slug / milestone_title` | 归属（`独立 Spec` 时两者为 None） |
| `tasks_done / tasks_total` | 「n/m 任务」 |
| `debt_count` | 「欠账 N」 |
| `ac_met / ac_total` | 迷你进度条与计数 |

排序：未完成在前。装配请求数：**1 / 页**。替代：原先 `list_specs` 后逐 Spec 查 goals / tasks / settlements。

### 2.8 右栏项目配置

- `forge_dirs::resolve`（产物目录，1 次）与 `forge_agents::views::{expert,skill,hook,mcp}_view`（按识别到的宿主各 1 次，≤ 4 次）：内核 API 直接使用，不在读模型层再包。
- 宿主条目详情：`ExpertView / SkillView` 已含正文，点开不再读。

## 3. 左树（所有项目页共用，`studio-shell-common`）

### 3.1 `project_tree(project_key)` → `ProjectTree`

```
ProjectTree {
  pending_count, open_bug_count, spec_total,
  roadmaps: Vec<RoadmapNode { slug, title, status, milestones: Vec<MilestoneNode {
      id, title, status, ac_done, ac_total,
      specs: Vec<SpecNode { slug, status }> }> }>,
  standalone_specs: Vec<SpecNode>
}
```

折叠与「每批 5 个」在 UI state 完成；排序（未完成在前）读模型内固定。装配请求数：**1**（替代 Roadmap → 里程碑 → Spec 三层逐级调用）。

## 4. Roadmap 透视与里程碑（`studio-roadmap-xray`）

### 4.1 `roadmap_xray(roadmap_slug)` → `RoadmapXray`

```
RoadmapXray {
  roadmap: { slug, title, status, product_acs: Vec<AcNode { id, text, met }> },
  milestones: Vec<MilestoneXray { id, title, status, module_acs: Vec<ModuleAc { id, text, address, met, spec_slugs }> }>,
  specs: Vec<SpecXray { slug, title, status, milestone_id, acs: Vec<AcNode> }>,
  tasks: Vec<TaskXray { slug, local_id, title, status, expert, ac_ids }>,
  counts: { product_acs, milestones, specs, tasks },
  history: Vec<HistoryRow>
}
```

连线边由 UI 从同一返回体组装（产品 AC 行 → 模块 AC 行 → Spec；Spec AC 行 → 任务）。模块 AC 字段不可得时 `module_acs` 为空，UI 走卡片到卡片降级路径。装配请求数：**1**（替代按里程碑逐个 `list_milestone_specs` + 逐 Spec `list_tasks`）。

### 4.2 `milestone_view(milestone_id)` → `MilestoneView`

```
MilestoneView {
  milestone: { id, title, note, status, ac_done, ac_total, roadmap_slug },
  product_acs: Vec<AcNode>,
  module_acs: Vec<ModuleAc + spec_progress: Vec<SpecProgress { slug, title, status, ac_met, ac_total, tasks_done, tasks_total }>>,
  bugs: Vec<BugCard>（该里程碑下属 Spec 的 Bug，首页）,
  history: Vec<HistoryRow>
}
```

装配请求数：**1**。节点摘要弹窗字段全部来自已加载的 `RoadmapXray / MilestoneView`，不再读。

## 5. 规格详情（`studio-spec-detail`）

### 5.1 `spec_detail_card(slug)` → `SpecDetailCard`

```
SpecDetailCard {
  head: { slug, title, roadmap_slug, milestone_title, status, tiers },
  kpi: { tasks_total, tasks_done, in_progress, blocked, ac_met, ac_total },
  goals: Vec<GoalNode { id, title, acs: Vec<AcEvidence {
      id, text, status,
      tasks: Vec<AcTaskRef { task_id, commit, gate, artifacts: Vec<String>, debt: Option<String>, settlement_seq }>} }>,
  tasks: Vec<TaskCard + deps + waiting_on_me>,          // DAG 与泳道
  bugs: Vec<BugCard>,                                    // Bug 卡，首页
  history: Vec<HistoryRow>,
  inspector: { checkpoints: CheckpointMetrics, docs: Vec<DocRef { name, dir, path }> }
}
```

AC 状态聚合（全部命中任务最新结算 met → 达标）在内核完成；每任务最新 settlement 的 commit / gate / artifacts 随 AC 证据行一次带齐。装配请求数：**1**（替代 `query_spec` + 逐任务 `query_task` + 逐任务取 settlement）。任务详情弹窗：用户点开单条时调内核 `query_task`（四节 include），**按需 1 次**，不在装配期调用。

## 6. Bug 台账（`studio-project-ledger`）

| 区块 | 读模型 | 装配请求数 |
|---|---|---|
| 三张分布图 | `bug_stats(project_key)` → by_status / by_error_type `{total, open, fixed, last_seen_at}` / recurrence（内核 `bug_stats`，不经 `list_bugs` 全量） | 1 |
| 全表 | 内核 `list_bugs(status[], search, error_types[], recurrence_only, sort, offset, limit)` → `{ cards, total }` | 1 / 页 |
| Bug 详情弹窗 | 内核 `get_bug`（含链上下文与 revisions） | 按需 1 次 |
| 图表点击 → 筛选 | UI state 写过滤条件 → 重读 `list_bugs` | 1 / 页 |

## 7. 替换对照（禁止形态 → 读模型）

| 禁止（N+1 / 全量） | 改为 |
|---|---|
| Roadmap 列表后逐条拉里程碑、逐里程碑拉 Spec | `project_tree` / `roadmap_xray` |
| Spec 列表后逐 Spec 查 goals、tasks、settlements | `spec_cards` / `spec_detail_card` |
| Spec 详情逐任务 `query_task` 取判据与会话 | `spec_detail_card.goals[].acs[].tasks[]`；`query_task` 只在点开时 |
| 分布图靠 `list_bugs` 全量聚合 | `bug_stats` |
| 缺陷弹窗每次点击重拉 | `get_bug` 结果在页面实体缓存，同 bug 不重拉 |
| 五格 KPI 各自分项查询 | `overview_summary` |
| 壳徽标对每项目分别求和 | `shell_status` |
| 轮询 / 每帧整块重读 | 写径后精确失效 + notify 重读 |

## 8. 装配调用次数断言（集成测，真实规模夹具）

| 场景 | 断言 |
|---|---|
| 挂载壳 + 概览 | 四个计数分区（architecture 11.4）分别断言：trait 面 4（shell_status / overview_summary / active_workers / spec_cards 首页各 1）、聚合面 1（pending_decisions）、bug 面 1（list_bugs 概览 Bug 卡首页 limit 3）、右栏面 ≤ 4（forge_dirs 1 + views ≤ 3）；与项目规模无关 |
| 挂载透视页 | == 1（project_tree，若左树未缓存）+ 1（roadmap_xray） |
| 打开规格详情 | == 1（spec_detail_card） |
| 打开 Bug 台账 | == 1（bug_stats）+ 1（list_bugs 首页） |
| 点开任务 / Bug 详情 | 各 +1 |
| 夹具规模 | ≥ 1000 任务、≥ 400 缺陷、≥ 50 Spec、≥ 7 Roadmap；规模翻倍时上述次数不变 |
