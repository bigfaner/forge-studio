# 架构设计：Studio 壳与公共组件

```yaml
spec: studio-shell-common
baseline: design/ui-usage.md §6（推荐架构，本文以其为基线展开，不另起方案）
components: design/components.md（L0–L5 分层与复用清单，本文只引用其名称）
kernel: crates/forge-spec/src/service.rs · crates/forge-task/src/{query,list}.rs · crates/forge-infra/src/forge_dirs · crates/forge-agents/src/views.rs
```

## 1. 模块与文件落位（基于 §6 目录）

```text
crates/forge-ui/src/
  lib.rs          改：组合根。窗口装配、apply_studio_theme()（替换「Studio V2 Light」，不并存）
  theme.rs        新：Studio 主题注册 + 例外色常量（TYPE_PALETTE、四态色对 HL_*、状态三色、四态 Dot 色）
  shell.rs        改：Studio 根升级——顶栏 / 图标栏 / 状态栏渲染、项目切换弹层、面包屑栈、导航栈、壳级聚合计数
  pages.rs        改：PageId / PAGES / NavTarget / PageSeed / PageMeta 升级（见 §3.3）
  common/
    mod.rs        新：模块门面；对外只 re-export 类型与构造函数
    widgets.rs    新（自现 widgets.rs 迁入收敛）：L2 原语（Dot/Pill/StatusPill/ChipFile/MiniBar/TierChip/Card/DenseRow/KvRow/StudioTooltip/KpiStrip/Segmented/MultiSelect/HistoryCard/CrumbsBar）
    pager.rs      新：分页 state + Pagination 渲染（L3 ListCap/Pager）
    sort.rs       新：未完成在前排序纯函数
    crumbs.rs     新：导航栈 → 面包屑序列纯函数
    highlight.rs  新：悬浮高亮纯函数（不依赖 gpui）
    graph.rs      新：DAG 分层 / 柱图窗口 / 调色板分配纯函数
    charts.rs     新：DonutChart（PieChart 包装）/ TypeBarChart（BarChart 包装）
    dialogs.rs    新：DocSequenceDialog / TransitionDialog / DetailDialog(stacked|wide)
    wire.rs       新：WireCanvas + NodeCard 四态 + TreeRail（左树）
  pages.rs 保持注册表；既有五页文件不动（迁入 pages/ 可后置，不属本 spec AC）
```

- `common/` 只依赖 gpui-kit 与自身数据结构，不依赖领域内核；内核类型由 L4/L5 转换后喂入（components.md §1）。
- 纯函数模块（sort/crumbs/highlight/graph/pager）不依赖 gpui，function 档单测。
- 现有 `widgets.rs` 的 `pill / section_block / kv_row / segmented / search_input` 迁入 `common/widgets.rs` 并按原型收敛（pill 高 20→21、kv_row 键列 84→68），既有调用点同步改 import。

### 建议签名（建议签名，实现时以 gpui-kit 本地源码为准）

```rust
// pages.rs
pub enum NavTarget { Overview, Roadmap { slug: String }, Milestone { roadmap: String, id: String },
                     SpecDetail { slug: String, view: SpecView }, Ledger, Selection(SelectionKind) }
pub enum SpecView { AcLink, Evidence, Dag, Swimlane }
#[derive(Clone, Default)]
pub struct PageSeed { pub project_key: Option<String>, pub nav: Option<NavTarget>, pub selection: Option<String> }
pub struct PageMeta { pub id: PageId, pub order: u32, pub label: &'static str,
                      pub icon: NavIcon, pub group: PageGroup /* 项目管理 | 专家团 | … */ }
pub static PAGES: Vec<PageEntry>;   // 定长数组改为 Vec，可迭代注册表

// shell.rs
impl Studio {
    pub fn navigate(&mut self, target: NavTarget, window: &mut Window, cx: &mut Context<Self>); // 记栈 + pending seed + 重渲染
    pub fn switch_project(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>);   // 清 views + 重置各页 + 面包屑回概览
    fn crumbs(&self) -> Vec<Crumb>;        // 调 common::crumbs
}

// common/sort.rs
pub fn rank(status_rank: u8) -> u8;                      // 页面自行把状态词/枚举映射到 0..3
pub fn sort_by_rank<T>(items: &mut Vec<T>, rank_of: impl Fn(&T) -> u8); // 稳定排序，未完成在前

// common/pager.rs
pub struct PagerState { pub page: usize, pub size: usize /* =10 */, pub total: u64 }
pub struct PageWindow { pub offset: u64, pub total_pages: usize, pub first: bool, pub last: bool }
pub fn window(p: &PagerState) -> PageWindow;             // 0 条 / 整页 / 超界 page 有单测

// common/highlight.rs（不依赖 gpui）
pub struct Edge { pub from: NodeId, pub to: NodeId, pub from_status: EdgeStatus }
pub struct NodeState { pub edges: Vec<Edge>, pub parent: Option<NodeId> }
pub fn highlight(edges: &[Edge], anchor: Option<NodeId>, kin: &Kinship) -> HighlightOut;
pub struct HighlightOut { pub edge_class: BTreeMap<EdgeKey, EdgeClass>, pub node_state: BTreeMap<NodeId, NodeClass> }

// common/graph.rs
pub fn layer(tasks: &[DagTask]) -> Vec<Vec<NodeId>>;     // 依赖最长路径分层，同层按前置序
pub fn bar_window(width: f32) -> (usize /*条数*/, usize /*溢出计数*/); // 宽÷56 上限 20

// theme.rs
pub fn apply_studio_theme(cx: &mut App);                 // 覆盖 Theme 字段（0.B 表）
pub const TYPE_PALETTE: [Rgba; 12];
pub mod hl { pub const HL: (Rgba, Rgba); pub const HL_PASS: …; pub const HL_WAIT: …; pub const HL_BLOCK: …; }
```

## 2. 数据流（每个 AC 的 internal-api 读面）

异步模式统一：页面/壳实体持游标与缓存 → gpui 后台 `cx.spawn` Task 读库 → 写 state → `cx.notify()`；不在 build 时同步读盘（§6）。

- **G1 主题 / 排序 / 分页 / 列表组件**：纯前端与纯函数，无内核读面。排序秩映射由各页提供字符串/枚举 → u8；`common::sort` 只收秩值。
- **G2 壳**：
  - 项目管理组琥珀徽标 = 全部项目待裁决之和。聚合读面为契约 §5 数据缺口（跨 spec/任务/Bug 聚合入口未落地）；读模型 `shell_status`（read-faces api-usage §1.1，一次调用含全项目 pending / bugs / workers 计数）落地前过渡：分项求和；落地后替换，装配请求数 1。
  - 工人/槽位计数：`forge_task::list::task_stats`（crates/forge-task/src/list.rs:363，`TaskStatsInput { project_key }` → `TaskStats`，含运行中与 unmet_pending）；工人运行态经 forge-dispatch 运行态读面（缺口见 §6）。
- **G3 项目切换**：
  - 清单：已登记项目读面未落地（契约 §5），过渡枚举 `project.runtime_dir` 下已有项目目录——`forge_infra::forge_dirs::resolve(&forge_dirs::registry(), &sources, &params)`（crates/forge-infra/src/forge_dirs/mod.rs:255）取 `project.runtime_dir` 键（registry 项见 :96 起），`std::fs::read_dir` 枚举子目录。
  - 每项目三类计数来自读模型 `shell_status` / `list_projects` 附带计数（api-usage §1.1–1.2），不逐项目分项查询；读面落地前过渡同上。
  - 切换后：`Studio::switch_project` 清 `views: HashMap<PageId, AnyView>`、重置各页 state（各页实现 `reset_state()`，经 `PageMount` 重建达成——重建即重置，页面无需持久 state 跨项目）、面包屑回「概览」。
- **G4 公共弹窗**：
  - 文档序列弹窗数据来自调用方传入的文档路径序列（读文件字节 + 读文件 stat），无内核读面；「系统文件浏览器打开」经 `open::that(dir)` 类外部命令。
  - 状态流转弹窗：可选边来自各域 `allowed_transitions`（如 `forge_task::query::task_detail` 的 `allowed_transitions` 字段，crates/forge-task/src/query.rs:396-419，由 `machines().human().available_transitions` 给出）；规格侧用 `SpecService::transition_spec`（service.rs:115）与人专边规则；写径守卫 AC：人专边 / 必填理由边在真实临时库上拒收返回 typed `SpecError`/`TaskError` 码且零落库——实现在弹窗提交回调里直接调内核写径，内核规则即守卫，UI 层不加二次校验。
- **G5 左树**：读模型 `project_tree(project_key)`（read-faces api-usage §3.1，一次调用返回全树 + 里程碑 AC 计数 + 独立 Spec + 三计数），**禁止** Roadmap → 里程碑 → Spec 逐级调用；读模型落地前过渡为逐级调用（标注为待替换）。一次后台 Task 拉全树写入树 state。
- **G6 连线画布 / 高亮**：无内核读面；`highlight` / `graph` 纯函数由调用页喂入边列表与状态。
- **G7 导航**：无读面。注册表测试随扩（PAGES 可迭代 + `PageGroup` 归属字段）。
- **G8 夹具**：临时库经生产写径构造——`SpecService::create_spec`（service.rs:88）、`forge_task` add/record_bug/transition 写径、`transition_spec`（service.rs:115）等，走查 fixture 模块放 `crates/forge-ui/src/fixture.rs`（不设测试开关，走查时按真实路径装载临时库）。

## 3. 状态模型

### 3.1 Studio 根（shell.rs）持有

| 字段 | 说明 |
|---|---|
| `current_project: Option<String>` | 项目键；None = 未选项目 |
| `nav_stack: Vec<NavTarget>` | 面包屑 / 回跳栈；`navigate` push，面包屑点击 pop |
| `views: HashMap<PageId, AnyView>` | 已挂载页面（现状保留）；项目切换时清空 |
| `shell_counts: ShellCounts` | 待裁决聚合、工人/槽位（读模型 shell_status）；写径失效 (ShellStatus) 后重读一次，无定时器、无周期刷新 |
| `proj_pop_open: bool` | 项目切换弹层开关 |

### 3.2 common 层持有（各组件 Entity 内）

- `TreeRail`：`TreeState`（折叠由 gpui-kit Tree state 管理，会话内保持）+ 展开批次（每层已展开批数）+ 数据缓存。
- `DocSequenceDialog`：`docs: Vec<DocItem>`、`index: usize`、`zoom_1to1: bool`。
- `TransitionDialog`：`edges: Vec<TransitionEdge>`、`selected: Option<usize>`、`reason: Entity<TextareaState>`。
- `PagerState`（pager.rs）：page / size / total。
- 悬浮锚点由各页持有（common 只消费），见各页 architecture.md。

### 3.3 导航接线

- `PageId` / `PAGES` 改为可迭代注册表（`Vec<PageEntry>`），`PageMeta.group: PageGroup` 表达「一个图标入口 → 多个子页」（项目管理组含 overview/roadmap_xray/spec_detail/ledger）；侧栏按 group 折叠渲染，徽标取组聚合。
- 页面 emit `NavTarget` → `Studio::navigate` → 记栈 + 设 pending seed → 目标页 build 时由 `PageSeed` 注入 payload；页面间零依赖，页面不 import 其它页面模块。
- 既有 `Selection`（SelectionKind）并入 `NavTarget::Selection` 变体，`page_of(selection)` 逻辑保留。

## 4. 组合方式（引用 components.md）

- 壳：`lib.rs` → `Studio`（shell.rs）→ 顶栏（Brand + ProjectSwitcher + CrumbsBar + SyncPill + Kbd）/ `Sidebar`（SidebarMenuItem ×7 + Badge）/ 舞台（当前页 AnyView）/ `StatusBar`。
- L3 落位：ProjectSwitcher、CrumbsBar、HistoryCard、MultiSelect、ListCap/Pager、TreeRail、WireCanvas/NodeCard、DonutChart/TypeBarChart、DetailDialog/DocSequenceDialog/TransitionDialog 均为 components.md §4 清单项，本页为它们的正本页。
- 本页特有参数：`TreeRail::new(roadmaps: Vec<TreeRoadmap>)`（页面转换后的结构）；`WireCanvas::new(edges, anchor_state)`；`Pager` 接 `PagerState` + on_page 回调；弹窗均接收已转换数据，不接内核类型。

## 5. 依赖与 lint

- forge-ui Cargo.toml 现有：forge-agents / forge-mcp / forge-infra / gpui-kit（crates/forge-ui/Cargo.toml:17-24）。本 spec 新增：**forge-spec、forge-task、forge-dispatch**（G7 AC 点名 forge-dispatch；夹具需要其写径）。
- 开工前在 `lints/src/lib.rs` 的 `internal_allowed()` 登记 forge-ui → forge-spec / forge-task / forge-dispatch（lints/README.md「新增规则与新 crate」节）；同时确认 ast-grep 规则 `forge-ui-no-install-mcp` / `forge-ui-no-hooks-config` 不被触碰（MCP 页数据只经 forge_agents::views）。
- 页面间零依赖：cargo-lints 白名单只登记 crate 级边；模块级零靠 `NavTarget` 回 Studio 根 + review 约定（`pages/project/*` 不 `use crate::pages::project::<其它页>`）。
- `common/` 无内核依赖由 review 把关（lints 不覆盖模块级），common 只 `use gpui_kit::*` 与 `crate::theme`。

## 6. 开工前置与风险

1. **待裁决聚合读面**（契约 §5）：壳徽标与概览 KPI 共用。降级：分项查询求和；聚合入口落地后替换，AC 不变。
2. **已登记项目读面**：降级枚举 `project.runtime_dir`（G3 AC 已明确该过渡，非风险）。
4. **bug 读面**：工作区 crates 中无 bug 域内核（无 forge-bug crate，forge-mcp 无 list_bugs/get_bug 路由）；项目切换行「N Bug」与左树「Bug 台账」计数在 bug 读面落地前显示 0 / 空态。
5. **SpecRow AC 汇总**：左树三级行需 `acDone/acTotal`，`list_specs` 返回 SpecRow 是否含该汇总开工前核销（crates/forge-spec/src/specs.rs）；不可得则左树 meta 先显示任务数，AC 计数后置。
6. **工人/槽位运行态读面**：forge-dispatch 公开查询函数签名开工前核实；不可得则状态栏该项显示「0 个工人运行中 · M 槽位」静态槽位数。
7. **已对齐**：spec.md G7 AC 目录清单与 ui-usage §6 均含 `crumbs.rs`；components.md 的 TreeRail 归 `common/wire.rs`，不建 tree.rs。

## 7. Goal ↔ AC 落点表

| Goal | AC | 落点 |
|---|---|---|
| G1 | 主题注册 / 逐组件取色 / Tooltip | §1 theme.rs、§2 G1；取色纪律见 ui-usage §0.B |
| G1 | sort helper | §1 建议签名、§2 G1 |
| G1 | 分页窗口 helper | §1 pager 签名（0/整页/超界单测） |
| G1 | 列表分页组件 | §4 Pager/ListCap（392/460px） |
| G2 | 顶栏 / 图标栏 / 状态栏 | §4 壳组合、§2 G2 |
| G3 | 项目切换弹层 / 清单 / 切换重置 / 面包屑 | §2 G3、§3.1 switch_project、§1 crumbs.rs |
| G4 | 文档序列 / 节点详情 / 修订卡 / 流转弹窗 / 写径守卫 | §2 G4、§4 L3 弹窗 |
| G5 | 左树三区 / 展开更多 / 内核读面 / NavTarget | §2 G5、§3.2 TreeRail 状态 |
| G6 | 画布元素 / highlight / 四态 / 悬浮不命中 / DAG | §1 highlight+graph、§4 WireCanvas |
| G7 | NavTarget/PageSeed / 注册表 / 目录落位 / 分层 / lints | §1 建议签名、§3.3、§5 |
| G8 | 走查夹具 | §2 G8 |
| G9 | 走查 | 区块清单逐行，依赖 §2 各读面就绪 |
