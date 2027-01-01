# 架构设计：Roadmap 透视与里程碑视图

```yaml
spec: studio-roadmap-xray
baseline: ../studio-shell-common/design/{ui-usage.md §6, components.md}（复用 WireCanvas/NodeCard/TreeRail/HistoryCard/DetailDialog）
manual: design/ui-usage.md
```

## 1. 模块与文件落位

```text
crates/forge-ui/src/pages/project/
  roadmap_xray.rs   新：透视页 L5——页头 seg、四列网格、连线与悬浮接线、节点弹窗触发
  xray_data.rs      新：透视读面装配——内核调用 → 图结构（Node/Edge）→ common::highlight 输入
  milestone.rs      新：里程碑视图 L5——四张卡 + AC↔Spec 连线 + 修订记录卡
  milestone_data.rs 新：里程碑读面装配（query_milestone / list_specs / list_bugs）
```

- 修改面：`pages.rs` 注册 `PageId::RoadmapXray`（NavTarget::Roadmap{slug} / Milestone{roadmap,id} 的目标页）；其余为零——连线、高亮、左树、弹窗全部复用 shell-common。
- 职责一句话：两个 `*_data.rs` 是本 spec 唯一 import forge-spec 的文件，产出图结构供 L3/L4 消费；两个页面文件只组合与接事件。

## 2. 数据流（逐 AC internal-api）

- **页头与计数**（G1）：读模型 `roadmap_xray(roadmap_slug)`（read-faces api-usage §4.1，一次调用返回四列全部节点与计数）；落地前过渡为下列逐项调用（待替换）：`SpecService::get_roadmap(project_key, slug)`（crates/forge-spec/src/service.rs:176）取标题/状态/ac_json 计数；`list_milestones(roadmap_id)`（service.rs:228）取里程碑数；`list_specs(project_key, None)` 过滤归属取 Spec 数；`forge_task::list::list_tasks`（crates/forge-task/src/list.rs:395，`ListTasksInput { project_key, slug: Option<&str>, status_filter: &[], search, sort }`）按容器取任务数。状态 pill → 流转弹窗（shell-common TransitionDialog，写径 `SpecService::transition_roadmap` service.rs:168）。
- **四列网格**：
  - Roadmap 列产品 AC 行：`get_roadmap` 的 `RoadmapRow.ac_json`。
  - Milestone 列模块 AC 行：`query_milestone` 的 `ac_json`（编号/文案/address/挂接 Spec/met）——内核侧字段在 `MilestoneService`（crates/forge-spec/src/milestone.rs:170 `get_milestone`），**注意**：`SpecService` 门面只有 `find_milestone`/`list_milestones`（service.rs:232/228），模块 AC 字段的门面读面开工前核销；不可得走降级路径。
  - Spec 列：`list_specs`（service.rs:128）按 milestone 归属分列；独立 Spec 不进透视页（属左树独立区）。
  - Task 列：来自 `roadmap_xray.tasks`（内核一次拉全容器行，**禁止**逐 Spec `list_tasks`）；过渡期逐 Spec 拉取仅限读模型落地前。
- **连线**（G1 AC）：降级路径 = 产品 AC 行 → 里程碑卡 → Spec 卡（address 字段不可得时）；增强路径（后置 AC）= 模块 AC 行 → Spec 卡。边集由 xray_data.rs 产出 `Vec<Edge>`（common::highlight 输入形状），锚点 id 规则 `data-xr-anchor` 对应 `NodeId` 编码（列+序号），连线几何由 shell-common WireCanvas 承担。
- **悬浮高亮**（G1 AC）：本页只接 state——`hover_anchor: Option<NodeId>` 写入页面实体 → `common::highlight(&edges, anchor, &kinship)` → `.when()` 四态 → `cx.notify()`。亲缘父链 `Kinship` 由 xray_data.rs 从图结构派生（行→卡父链）。
- **里程碑视图**（G2）：读模型 `milestone_view(milestone_id)`（api-usage §4.2，一次调用）；过渡期 `find_milestone` + `list_milestone_specs`（待替换）；相关 Bug 经 bug 读面缺口过滤（§6）；修订记录卡数据 = 里程碑 transitions + reviews（缺口见 §6 风险 2）。
- **节点摘要弹窗**（G3）：五类字段全部来自上文已拉取缓存（roadmap/milestone/spec rows + task cards），不二次读盘；「进入…」动作 emit `NavTarget::Milestone / SpecDetail`。

## 3. 状态模型

`XrayState`（roadmap_xray.rs）：

| 字段 | 说明 |
|---|---|
| `active_roadmap: String` | 页头 seg 选中 slug；项目切换重置为第一条 |
| `graph: Option<XrayGraph>` | 节点/边缓存（含降级/增强两种边集标记） |
| `hover_anchor: Option<NodeId>` | 悬浮锚点；离开画布清 None |
| `collapsed: BTreeSet<NodeId>` | caret 折叠的下属区 |
| `dialog: Option<NodeDialogKind>` | 当前摘要弹窗 |

`MilestoneState`（milestone.rs）：`milestone_id`（来自 PageSeed）、`data: Option<MilestoneBundle>`、`hover_anchor: Option<NodeId>`。

- Studio 根持有导航栈；`PageSeed.nav` 注入 `Roadmap{slug}` / `Milestone{roadmap,id}`，页面 build 时读 seed 拉数据。
- 事件：节点/行点击 → `dialog` 或 `NavTarget`；悬浮只在 `on_mouse_enter/leave` 写 state，卡片级事件目标判定由 NodeCard 组件处理（shell-common）。

## 4. 组合方式

```text
roadmap_xray.rs
├─ TreeRail（L3）                        — 本页高亮 Roadmap 行
├─ 页头：Segmented（L3）+ StatusPill + Pill 计数串
├─ XrayGrid（L4）＝ 四列 h_flex(minmax(190px,1fr), gap 28) × [NodeCard(L3) ×N] + WireCanvas(L3)
├─ 节点摘要弹窗：DetailDialog(stacked)（L3）×五类
└─ HistoryCard（L3，置底）
milestone.rs
├─ 页头卡（Card L2）＋ MiniBar
├─ DenseRow 列表 ×2（承接 Roadmap AC / 相关 Bug）
├─ 两列连线（1.15fr/0.95fr，gap 56）：NodeCard(link-node 变体) + WireCanvas
└─ HistoryCard
```

- 本页特有参数：`NodeCard { kind: Roadmap|Milestone|Spec|Task, title, slug, status, ac_rows, collapsed }`；`WireCanvas { edges, anchors, variant: Bipartite }`（DAG 变体属 spec_detail）。

## 5. 依赖与 lint

- 新增 crate 依赖边：forge-spec、forge-task（与 shell-common 一并登记）；bug 相关不登记（读面缺口期不接线）。
- 页面间零依赖：`roadmap_xray.rs` 不 import `spec_detail` 等页面模块；「进入 Spec」只发 `NavTarget::SpecDetail`。
- 纯函数正本在 shell-common（spec 档位说明），本 spec 无新增 function 档模块，只调用。

## 6. 开工前置与风险

1. **模块 AC 字段（ac_json）读面**（契约 §5）：核销点 = `MilestoneService::get_milestone` 是否经门面暴露模块 AC 明细。不可得 → 降级路径连线（G1 AC 已预置），增强 AC 后置。
2. **transitions / reviews 读面**：`SpecService` 门面无 transitions 查询函数（service.rs 全表核过）；修订记录卡在历史读面落地前显示「暂无修订记录」空态。
3. **bug 读面缺失**：「相关 Bug」卡在落地前不渲染（AC「有则显示」天然降级）。
4. **list_tasks 按多 Spec 批量拉取**：现有 `ListTasksInput.slug` 单容器（list.rs:61-67），N 个 Spec 需 N 次调用——后台 Task 内循环，量级可控；若走查夹具量大，聚合读面后置优化。
5. 内部矛盾登记：spec.md G1 AC 说「模块 AC 字段读面落地前走降级路径」，同时 ui-usage §1 把降级边写成「产品 AC 行 → 里程碑卡片、里程碑卡片 → Spec 卡片」，两条一致无冲突；但 spec.md 后置增强 AC 编号前有异常字符「（ 后置）」，汇总时以内容为准（后置 AC）。

## 7. Goal ↔ AC 落点表

| Goal | AC | 落点 |
|---|---|---|
| G1 | 区块清单 / 两栏与页头 / 四列网格 | §4 组合树、§1 roadmap_xray.rs |
| G1 | 连线降级与增强 / 悬浮高亮 | §2 连线与悬浮、§6 风险 1 |
| G1 | 内核读面（query_roadmap achievement 等） | §2 页头与四列（service.rs:176/184/188/228） |
| G2 | 四张卡 + 修订记录 / 读面 | §4 milestone.rs、§2 里程碑视图 |
| G3 | 五类摘要弹窗 + 进入动作 | §4 DetailDialog(stacked)、§3 dialog 状态 |
| G4 | 走查 | §1 文件清单 + shell-common G8 夹具 |
