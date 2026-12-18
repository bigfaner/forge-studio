# forge-ui 应用壳与三页：架构设计

spec：`studio-shell-skills-experts`。只写设计结论与依据；引用为真实代码 `文件:行号`。

## 1. 页面注册表与应用壳 `Studio`

### 结论

- 注册表落在 `pages.rs`，一个静态数组，登记项与建页签名如下：

```rust
pub enum PageId { Skills, Experts, Integration }
pub struct PageMeta { id: PageId, display_name: &'static str, icon: &'static str, group: &'static str, order: u32 }
pub type PageBuilder = fn(&mut Window, &mut Context<Studio>) -> AnyView;
pub struct PageEntry { meta: PageMeta, build: PageBuilder }
pub static PAGES: &[PageEntry] = &[ /* 技能、专家团、Agent 集成 三条 */ ];
```

- 分组与排序是纯函数、可单测：`fn grouped_pages() -> Vec<(&'static str, Vec<&'static PageEntry>)>`，按 `(组序, order)` 排序（组序也是登记内字段表达，本 spec 全部页面同一组）。单测断言三条登记的顺序与分组输出，不触碰 UI。
- 建页函数签名内含 `&mut Context<Studio>`（spec.md:60 已钉死），因此**建页函数内部完成两件事**：`cx.new` 创建页实体、`cx.subscribe(&entity, Studio::handle_nav)` 订阅页事件，最后 `into_any_view()` 返回。这样跨页跳转不必让页引用壳：页实体 `EventEmitter<NavEvent>`，`NavEvent = Navigate(PageId, Selection)`；壳在订阅回调里处理。
- `Studio` 实体只持三样：
  - `current: PageId`
  - `collapsed: bool`（侧栏折叠态）
  - `pending: Option<Selection>` 与 `views: EnumMap<PageId, Option<AnyView>>`
- **跨页注入**：`Selection { kind: SelectionKind, name: String }`（`SelectionKind::{Skill, Expert}`，不含 Agent）。壳收到 `Navigate` 后置 `current` 与 `pending`；目标页若已建，经注册表旁的另一张静态跳转表消费，否则在首次建页后立即消费：

```rust
pub type SelectionApplier = fn(&AnyView, &Selection, &mut Window, &mut App) -> bool;
// PageEntry 增字段 apply: SelectionApplier；内部 downcast 到本页实体调 select()
```

  跳转表与注册表同文件同数组（一个登记 = meta + build + apply），壳仍零改动扩展。
- **建页后生命周期（规划「一次建页、整个会话保活，切页不销毁重建」未采纳）**：实际做法是**导航带选中项时销毁重建目标页**——壳收到 `Navigate` 后置 `pending_selection`，渲染时该选中项命中目标页则 `views.remove(&page)`（`shell.rs:141-151`），下次渲染经 `PageSeed { selection }` 建页并立即消费选中项；无选中项的切页复用已建页实体。取舍：经 `SelectionApplier` 向已建页注入需要壳 downcast 页实体并跨视图调 `select()`，与 `AnyView` 的不透明性冲突；重建使壳无需触碰页内部状态，代价是目标页的搜索词等页内输入态在带选中项导航时丢失（待办：若需保留，重建建页时以 `PageSeed` 回填或改回注入式）。徽标等磁盘事实的刷新不依赖重建，见 §2。

### 依据

- 注册表驱动、签名形状：spec.md:60（用户裁决，不重开）。
- `AnyView` 作主区分发：Spike 用法 `spikes/gpui-windows/src/main.rs:361-364`（match 返回 `into_any_element()`）。
- `AnyView` 无法被壳二次 downcast 订阅事件，故订阅必须在建页函数内完成——gpui 的 `cx.subscribe` 需要类型化 `Entity<T>`；建页函数恰好持有 `&mut Context<Studio>`，是唯一能同时建实体并订阅的位置。
- `Context<Studio>` 传入建页函数为 spec 钉死的签名（spec.md:60）。

## 2. 页实体结构与 catalog 刷新驱动

### 结论

每页一个实体，三段式：

```rust
struct SkillsPage {
    state: SkillsState,                    // 纯数据业务状态
    search: Entity<InputState>,            // 有状态叶子，页模块持有
    env: Arc<InstallEnv>,                  // 进程世界输入，组合根注入（§5）
}
#[derive(Clone, Default)]
struct SkillsState { query: String, selected: Option<String>, view: SkillView, preview_agent_ix: usize }
impl SkillsState {
    fn select(&self, name: &str) -> Self;          // 纯迁移
    fn set_query(&self, q: &str) -> Self;          // 纯迁移（过滤在 catalog）
    fn set_view(&self, v: SkillView) -> Self;      // 纯迁移
    fn set_preview_agent(&self, ix: usize) -> Self;
}
```

- `InputState` 由页实体创建（`InputState::new(window, cx)`，Spike `main.rs:137`），页在 `InputEvent::Change` 订阅里把值同步进 `state.query`（spec.md:49 裁决的同步方向）。集成页的 `Entity<TableState<InstallTable>>` 同理，delegate 直接读页状态行集（Spike `main.rs:411-437` 的 delegate 写法）。
- **预览目标 Agent 用下标存，不用 `Agent` 值比较**：`preview_agent_ix: usize` 索引 `AGENTS`，取定义走 `AGENTS[ix].definition()`。理由：lint 子规则 e 禁 `Agent::` 变体参与 `==`（`lints/rules/forge-agent-single-source.yml:42-58`），下标选择器天然不命中 d/e；分段控件按 `AGENTS` 遍历生成、显示 `identity.display_name`，无变体臂。
- 渲染层：页 layout（页头 + `resizable` 分栏）→ 区块 → `widgets.rs` 组件，每层只排布、数据经参数下传（spec.md:52）。
- **catalog 刷新驱动（规划 `CatalogSnapshot` 作 gpui `Global` + 各页 `observe_global` 广播未采纳）**：实际做法是**各页 render 时经 catalog 直读磁盘**——`catalog::skill_view / expert_view / mcp_view / hook_view`（`catalog.rs:18-40`）按当前 Agent 与正本名即时构建视图，无进程级快照、无跨页广播。取舍：省去 Global 状态与 observe 链，磁盘事实天然最新；代价是每次渲染重复 `metadata`/读盘，量级毫秒级（spec.md:81 已裁决 UI 线程同步重扫可接受）。安装动作完成后的视图更新由页自身在动作收尾时重新取视图达成，不依赖全局广播。
- 专家团页同构：`ExpertsState { query, selected, view: ExpertView(Markdown|Agent), preview_agent_ix }`，默认 Markdown 预览（spec.md:137）。
- 集成页状态：`IntegrationState { selected_agent_ix: usize, rows: Vec<InstallRow>, busy: Option<usize>, reports: Vec<ReportLine>, exe_available: Option<PathBuf>, exe_missing_reason: Option<String> }`。

### 依据

- 有状态叶子归属与事件同步方向：spec.md:49（用户裁决）。
- `InputState::new(window, cx)` 真实签名：`spikes/gpui-windows/src/main.rs:137-140`。
- `AsyncApp` 不实现 `AppContext`，异步回传更新实体走 `entity.update(cx, ..)`：`spikes/gpui-windows/README.md:92`。
- Global 广播：`gpui-kit/crates/component/src/lib.rs:103`；`cx.observe_global` 为 gpui 标准响应式通道，替代手工逐页通知。

## 3. `catalog` 模块

> 本节为规划稿；`CatalogSnapshot(Global)` / `rescan` / `set_global` 路线未采纳，实际刷新做法见 §2「catalog 刷新驱动」。`description / matches / skill_state / expert_state / locate` 等纯函数与 exe 定位口径仍按本节执行。

### 结论

```rust
pub enum InstallState { Installed { path: PathBuf }, Missing, Foreign { path: PathBuf } }
pub struct Entry { name: String, description: String, states: [InstallState; AGENTS.len()] }
pub struct CatalogSnapshot {
    skills: Vec<Entry>,
    experts: Vec<Entry>,
    // 外部自建按 Agent 维度并入 Entry？不行——外部条目不在清单里，
    // 故另持两组：foreign_skills: [Vec<String>; N], foreign_experts: [Vec<String>; N]
}
```

纯函数（全部可单测、临时目录）：

- `fn description(canonical: &str) -> &str`：frontmatter `description:` 提取，缺失返回空串（G2）。
- `fn matches(query: &str, name: &str, desc: &str) -> bool`：小写化子串，空查询恒真。
- `fn skill_state(skill_dir: &Path, name: &str, known: &HashSet<&str>) -> InstallState`：已装判据 `<skill_dir>/<name>/SKILL.md` metadata 为文件；子目录名不在 `SKILLS` 清单 → Foreign。
- `fn expert_state(agents_dir: &Path, name: &str, known: &HashSet<&str>)`：已装走 `is_expert_file_installed`（`probe.rs:13-19`）；外部判定按该 Agent 的 `install.expert_file` 形态（平铺 `<name>.<ext>` / 嵌套 `<name>/<nested_file>`，`render.rs:298-307`）反推名称，不在 `EXPERTS` 清单 → Foreign；不符合形态的杂项不计入。
- `fn locate(program: &str, base_dirs: &[PathBuf], path_entries: &[PathBuf], pathext: &[&str]) -> Option<PathBuf>`：**搜索输入全部经参数**（基目录序列、PATH 条目、PATHEXT），不读进程环境，单测注入替身序列。生产装配在 `main.rs`：基目录 = `current_exe().parent()` 找 `forge(.exe)`，找不到再按 PATH 条目找；Windows 的 PATHEXT shim 口径对齐 `forge-cli/src/resolve.rs:1-17` 的规则（forge-ui 不能依赖 forge-cli，故自实现这份纯函数，规则抄口径不抄代码——记录「为何不自建以外的方式」：forge-cli 不在 forge-ui 允许依赖集）。
- `claude` 解析同样经 `locate("claude", …)`，缺席为 `None`（内核语义见 `install/registry.rs:79-98`：缺席报错并给手工命令，不静默）。
- `fn rescan(home_root: &Path) -> CatalogSnapshot`：遍历 `AGENTS`，每个 Agent `definition().install.layout(Scope::User)`（`definition.rs:157-160`，`layout.rs:34-42`）取 `skill_dir`/`agents_dir` 落点，技能 6 条 + 专家约 16 条 × 3 Agent ≈ 70 次 `metadata`/`read_dir`——**UI 线程同步执行**（spec.md:81 已裁决毫秒级不引后台），重扫入口 `catalog::rescan` 拿 `&mut App` 直接算完 `set_global`。

### 依据

- 清单单源：`crates/forge-agents/src/assets.rs:7-35`（`SKILLS` 6 条、`EXPERTS` 16 条），门面 `crates/forge-agents/src/lib.rs:16`（`pub use assets::{EXPERTS, SKILLS, TENETS}`）。
- 落点读盘 API：`probe.rs:8-10`（`agents_dir(definition, scope, root)`）、`probe.rs:13-19`（`is_expert_file_installed`）；`Layout` 字段 `layout.rs:34-42`。
- 专家文件形态：`definition.rs:144-148`（`ExpertFileLayout { extension, nested_file }`）+ `render.rs:298-307`（`expert_file` 平铺/嵌套两分支）。
- 重扫量级裁决：spec.md:81「UI 线程同步重扫即可，不引入后台任务」。

## 4. 与安装内核的接缝

### 结论

- **后台任务**：集成页动作处理函数里：

```rust
let (tx, rx) = …  // 或直接持 Entity 弱句柄
cx.spawn(async move |cx| {
    let report = cx.background_executor().spawn(async move {
        let mut lines = Vec::new();
        let result = forge_agents::install::run(agent, &request, &mut |ok, line| lines.push((ok, line.to_owned())));
        (result, lines)
    }).await;
    cx.update(|cx| page.update(cx, |page, cx| page.finish_run(result, lines, cx)))  // finish_run 内重扫 + 解禁用
}).detach();
```

  `install::run` 是同步阻塞函数（`install/mod.rs:103-107`，内含 fs 与子进程），必须丢进 `background_executor().spawn`，不占 UI 线程；`emit` 闭包是同步 `&mut dyn FnMut`，在后台闭包里收集 `Vec<(bool, String)>`，回 UI 线程逐条呈现（G5「每条报告行与每个失败都呈现」）。
- **执行期间禁用**：页状态 `busy: Option<usize>`（Some 即某 Agent 在执行），按钮挂 `.disabled(busy.is_some())`（gpui_kit `Disableable`，`gpui-kit/crates/component/src/lib.rs:101`）；`finish_run` 置回 `None`。
- **`InstallRequest` 组装（用户裁决）**：不采用门面再导出、不扩白名单——原则是「业务 API 的签名不向调用方露出机制层类型」。`CommandRunner`/`SystemRunner` 等机制层类型（`forge-infra::ports`，`ports.rs:14-51`）收敛在 forge-agents 内部，forge-ui 代码里不出现 forge-infra 的任何类型。修法：forge-agents 新增生产构造函数：

```rust
// crates/forge-agents/src/install/mod.rs —— impl InstallRequest<'_>
pub fn system(
    scope: Scope,
    home_root: &Path,
    project_root: &Path,
    exe: &Path,
    claude: Option<&str>,
    now_utc: DateTime<Utc>,
    eager_tool_names: &'a [&'a str],
) -> Self {
    Self { scope, uninstall: false, home_root, project_root, exe,
           runner: &SystemRunner, claude, now_utc, eager_tool_names }
}
```

  生命周期按现有 `InstallRequest<'a>` 的引用形态落实；`impl` 方法 self 接收者豁免 lint 子规则 g（yml:196-199「首参为 self/&self 的方法不在约定面内」）。`run` 函数与 `runner` 字段保持现状可注入（`install/mod.rs:80、103-107`），forge-ui 的集成测试经结构体字面量注入替身 runner，不经构造函数。
- **forge-ui 侧的调用面**：只调 `InstallRequest::system(...)` + `install::run(...)` 两步；进程内装配 `SystemRunner` 由构造函数完成（`ports.rs:156-176`），界面与 CLI 的命令执行语义一致（同一 `claude mcp` 口径、Windows `CREATE_NO_WINDOW`，`ports.rs:159-160`）。此改动触碰 `crates/forge-agents/src/install/mod.rs`（新增一个生产构造函数），拆解时登记为 forge-agents 触点。
- **确认对话框**：gpui_kit `dialog` 模块（`gpui-kit/crates/component/src/lib.rs:47`），确认后才发起后台任务。

### 依据

- 进程内执行、按钮禁用、完成后重扫：spec.md:79、142-143（用户裁决）。
- claude 缺席不静默：`install/registry.rs:22-37、85-89`。
- eager 工具同源：spec.md:150（G6）+ `forge-mcp/src/tools/mod.rs:70`。

## 5. 真机取证需要预先留的缝

### 结论

所有「进程外世界」的输入在组合根一次性采集，打进不可变的 `InstallEnv`，经构造参数注入页实体；正式路径（main）无任何测试开关（AGENTS.md:36）：

```rust
// main.rs —— 唯一读真实环境的位置
struct InstallEnv {
    home_root: PathBuf,     // 真机 = std::env::var("USERPROFILE")/HOME
    project_root: PathBuf,  // 真机 = 当前目录
    path_entries: Vec<PathBuf>,
    pathext: Vec<String>,
}
// 集成测试（crates/forge-ui/tests/）：InstallEnv { home_root: tempdir, … pathext: [".exe",".cmd"] }
//   → 直接驱动 install 落盘编排函数（页状态迁移 + install::run 的进程内组装），断言临时目录落盘
```

- 需要的缝本就存在且够用：`InstallRequest.home_root/project_root` 是参数（`install/mod.rs:77-78`），临时目录即用户目录（G5 集成测试 AC，spec.md:146）；exe 与 PATH 搜索输入经 `locate` 参数（§3），测试注入替身序列不依赖本机环境（spec.md:80）。
- 真机取证（本机 Claude Code 装→看表→卸→看表）不需要新增缝：装/卸走同一 `InstallEnv`，只是 `home_root` 为真实 HOME。**唯一前置动作**：取证脚本记录 `~/.claude` 现状并经用户同意（AC 语义，spec.md:147），断言只针对 forge 正本条目（`SKILLS` 清单名 + `marker_for` 托管块标记 `render.rs:10`）。
- 集成页实体为 gpui 实体，测试不打 UI：把「组装 `InstallRequest` 并调 `install::run`」提成 `integration_page.rs` 内的自由函数 `fn perform(agent_ix, uninstall, env, exe, claude) -> (Result, Vec<ReportLine>)`（生产路径内部走 `InstallRequest::system`；测试路径按 `runner` 字段注入替身），UI 只是它的调用方——这同时满足「页业务状态可单测」与「替身只经构造参数注入」。

## 6. 模块与文件清单、依赖方向、公开面

```text
crates/forge-ui/src/
  main.rs             组合根：gpui_kit::application().with_assets().run + open_window（Spike main.rs:49-92 写法）；
                      采集 InstallEnv / exe / claude 并注入 Studio
  shell.rs            Studio 实体：current / collapsed / pending / views；侧栏(sidebar)、顶栏(breadcrumb)、
                      状态栏(status_bar) 渲染与 NavEvent 分发
  pages.rs            PageId / PageMeta / PageEntry / PAGES / Selection / NavEvent / grouped_pages（纯逻辑）
  catalog.rs          CatalogSnapshot(Global) / rescan / description / matches / skill_state / expert_state / locate
  widgets.rs          无状态组件：page_header / badge_row / segmented(tab) / mono_block / file_list(tag)
  skills_page.rs      SkillsPage + SkillsState 迁移 + 页 layout
  experts_page.rs     ExpertsPage + 同构
  integration_page.rs IntegrationPage + InstallRow 表格 + perform() 编排 + dialog 确认
```

forge-agents 触点（本 spec 新增，拆解时登记）：

```text
crates/forge-agents/src/install/mod.rs
  新增生产构造函数 InstallRequest::system(scope, home_root, project_root, exe, claude, now_utc,
  eager_tool_names) —— 内部装配 SystemRunner；run 与 runner 字段保持可注入供测试（§4 用户裁决）
```

- 依赖方向（forge-ui 内部）：`main → shell → pages / catalog`；`skills_page / experts_page / integration_page → widgets + catalog`；页与页零引用；`catalog → forge-agents（+ forge-mcp 仅 TOOL_NAMES）`；`main → catalog`。
- 外部依赖：`gpui-kit 0.13`（经 gpui_kit 全量 re-export，Spike `main.rs:14` 用法）、`chrono`（now_utc）、`tempfile` 仅 dev-dependencies（`lints/src/lib.rs:127-143` dev-only 名单）。
- **lints 登记**（`lints/src/lib.rs:67-103` `internal_allowed()`）：

```rust
("forge-ui", &["forge-agents", "forge-mcp"][..]),
```

  workspace `Cargo.toml` 加 `crates/forge-ui` 成员与 `gpui-kit` 依赖（spec.md:91）。gpui-kit 不在 `external_exclusive()` 受控名单（`lints/src/lib.rs:107-118`），无需改。
- **规则符合性**：forge-ui 全源码无 `.claude/.gemini/.codex` 字面量、无 `Agent::` 匹配臂/等值比较（子规则 d/e，`lints/rules/forge-agent-single-source.yml:29-58`）——路径一律走 `definition().install.layout(Scope::User)`，Agent 迭代一律 `AGENTS` + `identity.display_name`（`identity.display_name` 由本 spec 在 `definition.rs:26-30` 的 `Identity` 上新增，spec.md:93）；页事件枚举 `NavEvent`/`SelectionKind` 不含应用名变体，不触发子规则 a 的重定义禁令（`forge-agent-single-source-enum-redefine` 只拦 enum 名含 agent/host 且变体为应用名者，`NavEvent`/`PageId` 命名避开 `agent` 词根也安全）。
- 对外公开面：forge-ui 是纯叶子可执行 crate，无 `pub` API 被 workspace 消费；`pages.rs`/`catalog.rs` 的 pub 项只服务本 crate 内组装与 `tests/`。

## 模块/依赖图

```mermaid
flowchart LR
    subgraph workspace["workspace crates"]
        FA["forge-agents\n(SKILLS/EXPERTS/render/install/probe)"]
        FI["forge-infra\n(ports: CommandRunner/SystemRunner)"]
        FM["forge-mcp\n(tools::TOOL_NAMES)"]
    end
    subgraph forgeui["crates/forge-ui/src"]
        MAIN["main.rs\n组合根：InstallEnv/exe/claude"]
        SHELL["shell.rs\nStudio: current/collapsed/pending/views"]
        PAGES["pages.rs\nPAGES: meta+build+apply"]
        CAT["catalog.rs\nCatalogSnapshot(Global)/rescan/locate"]
        W["widgets.rs\n无状态组件"]
        SP["skills_page.rs"]
        EP["experts_page.rs"]
        IP["integration_page.rs"]
    end
    MAIN --> SHELL
    SHELL --> PAGES
    SHELL --> CAT
    PAGES --> CAT
    SP --> W
    SP --> CAT
    EP --> W
    EP --> CAT
    IP --> W
    IP --> CAT
    CAT --> FA
    CAT -.仅 TOOL_NAMES.-> FM
    IP -->|"InstallRequest::system + install::run"| FA
    FA --> FI
```

## 状态流转图

```mermaid
stateDiagram-v2
    [*] --> unbuilt: 页未建
    state "壳 Studio" as shell {
        [*] --> Skills: 启动默认页
        Skills --> Experts: NavEvent(Navigate)
        Experts --> Integration: NavEvent(Navigate)
        Integration --> Skills: 正本 ↗（带 Selection）
        Skills --> Skills: 折叠/展开（仅 collapsed 变）
    }
    state "Agent 集成页" as ip {
        [*] --> idle
        idle --> confirm: 安装/卸载点击
        confirm --> busy: 确认（按钮禁用，busy=Some）
        confirm --> idle: 取消
        busy --> refresh: 后台任务完成，报告行逐条呈现
        refresh --> idle: catalog rescan 后 set_global，各页 observe_global 刷新徽标
    }
    unbuilt --> alive: 建页函数（建实体 + 订阅 NavEvent，AnyView 入 views）
    note right of alive
        页已建、会话内保活
        切页不销毁重建
        pending Selection 由 apply 表消费
    end note
```

## 逐 Goal 设计落点对齐

| Goal | 设计落点 | AC 对应 |
|---|---|---|
| G1 应用骨架 | `shell.rs` Studio（§1）；`pages.rs` 注册表 + `grouped_pages` 纯函数单测；`NavEvent`/`apply` 跳转注入；侧栏只渲染 `PAGES` 三条 + 折叠；面包屑 = `PAGES` 查当前 `display_name`；状态栏遍历 `AGENTS` 读 `identity.display_name`；字体族只用 `Microsoft YaHei UI`（Spike README:28-31） | spec.md:113-121 全条 |
| G2 正本目录 | `catalog.rs`（§3）：清单读 `SKILLS`/`EXPERTS`；`description` 纯函数；`skill_state`/`expert_state` 读 `layout(Scope::User)` 落点；外部自建判定；显示名走 `display_name`，无变体匹配 | spec.md:123-127 |
| G3 技能页 | `skills_page.rs`（§2）：状态三段式、`matches` 过滤、`render_skill_files`（`render.rs:246`）Agent 渲染预览，`preview_agent_ix` 切目标；源文视图直接读 `SKILLS` 正本串 | spec.md:129-133 |
| G4 专家团页 | `experts_page.rs` 同构；`render_expert`（`render.rs:210`）；安装路径显示 `expert_file(def, agents_dir, name)`（`render.rs:298`） | spec.md:135-138 |
| G5 Agent 集成页 | `integration_page.rs`（§4+§5）：实况表、`dialog` 确认、`background_executor` 后台执行、`busy` 禁用、报告逐条、完成即 `rescan`、`locate("forge"/"claude")` 双查失败禁用安装、`正本 ↗` 走 NavEvent；`perform()` 自由函数供临时目录集成测试；真机取证缝 = `InstallEnv` 注入 | spec.md:140-148 |
| G5 新增 AC（用户裁决） | `InstallRequest::system` 生产构造函数（§4）：forge-agents 内装配 `SystemRunner`；forge-ui 只调 `system` + `run`，代码不出现 forge-infra 类型；`run`/`runner` 字段保持可注入供测试 | 新 AC：「界面经 forge_agents 提供的生产构造函数取得执行器与环境，forge-ui 的代码里不出现 forge-infra 的类型，业务 API 的签名不向调用方露出机制层类型（internal-api）」 |
| G6 质量门与边界 | `eager_tool_names = &TOOL_NAMES`（`forge-mcp/src/tools/mod.rs:70`）；lints 白名单 `("forge-ui", ["forge-agents","forge-mcp"])`；纯逻辑单测全走临时目录/参数注入；走查 release 截图（Spike README:39） | spec.md:150-153 |

## 需上报的裁决点（不在已定裁决内）

1. ~~forge-agents 门面一行再导出~~（已被用户裁决否决）：**不采用门面再导出、不扩白名单**，原则「业务 API 的签名不向调用方露出机制层类型」。定案修法见 §4——forge-agents 新增生产构造函数 `InstallRequest::system`（内部装配 `SystemRunner`，impl 方法豁免子规则 g），`run` 与 `runner` 字段保持可注入供测试；forge-ui 只调 `InstallRequest::system` + `run`，代码里不出现 `CommandRunner`/`SystemRunner`/forge-infra。触点 `crates/forge-agents/src/install/mod.rs` 已登记进 §6 模块清单。
2. 其余设计均在已定裁决内展开，无重开项。
