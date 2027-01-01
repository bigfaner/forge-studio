# 架构设计：Bug 台账页与 Bug 详情弹窗

```yaml
spec: studio-project-ledger
baseline: ../studio-shell-common/design/{ui-usage.md §6, components.md}（Pager/MultiSelect/DonutChart/TypeBarChart/DetailDialog 正本在 shell-common）
manual: design/ui-usage.md
```

## 1. 模块与文件落位

```text
crates/forge-ui/src/pages/project/
  ledger.rs         新：台账页 L5——两栏装配、图表行、筛选条、全表、弹窗触发
  ledger_data.rs    新：读面装配——bug 内核 list_bugs/get_bug 调用 + 聚合统计
  ledger_filter.rs  新：筛选状态机（状态分段 × 类型多选 × 复发链 × 搜索 → 查询描述符）
```

- 修改面：`pages.rs` 注册 `PageId::Ledger`；其余为零——图表、多选、分页、弹窗全复用 shell-common。
- 职责一句话：ledger_data.rs 是本 spec 唯一 import bug 内核的文件；ledger_filter.rs 把四路筛选收敛为一个可哈希的描述符（任何筛选变化 → 重置到第 1 页）。

## 2. 数据流（逐 AC internal-api）

> 数据流以 studio-read-faces/design/api-usage.md 为准（ADR 2026-12-19）：分布图用内核 `bug_stats` 一次返回三组计数，不 `list_bugs` 全量聚合；全表分页用 `list_bugs`；详情 `get_bug` 只在点开时调用并缓存。

- **分布图聚合**（G1）：内核 `bug_stats(project_key)` 一次返回三组计数（api-usage §6，禁止 `list_bugs` 全量聚合）→ 喂 DonutChart / TypeBarChart。**前提**：bug 域内核（`list_bugs` / `get_bug`）当前不在本工作区 crates 中（forge-mcp 亦无对应路由）——读面落点（内核函数签名、项目键入参）开工前由主会话核销；落点确认前本页整体空态。
- **全表分页**（G2）：内核 `list_bugs(status / search / offset / limit)` 每页 10，排序 `sort=active` 由内核承担（UI 不重排）（秩：待修复/阻塞类 0 → 进行中 1 → 已修复/已关闭 2，映射由本页提供）。
- **Bug 详情**（G3）：`get_bug(bug_id)`（含复发链上下文：chronological entries、root bug_id、chain length）→ `BugDialog` 全字段一次拉取；前序 Bug pill 点击 → 同弹窗换 target（不发 NavTarget）；首发任务可点 → `NavTarget::SpecDetail`（经任务所属 Spec 解析）或任务详情（由 spec_detail 的弹窗承接，本页只发 NavTarget，页面间零依赖）。
- **点击筛选同步**（G1 AC）：弧段/图例 → 改 `ledger_filter.status`；柱 → 增删 `types` 集合；与 Segmented / MultiSelect 双向绑定同一份筛选 state，任何变化 → `page=1` + 后台 Task 重拉 + `cx.notify()`。

## 3. 状态模型

`LedgerState`（ledger.rs）：

| 字段 | 说明 |
|---|---|
| `filter: FilterState` | status: Option<BugStatus>、types: BTreeSet<String>、chain_only: bool、search: Entity<InputState> |
| `stats: Option<BugStats>` | 三图聚合缓存 |
| `page: PagerState` | 全表游标（size=10） |
| `rows: Option<Vec<BugRowLite>>` | 当前页缓存 |
| `dialog: Option<String>` | Bug 详情弹窗 target（bug_id） |

- Studio 根持有项目键（PageSeed 注入）；项目切换重建视图即重置。
- 事件：图表回调、筛选回调、行点击（→ dialog）、弹窗内跳转（→ NavTarget 或换 dialog）统一经页面事件枚举处理。

## 4. 组合方式

```text
ledger.rs
├─ TreeRail（L3）                    — 高亮「Bug 台账」行
├─ BugChartsRow（L4）＝ DonutChart(L3, 230 宽, 72px 环) ×2 + TypeBarChart(L3, 吃满, 柱最宽 28)
├─ BugFilterBar（L4）＝ Segmented(L3) + MultiSelect(L3) + Button.xs + search_input(L2)
├─ BugTable（L4）＝ DataTable(L1) + ListCap/Pager(L3)，max_h 460 表头固定
└─ BugDialog（L4）＝ DetailDialog(wide)（L3）两列元信息 + 七段 markdown
```

- 本页特有参数：`DonutChart { segments: Vec<(名, 计数, 色)>, center_total, selected: Option<名>, on_pick }`（按状态图固定四段顺序与配色：红/绿/琥珀/灰；复发链图两段）；`TypeBarChart { data: Vec<(类型, 计数)>, palette_from: 排序序号, overflow: 另有 n 类 }`——调色板取色与窗口截断用 shell-common `common::graph::{bar_window, palette}`。

## 5. 依赖与 lint

- 新增 crate 依赖边：bug 内核 crate 已钉为新 crate forge-project（原样携带 dsh project 域 v1–v2 迁移，见 bug-ledger spec）——**开工前在 `internal_allowed()` 登记后才可 import**；forge-spec 仅在「首发任务 → Spec」跳转需要任务→Spec 映射时引入（经 forge-task 的 `TaskCard.container_slug` 已可解析，通常无需 forge-spec）。
- 页面间零依赖：Bug 详情内跳转只发 `NavTarget`；不 import 其它页面模块。
- 本页无新 function 档模块：柱图窗口/调色板正本在 shell-common `common::graph`（spec 档位说明）；`common::sort` 秩映射由本页提供。

## 6. 开工前置与风险

1. **bug 内核读面整体缺失（最大风险）**：工作区无 bug 域 crate，spec AC 的 `list_bugs / get_bug` 指内核服务函数但落点未定。降级：读面落地前整页渲染空态（三图零值、空表「共 0 条」），不阻塞壳与布局走查之外的功能验收；**G1–G3 的 internal-api AC 建议在读面落地后再排任务**。
2. **offset/limit 支持面**（契约 §5）：内核不给则 UI 层切片，行为不变。
3. **复发链字段**：`get_bug` 复发链上下文（recurrence_of / root）形状以 get_bug 工具语义为准；缺失时「前序 Bug」列显示「无 · 链根」。
4. **夹具耦合**：G4 要求夹具含 20+ 错误类型与复发链——依赖 shell-common G8 夹具与 bug 写径（record_bug）落地，属硬前置。
5. 矛盾登记：spec.md G1 AC 说错误类型柱图「高度与数量成比例、柱最宽 28」，ui-usage §1.1 说柱高 = 数量÷最大×60（60px 绘图区）——一致；但 spec.md G2 AC 表头列「编号、摘要 / 首发任务、错误类型、状态、前序 Bug、报告人、提交哈希」共 7 列，ui-usage §1.2 表格列还含「疑似位置」并入摘要列——实现以 ui-usage 为准（疑似位置并入第二列小字）。

## 7. Goal ↔ AC 落点表

| Goal | AC | 落点 |
|---|---|---|
| G1 | 三图布局 / 纯函数窗口与调色板 / 点击筛选 / 聚合读面 | §4 BugChartsRow、§2 分布图、§3 filter 同步、§6 风险 1 |
| G2 | 筛选条 / 全表 / list_bugs 读面 | §4 BugFilterBar/BugTable、§2 全表、§6 风险 2 |
| G3 | Bug 详情弹窗 / get_bug 读面 | §4 BugDialog、§2 Bug 详情 |
| G4 | 走查 | §1 文件清单、§6 风险 4（夹具硬前置） |
