# 架构设计：规格详情与任务详情弹窗

```yaml
spec: studio-spec-detail
baseline: ../studio-shell-common/design/{ui-usage.md §6, components.md}；悬浮规则正本 ../studio-roadmap-xray/design/ui-usage.md §1
manual: design/ui-usage.md
```

## 1. 模块与文件落位

```text
crates/forge-ui/src/pages/project/
  spec_detail.rs    新：详情页 L5——页头、KPI 筛选、四视图切换、右栏、Bug 卡与修订记录卡装配
  detail_data.rs    新：详情读面装配——query_spec / query_impl_checkpoints / list_tasks → 视图模型
  ac_aggregate.rs   新：AC 状态聚合纯函数（function 档，本 spec 的 function 正本）
  task_dialog.rs    新：任务详情弹窗 L4（DetailDialog(wide) 九段编排）
```

- 修改面：`pages.rs` 注册 `PageId::SpecDetail`；`NavTarget::SpecDetail { slug, view }` 的 `view` 枚举与本页 Segmented 对齐。
- 职责一句话：detail_data.rs 唯一 import forge-spec/forge-task；ac_aggregate.rs 不依赖 gpui 与内核（输入已转换的结算列表）；task_dialog.rs 封装弹窗 state 与九段渲染。

## 2. 数据流（逐 AC internal-api）

- **页头与四视图数据**（G1）：读模型 `spec_detail_card(slug)`（read-faces api-usage §5.1，一次调用含 AC 证据行 + 每任务最新 settlement + 任务集 + Bug 卡 + 修订记录 + 检查点）；落地前过渡为下列逐项调用（待替换）：`SpecService::get_spec(project_key, slug)`（crates/forge-spec/src/service.rs:124）→ `SpecDetail { slug, title, status, goals: Vec<GoalWithAcs>, … }`（crates/forge-spec/src/specs.rs:87-89）；查询扩展节 goals / acProjection / latestReviews / transitions 对应 MCP `query_spec` 的 include——内核门面为 `get_spec` 单入口，各节是否随 `SpecDetail` 全量返回开工前核销（缺口，§6 风险 1）。
- **检查点指标**（右栏）：`query_impl_checkpoints(slug)`（主 agent 工具背后的内核函数，crates/forge-task/src/checkpoints.rs）→ 检查点 / 任务数 / 提交数 / 修复数 / 证据欠账五个数；函数公开签名开工前核销（§6 风险 2）。
- **任务集**：`forge_task::list::list_tasks(conn, &ListTasksInput { project_key, slug: Some(spec_slug), status_filter: &[], search: None, sort: ListSort::Created })`（crates/forge-task/src/list.rs:395；`TaskCard` 字段 list.rs:76-89）→ KPI 计数、AC 连线右列、DAG、泳道共用同一份缓存，KPI 只是过滤投影（不重新读库）。
- **AC 连线**（G1）：左列 = `SpecDetail.goals` 展开的 AC 行；右列 = 命中该 AC 的任务卡（映射由 detail_data.rs 按 AC 编号匹配任务）；边 `AC → 任务`，一条 AC 多边；`hover_anchor` → `common::highlight`（兄弟 = 同 AC 其它任务，Kinship 父链按 AC 编号建）。
- **DAG**（G1）：分层用 shell-common `common::graph::layer`（依赖最长路径、同层按前置序）；前置边来自 `TaskCard.prerequisites`（list.rs:85，list_tasks 已水化）；端点错开 26 / 终点抬高 7 的几何由 WireCanvas DAG 变体承担，几何单测在 shell-common graph 模块。
- **AC 证据**（G2）：来自 `spec_detail_card.goals[].acs[].tasks[]`（内核聚合，**禁止**装配期逐任务取结算）；过渡期 `forge_task::list::task_settlements(conn, project_key, slug)`（crates/forge-task/src/list.rs:448，`ContainerSettlementRow { slug, local_id, commit_hashes, evidence_debt_count, … }` :419-426）；聚合函数 `ac_aggregate::aggregate(hits: &[SettlementHit], met: bool) -> AcState`（全部 success 且 met → 达标 / 任一未达 → 未达标 / 零命中 → 无任务数据），function 档单测。
- **证据 chip**：该 AC 全部任务的产物并集（evidence 路径），chip 点击 → shell-common DocSequenceDialog，序列从点中项开始。
- **任务详情弹窗**（G4）：`forge_task::query::query_task(conn, &QueryTaskInput { project_key, slug, local_id, include: QueryInclude { prerequisites: true, waiting_on_me: true, records: true, sessions: true } })`（crates/forge-task/src/query.rs:344；`QueryInclude` :318-323；`QueryTaskResult` :334-341）+ `task_detail`（query.rs:400，`TaskDetail` 含 brief/acceptance_criteria/scope/tiers/complexity/allowed_transitions :383-397）；最近结算取 `task_settlements` 中该任务 seq 最大条。九段字段全部有则显示，缺段隐藏。

## 3. 状态模型

`SpecDetailState`（spec_detail.rs）：

| 字段 | 说明 |
|---|---|
| `spec: Option<SpecBundle>` | get_spec + 任务缓存 |
| `view: SpecView` | AcLink / Evidence / Dag / Swimlane；PageSeed 注入初值 |
| `kpi_filter: Option<KpiKind>` | 五格筛选；None = 全部任务投影 |
| `hover_anchor: Option<NodeId>` | 连线/DAG 共用（切视图时清空） |
| `bug_rows / history` | Bug 卡与修订记录缓存 |
| `dialog: Option<TaskDialogTarget>` | 任务详情弹窗目标 |

`TaskDialogState`（task_dialog.rs）：`result: QueryTaskResult`、`detail: TaskDetail`、`settlement: Option<…>`；状态 pill 可点 → TransitionDialog（写径 `forge_task::transition`，人专边内核拒收）。

- Studio 根持有导航栈；项目切换重建视图即重置。事件：KPI 点击改 `kpi_filter` + notify；依赖关系前置/后继 pill 点击 → 换弹窗目标（同页内重组弹窗，不发 NavTarget）；修复来源 pill → `NavTarget` 或同库另一任务弹窗（实现取后者，避免跨页）。

## 4. 组合方式

```text
spec_detail.rs
├─ TreeRail（L3）                       — 高亮 Spec 三级行
├─ 页头：标题 + slug · 路线图 › 里程碑 + 打回 / ✓ 验收通过（仅待验收）
├─ KpiStrip（L3）×5（筛选态）
├─ Card 头标题 + Segmented（四视图）
├─ 视图：AcLink（NodeCard+WireCanvas）/ AcEvidence（L4）/ DagView（L4，graph 变体）/ Swimlane（L4）
├─ BugCard（L4，有则显示）→ Bug 详情（缺口时空）
├─ HistoryCard（L3）
└─ 右栏 SpecInspector（L4）+ 文档清单 → DocSequenceDialog（单文件）
task_dialog.rs → DetailDialog(wide)（L3）九段正文
```

## 5. 依赖与 lint

- 新增 crate 依赖边：forge-spec、forge-task（与 shell-common 一并登记 `internal_allowed()`）。
- 页面间零依赖：不 import `roadmap_xray / overview / ledger`；「打回 / 验收通过」与状态 pill 均走 shell-common TransitionDialog + 内核写径，不自己拼边规则。
- ac_aggregate.rs 只依赖 std（function 档）；theme 取色纪律同 shell-common（页面无裸 hex）。

## 6. 开工前置与风险

1. **query_spec 各节读面**：`get_spec` 返回的 `SpecDetail` 是否含 acProjection / latestReviews / transitions 明细开工前核销（specs.rs:87）；缺节降级：AC 证据页只显示 AC 行与任务分组（无聚合态则显示「无任务数据」），修订记录卡空态。
2. **query_impl_checkpoints 内核公开签名**：crates/forge-task/src/checkpoints.rs 存在但门面函数签名未核销；不可得则右栏「检查点指标」整盒空态。
3. **bug 读面缺失**：Bug 卡在 bug 内核落地前不渲染（AC「有则显示」降级）。
4. **AC→任务命中关系**：内核无「AC 覆盖哪些任务」查询；命中由任务的 acceptance/evidence 字段与 AC 编号匹配派生（detail_data.rs），匹配规则开工前与夹具核对，避免静默漏配。
5. 矛盾登记：spec.md G1 AC 说页头「待验收时『打回』/『✓ 验收通过』」，而右栏 AC 说「不设一键验收」——两者不矛盾（页头按钮走状态流转写径、右栏无入口），但实现时注意页头按钮也须经 TransitionDialog 确认，不直发写径。

## 7. Goal ↔ AC 落点表

| Goal | AC | 落点 |
|---|---|---|
| G1 | 区块清单 / 三栏页头 / KPI 筛选 | §4 组合树、§3 kpi_filter |
| G1 | AC 连线 / DAG / 泳道 / 读面 | §2 AC 连线与 DAG、§4 四视图 |
| G2 | AC 证据分组 / 聚合纯函数 / 证据 chip | §2 AC 证据、§1 ac_aggregate.rs |
| G3 | Bug 卡 / 修订记录 / 右栏 | §4 BugCard/HistoryCard/SpecInspector、§6 风险 1-3 |
| G4 | 任务弹窗头部 / 元信息 / 九段 / 读面 | §4 task_dialog、§2 query_task 四节 |
| G5 | 走查 | §1 文件清单 + shell-common G8 夹具 |
