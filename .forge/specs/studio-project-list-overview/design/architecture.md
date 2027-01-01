# 架构设计：概览页与右栏项目配置

```yaml
spec: studio-project-list-overview
baseline: ../studio-shell-common/design/ui-usage.md §6、design/components.md（L4 区块清单）
manual: design/ui-usage.md
```

## 1. 模块与文件落位

```text
crates/forge-ui/src/pages/project/
  mod.rs        新：项目页组门面；NavTarget 处理与页间共享类型（仅类型，不含其它页逻辑）
  overview.rs   新：概览页 L5——三栏装配（224/1fr/310）、区块顺序、KPI、响应式 <1120
  overview_data.rs 新：概览读面装配层——内核调用 + 转 common 结构 + 后台 Task 编排
  config.rs     新：右栏默认态（项目配置五卡）L4 区块 ProjectConfigPanel
  worker_inspector.rs 新：右栏工人态 L4 区块 WorkerInspector
```

- 修改面：`pages.rs` 注册 `PageId::Overview`（group=项目管理）；`shell.rs` 左树第一区高亮由 TreeRail 的 active NavTarget 驱动，无 shell-common 代码改动。
- 各文件职责一句话：overview.rs 只组合 L3/L4 与接事件；overview_data.rs 是唯一 import 内核的文件（页面其余部分只见转换后结构）；config.rs / worker_inspector.rs 各自封装一张卡的状态与渲染。

## 2. 数据流（逐 AC internal-api）

后台 Task → state → `cx.notify()`，游标在页面实体。

- **KPI 五格计数**（G1 AC internal-api）：读模型 `overview_summary`（read-faces api-usage §2.1）一次调用；落地前过渡为分项查询（下列条目，标注待替换）：
  - 待裁决：聚合读面缺口（契约 §5）→ 分项求和：`SpecService::list_specs(project_key, Some(&[Draft, AwaitingApproval]))`（crates/forge-spec/src/service.rs:128，签名 `(project_key, status_filter: Option<&[SpecStatus]>)`）+ `forge_task::list::task_stats`（crates/forge-task/src/list.rs:363）。
  - 待验收规格：`list_specs(project_key, Some(&[AwaitingAcceptance]))` 计数。
  - AC 达标：`SpecService::query_roadmap_achievement(project_key, 首条 roadmap)`（service.rs:188 → crates/forge-spec/src/roadmap.rs:231，返回 `RoadmapAchievement { completed, per_milestone, warns }`）聚合；无 roadmap 时显示 0/0。
  - 未闭环 Bug：bug 读面缺口 → 0（空态），见 §6。
  - 正在执行：`task_stats` 的运行中 / 槽位。
- **进行中四分段**：读模型 `active_workers` / `list_attempts` / `list_timeline` / `list_audit`（api-usage §2.3–2.6，各一次调用）；`时间线 / 审计` 无内核读面 → 空态文案（AC 已明确）。
- **规格进度**：读模型 `spec_cards(project_key, milestone, offset, limit)`（api-usage §2.7，行带 AC / 任务 / 欠账计数，一次一页，禁止逐 Spec 补读）；落地前过渡为 `list_specs` 全量 + UI 层切片（待替换）。注意内核 list_specs 无 offset/limit 参数（service.rs:128 只收 status_filter），分页在 UI 层做（契约 §5 的 offset/limit 核销项）；归属行（路线图 › 里程碑）由一次性 `list_roadmaps` + `list_milestones` 建 id→名称映射。
- **待修复 Bug 前 3 条**：bug 读面缺口 → 空态「无待修复 Bug」。
- **待裁决区**：来源同 KPI 待裁决聚合；动作按钮调内核写径（transition_spec 等），chip → shell-common DocSequenceDialog。
- **产物目录卡**：`forge_infra::forge_dirs::resolve(&forge_dirs::registry(), &sources, &params)`（crates/forge-infra/src/forge_dirs/mod.rs:255，`ResolvedDirs::get(key)` :250）；入参 sources/params 由 Studio 根持有的项目键派生（project_key 注入 `DirParams`）。十条目 = 注册表键逐项取 `ResolvedDir { description, dir }`。
- **宿主识别**：读项目目录下 `.claude / .codex / .agents` 存在性（`Path::exists`）；落点表以 host-descriptions 为单源（AC）。
- **专家/技能/MCP/Hook**：`forge_agents::views::{expert_view, skill_view, hook_view, mcp_view}`（crates/forge-agents/src/views.rs:148/91/208/296），入参 `&AgentDefinition` / 落点路径；MCP 只读 `views`（lints 规则 forge-ui-no-install-mcp 禁走 install）。
- **工人态**：选中的工人 → dispatch 运行态 + 事件流读面（缺口，§6）；`×` 清 worker 选择回默认态。

## 3. 状态模型

`OverviewState`（页面实体，overview.rs）：

| 字段 | 说明 |
|---|---|
| `kpi: Option<KpiCounts>` | 后台拉取缓存；None 渲染 Skeleton |
| `decisions: Vec<DecisionItem>` | 待裁决行 |
| `active_tab: ActiveTab`（Workers/Timeline/Audit/Tries） | 进行中分段 |
| `spec_page: PagerState`、`spec_milestone_filter: Option<String>` | 规格进度游标与筛选 |
| `bugs_top: Vec<BugRowLite>` | 前 3 条缓存 |
| `dirs: Option<Vec<ResolvedDirLite>>`、`agents: HostViews` | 右栏缓存 |
| `selected_worker: Option<WorkerRef>` | 右栏工人态开关 |

- Studio 根持有：项目键（经 `PageSeed` 注入）；本页无导航栈责任。
- 项目切换重置：视图随 `Studio::switch_project` 清 `views` 重建，state 天然归零。
- 事件接线：区块回调一律 `cx.emit(OverviewEvent)` → 页面外层转 `NavTarget` / 直接滚动锚点（KPI 1/5 点击滚动到 ②/③，不换页）；规格行 → `NavTarget::SpecDetail`；Bug 行 → Bug 详情弹窗（缺口时按钮隐藏）。

## 4. 组合方式（components.md L4 清单）

```text
overview.rs
├─ TreeRail（L3，shell-common）           — 本页「概览」行高亮、第一区计数
├─ KpiStrip（L3）×5                       — 本页参数：KpiCell { label, value, tone, on_click, tooltip }
├─ DecisionsCard（L4）                    — Card(琥珀头) + DenseRow 变体 + ChipFile + Button 组
├─ ActiveCard（L4）                       — Card + Segmented + ListCap/Pager + DenseRow 四形态
├─ SpecProgressCard（L4）                 — Card + ListCap/Pager + DenseRow(MiniBar+StatusPill)
├─ OpenBugsCard（L4）                     — Card + DenseRow
└─ 右栏：ProjectConfigPanel / WorkerInspector（L4）+ 宿主条目 → DetailDialog(wide)（L3）
```

## 5. 依赖与 lint

- 本页新增 crate 依赖边：forge-spec、forge-task（forge-agents / forge-infra 已有）。均已在 shell-common G7 AC 统一登记 `internal_allowed()`——本 spec 不单独再登记，但开工前置依赖 shell-common 先落该登记。
- 页面间零依赖：`pages/project/overview.rs` 不 import `roadmap_xray / spec_detail / ledger` 模块；跳转全走 `NavTarget`。
- MCP 数据只经 `forge_agents::views`（ast-grep `forge-ui-no-install-mcp`；`McpRegistered/McpRegistration/McpTarget/McpManualCommands` 类型禁用）。

## 6. 开工前置与风险

1. **待裁决聚合读面**（契约 §5）：降级 = 分项查询求和，落地后替换。
2. **时间线 / 审计读面**：降级 = 空态文案（AC 已写明，不阻塞）。
3. **bug 读面缺失**（工作区无 bug 域内核）：未闭环 KPI、待修复 Bug 卡、Bug 行点击在读面落地前为空态/隐藏。
4. **list_specs 无 offset/limit**：分页 UI 层做；内核分页核销后迁入读面（行为不变）。
5. **dispatch 运行态/事件流读面签名**：开工前核销 crates/forge-dispatch 公开函数；不可得则工人态整卡空态、进行中「工人」分段显示槽位静态数。
6. **DSH 宿主落点行**：host-descriptions 核销前不渲染（AC 已后置）。
7. **已对齐**：spec / 手册均为「只识别三类宿主（.claude / .codex / .agents），不做 DSH」（用户裁决）。

## 7. Goal ↔ AC 落点表

| Goal | AC | 落点 |
|---|---|---|
| G1 | 区块清单逐行验收 / 三栏与左树 | §4 组合树、§1 overview.rs |
| G1 | KPI 五格（取值/点击/tooltip/选中态） | §4 KpiStrip 参数、§2 KPI 数据流 |
| G1 | KPI 计数读面 | §2 KPI（list_specs/task_stats/achievement） |
| G1 | 待裁决区 / 规格进度行 NavTarget | §2 待裁决与规格进度、§3 事件接线 |
| G1 | 分页拉取 / 时间线审计空态 / 文案 | §2 规格进度（UI 层分页）、§6 风险 2 |
| G2 | 右栏五卡 / 工人态 / forge_dirs / 宿主识别 / 条目行 / 条目弹窗 / views 读面 | §2 右栏各条、§4 右栏区块 |
| G3 | 走查 | §1 文件清单 + 夹具（shell-common G8） |
