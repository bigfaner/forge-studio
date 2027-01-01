# 架构设计：能力作用域（capability-scope）

> 对应 spec：`.forge/specs/capability-scope/spec.md`。本文只覆盖 spec 的 AC 所要求的结构与边界，不复述 AC。实现者凭本文 + spec 即可开工。

## 1. 模块与数据流

```mermaid
flowchart TD
    subgraph shell["forge-ui shell.rs（Studio 壳）"]
        VS["view_scope: ViewScope<br/>（壳级查看口径）"]
        PK["project_key / projects<br/>（当前项目与清单）"]
        JP["jump_for_toast()<br/>toast 专用切换入口"]
        SP["switch_project()<br/>（口径回生效）"]
        SEED["PageSeed 扩展：<br/>view_scope / project_root / projects"]
    end

    subgraph pages["forge-ui 五页"]
        HDR["common/widgets 页头三段开关"]
        SK["skills_page / experts_page"]
        MCP["mcp_page / hooks_page"]
        INT["integration_page"]
    end

    subgraph catalog["forge-ui catalog.rs（页面共享层）"]
        RESCAN["rescan ×2：用户根 + 项目根"]
        MERGE["merge_status()<br/>两级状态合并纯函数"]
        VIEWS["skill_view / expert_view /<br/>mcp_view / hook_view（增 scope）"]
        DSCAN["scan_delete_targets()<br/>删除级联扫描"]
    end

    subgraph kernel["forge-agents 内核"]
        DIG["capabilities/digests.rs<br/>摘要按层级分表"]
        CAP["capabilities/mod.rs<br/>record/clear 按 env.scope"]
        VW["views.rs<br/>skill_view/expert_view 增 scope"]
        INST["install::run / AssetEnv<br/>（scope 已带，不改签名）"]
    end

    TOAST["gpui-kit Notification<br/>挂窗口 push_notification"]

    VS --> SEED --> pages
    PK --> SEED
    HDR -->|ScopeEvent| VS
    SP --> VS
    JP --> VS
    TOAST -->|on_click| JP
    SK --> RESCAN --> MERGE
    MCP --> VIEWS --> MERGE
    SK --> VIEWS
    INT --> VIEWS
    SK -->|WriteJob+落点| CAP
    INT -->|InstallRequest.system(scope,…)| INST
    SK --> TOAST
    INT --> TOAST
    SK --> DSCAN
    CAP --> DIG
    VIEWS --> VW
```

依赖方向不变：forge-ui → forge-agents（只走 crate 根 re-export）、forge-ui → gpui-kit；kernel 内 install/capabilities/views 不依赖 forge-ui。不新增 crate、不新增模块目录；共用件下沉 `crates/forge-ui/src/common/widgets/`。

## 2. 关键类型与函数签名

```rust
// ── 壳：crates/forge-ui/src/shell.rs ─────────────────────────────────────

/// 查看口径（新增，页面共享；放 pages.rs 或 shell.rs 均可，随 PageSeed 走）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewScope {
    #[default]
    Effective, // 生效
    User,      // 用户级
    Project,   // 项目级（仅当前项目）
}

impl Studio {
    view_scope: ViewScope, // 新字段，初始 ViewScope::Effective

    /// 页头三段开关回调（经 ScopeEvent 订阅路由进来）
    pub fn set_view_scope(&mut self, scope: ViewScope, cx: &mut Context<Self>);
    /// toast 专用切换：不经 switch_project，不回概览、不重读项目清单
    pub fn jump_for_toast(&mut self, project_key: &str, page: PageId, cx: &mut Context<Self>);
}

// ── 事件通道：crates/forge-ui/src/pages.rs ───────────────────────────────

/// 页面 → 壳：查看口径切换。PageMount 增加第三条 Subscription。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeEvent {
    SetViewScope(ViewScope),
}

/// PageSeed 扩展（其余字段不动；Default 保持 ViewScope::Effective）
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageSeed {
    pub project_key: Option<String>,
    pub project_name: Option<String>,
    pub nav: Option<NavTarget>,
    pub selection: Option<String>,
    pub view_scope: ViewScope,            // 新
    pub project_root: Option<PathBuf>,    // 新：当前项目根（顶栏 ProjectRow.path）
    pub projects: Vec<ProjectRow>,        // 新：项目清单快照（与顶栏同源，对话框下拉用）
}

// ── 两级状态合并：crates/forge-ui/src/catalog.rs ─────────────────────────

/// 一个口径下某条目在某 Agent 的界面侧状态（不改 forge_agents::EntryStatus）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergedStatus {
    /// 该条目按此层级的落点如实显示该状态
    Level(forge_agents::EntryStatus),
    /// 项目级未装而用户级已装：徽标显示「用户级」
    UserBadge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeInput {
    Effective,
    UserLevel,
    ProjectLevel,
}

/// 纯函数；`project: None` 表示没有项目根（等同用户级）
#[must_use]
pub fn merge_status(
    input: MergeInput,
    user: forge_agents::EntryStatus,
    project: Option<forge_agents::EntryStatus>,
) -> MergedStatus;

// ── 视图（catalog 包装层）：crates/forge-ui/src/catalog.rs ────────────────

pub fn skill_view(agent_ix: usize, scope: Scope, scope_root: &Path, name: &str, canonical: &str)
    -> forge_agents::SkillView;
pub fn expert_view(agent_ix: usize, scope: Scope, scope_root: &Path, name: &str)
    -> forge_agents::ExpertView;
pub fn mcp_view(agent_ix: usize, scope: Scope, user_root: &Path, project_root: &Path)
    -> forge_agents::McpView;
pub fn hook_view(agent_ix: usize, scope: Scope, scope_root: &Path) -> forge_agents::HookView;

// ── 内核视图：crates/forge-agents/src/views.rs ───────────────────────────

pub fn skill_view(definition: &AgentDefinition, scope: Scope, scope_root: &Path,
    name: &str, canonical: &str) -> SkillView;
pub fn expert_view(definition: &AgentDefinition, scope: Scope, scope_root: &Path,
    name: &str, canonical: &str) -> ExpertView;
// hook_view / mcp_view 签名不变（已带 scope 位或由调用方选根）

// ── 内核摘要：crates/forge-agents/src/capabilities/digests.rs ────────────

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryDigests {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canonical: Option<String>,
    /// 用户级摘要表（旧字段，语义不变——旧文件整表当用户级读）
    #[serde(default)]
    pub agents: BTreeMap<String, Option<String>>,
    /// 项目键 → 该项目级摘要表；旧文件无此字段，serde default 为空
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub projects: BTreeMap<String, ProjectDigests>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDigests {
    #[serde(default)]
    pub agents: BTreeMap<String, Option<String>>,
}

// capabilities/mod.rs 内部（pub(crate)，无公开签名变化）：
fn recorded_digest(forge_home: &Path, kind: CapabilityKind, name: &str, agent: Agent,
    scope: Scope, scope_root: &Path) -> Option<String>;
fn record_agent_digest(forge_home: &Path, kind: CapabilityKind, name: &str, agent: Agent,
    scope: Scope, project_key: &str, digest: &str) -> Result<(), CapabilityError>;
fn clear_agent_digest(forge_home: &Path, kind: CapabilityKind, name: &str, agent: Agent,
    scope: Scope, project_key: &str) -> Result<(), CapabilityError>;
// project_key 派生：Scope::User 时不参与；Scope::Project 时由
// capabilities/mod.rs 内新增的小函数从 AssetEnv.project_root 归一得到：
//   fn project_digest_key(root: &Path) -> String
//   // root.to_string_lossy() 后统一 '/' 分隔符并转小写（Windows 盘符/路径
//   // 大小写不敏感，分隔符混用会被同一个项目两次写径命中），作为摘要表键。
// 不需要与壳的 ProjectRow.key 一致：ProjectRow.key 来自 forge-project 登记表
// （studio_read::list_projects 读 project_projects 表），不是路径派生值，仓库
// 里也没有可从路径反推它的函数。项目级摘要的读与写两侧都只经 scope_root
// （写侧 AssetEnv.project_root，读侧 capabilities::status / on_disk_digest 的
// scope_root 参数），键只是摘要表内部索引，从不与壳项目键做 join；唯一约束
// 是同一项目根两次写径得到同一键，由上述归一保证。

// ── 安装对话框共用件：crates/forge-ui/src/common/widgets/ ────────────────

/// 对话框落点选择状态（各页对话框内持有一份）
#[derive(Clone, Debug, PartialEq)]
pub struct InstallTargetPick {
    pub scope: Scope,                  // 用户级 / 项目级
    pub project_key: Option<String>,   // scope == Project 时生效，默认当前项目
}

/// 三页共用部件（common/widgets 新增，模块内导出）：
/// - scope_choice_row：用户级/项目级二选一（无项目时项目级不可选 + 提示文案）
/// - project_select：项目下拉（入参 Vec<ProjectRow>，含路径）
/// - target_path_rows：落点路径列表（入参 [(agent 名, 落点路径)]）
```

## 3. 逐题设计

### 3.1 查看口径作为壳级状态

**放哪**：`Studio` 新增字段 `view_scope: ViewScope`（shell.rs）。它和 `project_key` 同级：是壳的查看状态，不是任何一页的私有状态，五页读同一份、换页回来不变。

**下发**：经 `PageSeed`。`view()` 在挂载或重挂页面时构造 seed，把 `view_scope`、`project_root: Option<PathBuf>`（当前 `ProjectRow.path`）、`projects: Vec<ProjectRow>`（清单快照）一起塞进 seed；页面 build 时读一次并存入自身状态。页面渲染三段开关的选中项以自身状态为准，自身状态来自 seed，所以与壳一致。

**切换事件流**：

1. 页头三段开关（common/widgets 共用件）点击 → 页面 `emit(ScopeEvent::SetViewScope(scope))`；
2. `pages::mount()` 增加第三条订阅，路由到 `Studio::set_view_scope`；
3. `set_view_scope` 做三件事：写 `view_scope`、把当前页从 `views` 中移除、park 一份 `pending_seed`（同页、新口径）→ 下帧 `view()` 用新 seed 重挂页面，页面按新口径重扫/重读。切页时不 drop：五页共享一份壳状态，目标页挂载时 seed 带的就是当前口径，天然跨页一致（AC「切一次后专家页与之一致」）。

**没有项目时**：seed 的 `project_root`/`project_key` 为 `None`，开关件据 seed 渲染「项目级」不可点 + 悬停「先在项目列表选择项目」，段下不显示项目名。

**切换项目回落**：落点在 `select_project_default`（shell.rs，`switch_project` 与启动默认选中共同走它）——`select_project_default` 内加一行 `self.view_scope = ViewScope::Effective;`。所有「切项目」路径（顶栏弹层、启动默认）自动覆盖；`jump_for_toast` 不走这里（见 3.2），是唯一例外。

**当前项目根的来路**：与项目概览右栏 `config.rs` 同源——顶栏 `ProjectRow.path`（壳项目清单投影），本次经 seed 下发，页面不再各自取 `std::env::current_dir()`。

### 3.2 toast 跳转的专用切换入口

**新入口** `Studio::jump_for_toast(project_key, page, cx)`，与 `switch_project` 并列：

- 写 `project_key`、`view_scope = ViewScope::Project`、`current = page`；
- `views.clear()` + `nav_stack.clear()`（项目换了，旧项目视图与栈必须作废）；
- 触发 `reload_counts`；
- **不调** `reload_projects`、**不**把 `current` 回 `PAGES[0]`、**不** park 概览 seed。

由此既有测试 `switch_project_clears_views_and_resets_breadcrumb` 走的仍是 `switch_project → select_project_default` 路径，一行不改即继续绿；「口径停在项目级」的例外只存在于这个新入口。

**发起页信息的传递**：不需要壳参与。页面实体在 `build(window, cx, seed)` 时拿到的 `cx: &mut Context<Studio>` 可以 `cx.entity().downgrade()` 捕获 `WeakEntity<Studio>`；同时页面知道自己的 `PageId`（build 处常量）。安装后台任务（`cx.spawn`）在闭包里捕获这两样：`origin_page: PageId` 与 `WeakEntity<Studio>`。装完弹 toast 时，`Notification::on_click` 闭包持同一份捕获，点击时 `studio.update(cx, |s, cx| s.jump_for_toast(&target_key, origin_page, cx))`。

**可跳转条件判定**（toast 构造处）：落点为 `Scope::Project` 且所选项目 key ≠ 壳当前 project_key 时，toast 文本追加「点击切换到该项目」并挂 `on_click`；否则不挂。

### 3.3 两级状态合并

**合并放在状态层，不放视图层。** 四页接入方式分两类：

- **技能页 / 专家页**：`catalog::rescan` 对用户根与项目根各扫一次（`rescan(home, Scope::User, user_root)` 与 `rescan(home, Scope::Project, project_root)`），得到两级 `Scan`；按条目名对齐（`Entry.name`，同名只一行），逐 Agent 调 `merge_status` 得 `MergedStatus`，再映射成徽标。
- **MCP 页 / Hook 页**：视图来自 `forge_agents::views`（`mcp_view` / `hook_view`）。对每个 Agent 构造两份视图（用户根一份、项目根一份），页状态里存两级视图，徽标在页状态层对两级状态（`McpRegistered` → 徽标、`HookEntryView.installed` → 徽标）调同一个 `merge_status` 思路合并。视图函数本身只回答「这一层的状态」，不知道另一层存在——合并规则是界面策略，不进内核。

**纯函数**：

```rust
pub fn merge_status(input: MergeInput, user: EntryStatus, project: Option<EntryStatus>) -> MergedStatus
```

规则（与 Goal 2 一一对应）：

| input | project | 结果 |
|---|---|---|
| Effective | `Some(s)` 且 s 非缺失 | `Level(s)`（项目级那份） |
| Effective | `Some(Missing)` 或 `None` | `Level(user)` |
| UserLevel | 任意 | `Level(user)` |
| ProjectLevel | `Some(s)` 且 s 非缺失 | `Level(s)` |
| ProjectLevel | 未装、user 已装 | `UserBadge`（徽标「用户级」，悬停提示文案由渲染层给） |
| ProjectLevel | 两级都未装 | `Level(Missing)`（未安装） |

「已装」判定辅助：`fn level_installed(s: &EntryStatus) -> bool { !matches!(s, EntryStatus::Missing) }`。`Unknown`（读失败）按已装对待——盘上有文件，宁可多显示状态字也不误报未安装。

**位置**：`crates/forge-ui/src/catalog.rs` 顶层（`MergedStatus` / `MergeInput` / `merge_status` / `level_installed`），紧邻 `Entry` / `rescan`。catalog.rs 是页面共享层不是页面，四页都可 import，不触 `forge-ui-page-no-cross-import`。函数体 ≤ 15 行，单元测试直接写在 catalog.rs `#[cfg(test)]`，纯输入输出、零 IO。

**徽标渲染**：`MergedStatus::Level(EntryStatus)` 走现有 `status_pill_variant` / `status_word`；`UserBadge` 是新徽标样式（common/widgets/tag.rs 增一个 `user_badge()`：文案「用户级」+ tooltip「当前项目未单独安装，使用用户级那一份」）。

### 3.4 内核三处按层级处理

**(a) 安装摘要按层级分开记录（digests.rs）**

文件结构扩法见 §2 的 `EntryDigests`：用户级留在原 `agents` 字段（旧文件兼容：无 `projects` 字段时 serde default 为空表，旧数据全部当用户级读，零迁移）；项目级进新增 `projects` 表，键为 `forge_infra::project_key` 从项目根派生的项目键（与壳 `ProjectRow.key` 同一套归一规则；同一条目同一项目所有 Agent 共用一个键）。

记录/清除入口都在 `capabilities/mod.rs` 的私有 `record_agent_digest` / `clear_agent_digest` / `recorded_digest`，加 `scope: Scope` 与 `project_key: &str` 参数：

- `record`：`Scope::User` → 写 `entry.agents`；`Scope::Project` → 写 `entry.projects[project_key].agents`。同一能力同一 Agent 两级各装一次互不覆盖（Goal 9）。
- `clear`：只清 env 所指层级的那一格；`Scope::Project` 清完若 `ProjectDigests.agents` 为空则连 `projects[key]` 一并移除。用户级摘要在项目级卸载后原样保留（Goal 9「卸载项目级后用户级仍显示已安装」）。
- `recorded_digest`（`status()` 的读径）：按 scope 取对应表。**`capabilities::status` 公开签名不变**（本就带 `scope, scope_root`），内部从 `scope_root` 派生 project_key 后查对应层级——调用方零改动。

`install_custom_skill` / `uninstall_custom_skill` / `install_custom_expert` / `uninstall_custom_expert` 公开签名不变：`AssetEnv` 已含 `scope` 与 `project_root`，内部派生 project_key 传入 record/clear。

**(b) 卸载只清本层级**

即 (a) 的 clear 侧。落盘文件删除本就按 `env.scope` 选 layout（install 模块既有行为），本次只需保证摘要清除同步按 scope 分格，无额外编排。

**(c) `skill_view` / `expert_view` 增作用域与根（views.rs）**

```rust
// 改前
pub fn skill_view(definition, home_root: &Path, name, canonical) -> SkillView   // 写死 install.user
pub fn expert_view(definition, home_root: &Path, name, canonical) -> ExpertView // 写死 install.user.agents_dir
// 改后
pub fn skill_view(definition: &AgentDefinition, scope: Scope, scope_root: &Path, name: &str, canonical: &str) -> SkillView
pub fn expert_view(definition: &AgentDefinition, scope: Scope, scope_root: &Path, name: &str, canonical: &str) -> ExpertView
```

内部把 `definition.install.user.skill_dir` / `.agents_dir` 换成 `definition.install.layout(scope).skill_dir` / `.agents_dir`，`resolve(scope_root)`。`SkillView` / `ExpertView` 结构体不变（`target_dir` / `target_file` 字段语义改为「该层级落点」）。

**调用方影响面**（全仓 grep 收齐，共三处消费方）：

| 调用方 | 改动 |
|---|---|
| `forge-ui/src/catalog.rs` 的 `skill_view` / `expert_view` 包装 | 签名加 `scope, scope_root`，透传 |
| `forge-ui/src/experts_page.rs` L1386 直接调 `forge_agents::expert_view` | 改走 `catalog::expert_view` 传当前口径（顺带消除越层直调） |
| `forge-ui/src/skills_page.rs` 两处 `catalog::skill_view` | 传当前口径的 scope 与根 |
| `forge-agents/tests/views.rs` 7 处 | 调用点补 `Scope::User, home.path()`，语义不变 |

### 3.5 安装对话框的落点与项目选择

**对话框状态模型**（页面状态内新增一份，技能/专家页为 `InstallTargetPick` 并入 `InstallPick` 所在的对话框状态；集成页并入 `IntegrationState` 确认框前的新字段）：

```rust
pub struct InstallTargetPick {
    pub scope: Scope,
    pub project_key: Option<String>,
}
```

**默认落点推导**（打开对话框时一次算出）：

| 当前口径 / 徽标 | 默认 scope |
|---|---|
| 项目级视图 | `Scope::Project` |
| 生效视图，徽标 `MergedStatus` 取自项目级那份（即 `Level(s)` 的落点为项目级） | `Scope::Project` |
| 生效视图，徽标取自用户级；用户级视图 | `Scope::User` |

`project_key` 默认当前项目（seed 的 `project_key`）；没有当前项目时 `scope` 禁选 `Project`（沿用安装对话框的禁用提示行，文案「先在项目列表选择项目」）。

**落点路径列表的数据来源**：确认前按「已勾选 Agent + 所选 scope + 所选根」现算——`AGENTS[ix].definition().install.layout(scope).skill_dir.resolve(root)`（技能）/ `.agents_dir.resolve(root)`（专家）/ 集成页按该 Agent 的 run 目标（`layout(scope)` 各落点）。项目下拉换选项时重算，路径文本即含新根（AC「切换项目下拉后落点路径文本含新根」）。

**项目下拉数据源**：seed 里的 `projects: Vec<ProjectRow>`（壳清单快照，与顶栏弹层同源同数据类型，含 `path` 即项目根）。对话框不再自己读盘列项目。

**共用部件**：落点单选行、项目下拉、落点路径列表三件下沉 `common/widgets/`（§2 的 `scope_choice_row` / `project_select` / `target_path_rows`）。技能页、专家页、集成页三个对话框各嵌这同一组部件；`detail.rs` 的「安装到 Agent」按钮与 `install_pick_row` 不改职责——`install_pick_row` 仍管逐 Agent 行，落点选择在它上方的共用块。**不做** MCP/Hook 页的安装对话框（边界：安装入口只在集成页）。

### 3.6 删除级联扫描

**中间表示**（catalog.rs，供技能/专家两页共用）：

```rust
/// 一个已登记落点（一行可卸载目标）
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteTarget {
    pub agent_ix: usize,
    pub scope: Scope,                        // User 或 Project
    pub project: Option<ProjectRef>,         // Project 时必 Some
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectRef {
    pub key: String,
    pub name: String,
    pub root: PathBuf,
}

/// 扫描结果：按「用户级 / 项目名」分组 + 各组计数 + 单项失败
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeleteScan {
    pub groups: Vec<DeleteScanGroup>,        // 首组恒为用户级，其后按项目名
    pub failures: Vec<DeleteScanFailure>,    // 扫描失败的项目在此，不阻塞其余
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteScanGroup {
    pub label: String,                       // 「用户级」或项目显示名
    pub targets: Vec<DeleteTarget>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteScanFailure {
    pub project: Option<String>,             // None = 用户根扫描失败
    pub reason: String,
}
```

**扫描**：`catalog::scan_delete_targets(kind, name, forge_home, user_root, projects: &[ProjectRow]) -> DeleteScan`。用户根一次；`projects` 里每个项目一次（该项目的项目级 layout 下逐 Agent 探测已装，探测函数与 `skill_installed` / `expert_installed` 同法但按 `layout(Scope::Project)` 取根）。单项目探测失败 → 记一条 `DeleteScanFailure`，继续下一项目。

**卸载与既有语义的衔接**：确认后按 `DeleteTarget` 逐项调 `capabilities::uninstall_custom_skill/expert`（`AssetEnv { scope, project_root }` 对应各项目根）。任一项失败 → 收进 `Vec<UninstallFailure { target, reason }>`，继续其余项；**只要非空就不调 `capabilities::delete`，正本保留**——与现技能页 `perform_write` 的 `WriteJob::Delete` 分支「存在卸载失败，正本保留未删」同一语义，只是失败粒度从「Agent 级」细到「Agent × 层级」。失败落点回填对话框列表（`failures` 区块逐行列 Agent 名 + 层级 + 项目名 + 原因）；无失败则删除正本。每组计数 = `group.targets.len()`，显示在组标题旁。

### 3.7 安装/卸载结果到 toast 的数据流

**构造位置**：每页的 `cx.spawn` 写径回流的 `update_in` 闭包里，逐 Agent 构造一条 toast。写径本身已按 Agent 分次调用（技能页 `perform_write` 逐 agent 循环、集成页 `perform` 单 Agent 一次调用），所以把循环产出从「合并 lines」改为「逐 Agent 结果」：

```rust
pub struct AgentRunOutcome {
    pub agent_ix: usize,
    pub capability_name: String,        // 能力名（toast 句子的主语）
    pub capability_kind: CapabilityText, // 技能 / 专家；集成页为「全部技能与专家」
    pub result: Result<(), String>,     // Err = 失败原因（error.to_string()）
    pub lines: Vec<(bool, String)>,     // 该 Agent 的 emit 流，供派生细节
}
```

单个 Agent 失败不中断循环，其余 Agent 照常产出成功 toast（AC）。构造规则（每 Agent 恰一条；文案以 ui-usage.md §5 文案表为准，本表只定级别与取数来源）：

| 结果 | 取数来源 | 级别 |
|---|---|---|
| 成功 | 能力名、层级与项目名（项目级取所选项目名） | `Notification::success` |
| 成功 + 触发备份 | 备份目录说明：从该 Agent 的 emit 流取前缀 `已备份冲突技能到：` 的行 | success |
| 成功 + 宿主提示 | emit 流中命中的 `definition.install.hints`（`HintScope::ProjectOnly` 的行，仅项目级安装出现） | success |
| 成功 + MCP 跳过 | 「需手工登记」：emit 流含前缀 `MCP 登记跳过：` 的行 | success |
| 失败 | 失败原因（`result` 的 Err） | `Notification::error` |

文案所需数据即 `AgentRunOutcome` 的两个新字段：构造时以能力名作主语、能力类型定措辞。

**挂窗口不随页面重建**：用 `window.push_notification(Notification…, cx)`（gpui-kit 通知挂在 window 的 `NotificationList` 上，不挂在页面实体上；页面重建只丢页面视图）。现有代码 `rescan_with_toast` 已走同一路径，机制核销不加新。堆叠由 `NotificationList` 自带。`on_click` 挂整条 toast（gpui-kit `Notification::on_click`），闭包捕获 `WeakEntity<Studio>` + `origin_page: PageId` + 目标项目 key（见 3.2）。

**手工登记命令到 MCP 页预览区的数据通路**：不新增存储。MCP 页预览区按当前口径调 `catalog::mcp_view(agent_ix, scope, user_root, project_root)`，`McpRegistration.manual`（`registry.rs` 生成，含完整可复制命令）即呈现在预览区（现有 `preview_block` / `command_row` 已渲染 `manual.register` / `manual.remove`）；两级口径各取各的 registration，天然「两级同口径」。toast 只负责「需手工登记」四个字，命令不进 toast。

**页内报告行移除**：技能/专家页删 `SkillsEvent::AppendReports` / `reports` 字段与渲染块，集成页删 `render_report` 区块与 `IntegrationState.report`；对应单元测试同步改写。保存/导入的既有 toast（`已保存技能`、`已导入`）不动。

## 4. 面包屑（附带改动）

`shell.rs::crumb_nodes` 中 `top_nav_label(current)` 命中时返回 `vec![CrumbNode::TopNav { label }]`（去掉首项 `CrumbNode::Overview`）。既有测试 `main_group_current_shows_page_name_only` 断言 `["概览", "Hooks"]`，按 spec 改为 `["Hooks"]` 同步更新；`switch_project_clears_views_and_resets_breadcrumb` 断言的是回概览后 `["概览"]`，不受影响。

## 5. 与既有约定和 lint 的对照

| 约定 / lint | 本设计的符合方式 |
|---|---|
| `.forge/docs/architecture.md`：依赖单向，界面直接复用领域内核不经过 MCP | 合并函数、扫描、视图全部在 forge-ui 直调 forge-agents crate 根公开面，不新增反向依赖；内核不改任何 forge-ui 可见语义以外的面 |
| `lints/README.md` `forge-ui-no-kernel-internal-path`：只走 crate 根 re-export | 所有内核引用经 `forge_agents::…` 根导出（`Scope`、`capabilities`、`views` 项已在根导出清单内）；`experts_page.rs` 现有 `forge_agents::expert_view` 直调本就是根路径，仍合规，本设计顺势收敛到 catalog 包装 |
| `lints/README.md` `forge-ui-page-no-cross-import`：页面互不 import，共用下沉 common/ | 三段开关、落点单选、项目下拉、路径列表、合并函数（catalog.rs 共享层）全部下沉 common/widgets 或 catalog；skills/experts/integration 三页互不 import |
| `crates/forge-ui/AGENTS.md`「读与写的线程」：写径进 `cx.spawn` + `background_spawn`，结果经 toast 回流 | 安装/卸载/删除级联沿用既有 `spawn_write` 骨架，toast 回流即本 spec 的目标形态；成功后只重扫受影响 kind |
| `crates/forge-ui/AGENTS.md`「元素可查询」 | 三段开关、下拉、toast 均为 gpui-kit 组件（已注册）或加 `.test_support()` 的自绘块；对话框走查断言锚齐备 |
| `docs/conventions/coding.md`：非必要不写注释；程序实现 > lint > 文字约定 | 层级分表靠 serde 结构与函数签名（`scope` 参数位）固化，不靠注释约定；新增类型仅必要文档注释 |
| 硬红线 6：外部命令传参数数组 | 不新增外部命令路径；claude 登记仍走内核既有 registry 装配 |
| spec「复用核销」 | `Scope` / `AssetEnv.scope` / `InstallRequest::system` / `capabilities::status` / `catalog::rescan` / `mcp_view` 的既有作用域位全部核销，未新增平行机制；项目清单复用壳 `ProjectRow`；toast 复用 gpui-kit `Notification`，不改 gpui-kit |
| spec 边界「不做可回看的安装记录」 | toast 即焚，无持久化；手工登记命令走 MCP 页现读 `mcp_registration`，不落库不落文件 |
| 最小必要 | 不为「将来多项目并列视图」预留任何抽象：ViewScope 只有三值、digests 项目表一键一项目、删除级联只扫已登记清单 |
