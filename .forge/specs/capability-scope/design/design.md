# 设计：能力作用域（capability-scope）

> 对应 spec：`.forge/specs/capability-scope/spec.md`。本文汇总三份专家产出，逐 Goal 对齐 AC，供拆解与实现使用。细节以各产出为准：
> - 架构与数据流：[design/architecture.md](design/architecture.md)
> - 界面使用方式与文案：[ui-usage.md](ui-usage.md)
> - 测试分层、覆盖与夹具：[test-strategy.md](test-strategy.md)

## 1. 总览

```mermaid
flowchart LR
  S["Studio 壳<br/>view_scope · project_key · projects"] -->|"PageSeed"| P["五页"]
  P -->|"ScopeEvent"| S
  P --> C["catalog.rs<br/>rescan×2 → merge_status"]
  P --> D["安装对话框<br/>InstallTargetPick"]
  D --> K["forge-agents<br/>install / uninstall（按 scope）"]
  K --> G["digests.rs<br/>用户级表 + projects 表"]
  K --> O["AgentRunOutcome"]
  O --> T["Notification toast<br/>挂窗口，整条 on_click"]
  T -->|"jump_for_toast"| S
```

依赖方向不变：forge-ui → forge-agents（只走 crate 根 re-export）→ forge-infra；不新增 crate，共用件下沉 `common/widgets/` 与 `catalog.rs`。

## 2. 已定的取舍

| 事项 | 结论 | 依据 |
|---|---|---|
| 查看口径的状态 | 壳级一份，经 `PageSeed` 下发，五页共享 | spec 方案；architecture §3.1 |
| 切换口径时当前页 | 整页重建：移除当前页视图，按新口径重挂 | 用户裁决；与「换页即重建」同一机制 |
| 徽标文案 | 项目级未装而用户级已装时显示「用户级」，灰点加描边，与段开关的字形区分 | 用户裁决；ui-usage §2 |
| 对话框默认落点 | 跟随当前徽标所示那一份 | 用户裁决；architecture §3.5 |
| 内核三处 | 修：摘要按层级分表、卸载只清本层级、详情视图按层级取径 | 用户裁决；architecture §3.4 |
| 手工登记命令 | 不进 toast，放 MCP 页条目预览区可复制 | 用户裁决；architecture §3.7 |
| 项目级摘要表的键 | 项目根路径字符串，`/` 分隔并转小写；不与壳的项目键关联 | architecture §3.4 |
| Goal 3 八条徽标 AC | 保留全走查 | test-strategy §1.2 |
| 结果通知 | 每个 Agent 一条 toast，移除页内报告行 | spec；ui-usage §5 |

## 3. 逐 Goal 设计

### Goal 1 五页查看口径

- `Studio` 新增 `view_scope: ViewScope`（`Effective` / `User` / `Project`，默认 `Effective`），与 `project_key` 同级。
- `PageSeed` 增 `view_scope`、`project_root`、`projects` 三个字段；页面 build 时读一次存入自身状态。
- 页头三段开关点选 → 页面 `emit(ScopeEvent::SetViewScope)` → `pages::mount()` 第三条订阅路由到 `Studio::set_view_scope`：写状态、移除当前页视图、按新口径重挂。
- 切换项目回落：`select_project_default` 内把 `view_scope` 置回 `Effective`，顶栏切换与启动默认两条路径一并覆盖。
- 界面：三段开关放页头右侧动作区最左；停在「生效」或「项目级」且已选中项目时，段下方以小字显示项目名；无项目时「项目级」禁用，悬停「先在项目列表选择项目」。

对应 AC：Goal 1 全部 8 条。来源：architecture §3.1，ui-usage §1。

### Goal 2 两级状态合并

```rust
pub enum MergedStatus { Level(EntryStatus), UserBadge }
pub enum MergeInput { Effective, UserLevel, ProjectLevel }
pub fn merge_status(input: MergeInput, user: EntryStatus, project: Option<EntryStatus>) -> MergedStatus
```

| 口径 | 项目级 | 结果 |
|---|---|---|
| 生效 | 已装 | 项目级状态 |
| 生效 | 未装或无项目根 | 用户级状态 |
| 用户级 | 任意 | 用户级状态 |
| 项目级 | 已装 | 项目级状态 |
| 项目级 | 未装、用户级已装 | `UserBadge` |
| 项目级 | 两级都未装 | `Missing` |

「已装」判定为状态不是 `Missing`；读失败的 `Unknown` 按已装对待。函数放 `catalog.rs`，纯输入输出，单元测试同文件。

对应 AC：Goal 2 全部 7 条。来源：architecture §3.3。

### Goal 3 四页徽标按口径显示

- 技能页、专家页：`rescan` 对用户根与项目根各扫一次，按条目名对齐后逐 Agent 调 `merge_status`。
- MCP 页、Hook 页：视图来自 `forge_agents::views`，对每个 Agent 构造两份视图，在页状态层合并；视图函数本身不知道另一层存在。
- 徽标：`Level` 走现有状态徽标；`UserBadge` 在 `tag.rs` 新增「用户级」徽标，悬停「当前项目未单独安装，使用用户级那一份」。

对应 AC：Goal 3 全部 8 条。来源：architecture §3.3，ui-usage §2。

### Goal 4 安装对话框选择落点与项目

- 状态模型 `InstallTargetPick { scope, project_key }`，技能页、专家页并入各自的安装对话框状态，Agent 集成页并入 `IntegrationState`。
- 默认落点：项目级视图 → 项目级；生效视图下徽标取自项目级 → 项目级；其余 → 用户级。`project_key` 默认当前项目。
- 项目下拉的数据源是 seed 里的 `Vec<ProjectRow>`，与顶栏同源，`path` 即项目根。
- 落点路径按已勾选 Agent、所选层级与根现算：`install.layout(scope)` 对应目录 `resolve(root)`。
- 三件共用部件下沉 `common/widgets/`：落点单选行、项目下拉、落点路径列表；`detail.rs` 的「安装到 Agent」与 `install_pick_row` 职责不变。
- 界面：标题 `将 {能力} 安装到项目 {项目名}，供 {Agent} 使用`，用户级为 `将 {能力} 安装到用户目录，供 {Agent} 在所有项目使用`，随选择实时更新；无项目时「项目级」禁用并提示。

对应 AC：Goal 4 全部 14 条。来源：architecture §3.5，ui-usage §3。

### Goal 5 按落点安装与卸载

- 安装与卸载经既有 `InstallRequest::system(scope, …)` 与 `AssetEnv { scope, home_root, project_root }`，内核签名不变。
- 卸载作用于当前视图显示的那一份；两级都装时生效视图的确认框在说明段之后、落点列表之前插入「卸载后，该项目将改用用户级那一份」。
- 落盘结果由集成测试断言：项目级安装写所选项目目录、不写用户根；项目级卸载后用户级落点保留。

对应 AC：Goal 5 全部 10 条。来源：architecture §3.4、§3.5，ui-usage §4，test-strategy §2。

### Goal 6 安装与卸载结果经 toast 通知

- 写径回流处逐 Agent 产出 `AgentRunOutcome { agent_ix, result, lines }`，每个 Agent 恰构造一条 toast。
- 文案以能力名作主语，落点直接说「项目 {项目名}」或「用户目录」，以 ui-usage.md §5 文案表为准：成功 `{能力} 已装到项目 {项目名}，供 {Agent} 使用` 或 `{能力} 已装到用户目录，供 {Agent} 在所有项目使用`；卸载只陈述移除了哪一份，即 `{能力} 已从项目 {项目名} 移除` 或 `{能力} 已从用户目录移除`。备份说明取 emit 流里以「已备份冲突技能到：」开头的行；宿主提示取 `install.hints` 的项目级条目；MCP 登记被跳过时 emit 流含「MCP 登记跳过：」，toast 加「MCP 需手工登记」。Agent 集成页整套安装时主语为「全部技能与专家」。
- toast 经 `window.push_notification` 挂在窗口的通知列表上，不挂页面实体，页面重建不丢；堆叠由通知列表自带，自动隐藏 5 秒。
- 技能页、专家页移除 `AppendReports` 与 `reports` 字段及渲染块；Agent 集成页移除 `render_report` 与 `IntegrationState.report`。保存、导入的既有 toast 不动。

对应 AC：Goal 6 全部 13 条。来源：architecture §3.7，ui-usage §5。

### Goal 7 从 toast 跳到目标项目

- 新入口 `Studio::jump_for_toast(project_key, page)`：写项目、口径置 `Project`、当前页置 `page`，清视图与导航栈，重读壳计数；不经 `switch_project`，不回概览，不重读项目清单。既有 `switch_project` 测试路径不受影响。
- 页面 build 时捕获 `WeakEntity<Studio>` 与自己的 `PageId`，随安装后台任务进入 `Notification::on_click`。
- 落点为项目级且所选项目不是当前项目时，toast 文本末尾加「，点击切换到该项目」，整条可点，悬停高亮、指针变手型；其余情形不挂点击。

对应 AC：Goal 7 全部 5 条。来源：architecture §3.2，ui-usage §5。

### Goal 8 删除自定义条目的级联

- `catalog::scan_delete_targets(kind, name, forge_home, user_root, projects) -> DeleteScan`：首组为用户级，其后每个项目一组，各组带计数；单项目探测失败记入 `failures`，继续其余。
- 确认后按 `DeleteTarget` 逐项卸载，`AssetEnv` 指向对应层级与项目根；任一项失败则继续其余项，只要失败非空就不删正本，失败落点回填对话框。
- 界面：按「用户级 / 项目名」分组，组头带计数；扫描失败的组内显示灰字「扫描失败：{原因}」；卸载失败的行加琥珀标记并在行尾显示原因；对话框不关闭，重新删除即重试。

对应 AC：Goal 8 全部 7 条。来源：architecture §3.6，ui-usage §6。

### Goal 9 内核按层级处理

- `EntryDigests` 增 `projects: BTreeMap<String, ProjectDigests>`；用户级留在原 `agents` 字段，旧文件无 `projects` 时按空表读，零迁移。
- 私有函数 `recorded_digest`、`record_agent_digest`、`clear_agent_digest` 增 `scope` 参数，项目级再带项目键；键由 `capabilities/mod.rs` 新增的 `project_digest_key(root)` 从项目根得到。`capabilities::status`、`install_custom_*`、`uninstall_custom_*` 公开签名不变。
- 卸载只清 `env.scope` 所指的那一格；项目级清完为空时连该项目的表一并移除。
- `skill_view`、`expert_view` 签名改为 `(definition, scope, scope_root, name, canonical)`，内部用 `install.layout(scope)`；调用方为 `catalog.rs` 包装、`experts_page.rs` 一处直调改走包装、`skills_page.rs` 两处、`forge-agents/tests/views.rs` 七处。

对应 AC：Goal 9 全部 6 条。来源：architecture §3.4。

### Goal 10 手工登记命令的呈现

- 不新增存储。MCP 页预览区按当前口径调 `catalog::mcp_view(agent_ix, scope, user_root, project_root)`，`McpRegistration.manual` 里的命令由现有预览块渲染，可复制；两级各取各的登记形态。
- toast 只写「需手工登记」。

对应 AC：Goal 10 全部 3 条。来源：architecture §3.7，ui-usage §5。

### Goal 11 面包屑

- `crumb_nodes` 在主导航页命中时只返回 `TopNav` 节点，去掉首项 `Overview`。
- 既有测试 `main_group_current_shows_page_name_only` 的期望由 `["概览", "Hooks"]` 改为 `["Hooks"]`；`switch_project_clears_views_and_resets_breadcrumb` 断言的是回概览后的 `["概览"]`，不受影响。

对应 AC：Goal 11 全部 2 条。来源：architecture §4，ui-usage §7。

### Goal 12 设计文档同步

按 ui-usage §8 的八条增量清单修改 `ui-design.md`：§4.13、§4.14 补查看口径、徽标、安装对话框、卸载、toast 与跳转、删除级联；§4.15、§4.16 补查看口径，§4.16 另补手工登记命令预览；Agent 集成页一节补确认框与 toast；§5 新增作用域徽标小节；§2.3 与裁决 11 各补一句。

对应 AC：Goal 12 全部 7 条。来源：ui-usage §8。

## 4. 验证

| 层 | 覆盖 | 载体 |
|---|---|---|
| 单元 | Goal 2 七条；Goal 1 的跨页一致与切项目回落；Goal 11 两条 | `catalog.rs` 新增 `merge_tests`；`shell.rs` 既有测试模块 |
| 集成 | Goal 5 落盘两条；Goal 8 落盘三条；Goal 9 六条 | `forge-agents/tests/` 增补；`crates/forge-ui/tests/` 新增删除级联文件 |
| 走查 | Goal 1、3、4、5、6、7、8、10 的界面 AC，约 50 条收进约 12 个场景 | `tests/visual/scenarios/` 既有六个场景更新，新增口径、徽标、对话框、toast 与跳转、删除级联场景 |
| 文档 | Goal 12 七条 | 结算时逐条对照 `ui-design.md` |

- 夹具只经生产写径预置，先装用户级再装项目级；伪造项目在临时根内，经 service 插入项目清单后重载界面。
- 替身只有一处缝：`claude` 命令经注入的 `CommandRunner`，三档（成功、失败、跳过）；备份与文件落盘不走替身。
- 断言锚：toast 等到在场再断文案；口径、当前页、当前项目读壳状态；路径与徽标用文本断言；不比对像素。

来源：test-strategy §1–§8。

## 5. 待验证

- gpui-kit 的 toast 在鼠标悬停时是否暂停倒计时；方案不依赖暂停。
- 走查中悬停提示能否稳定进入元素树；不能则改读状态探针并在结算注明。
