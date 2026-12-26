# 缺陷清偿批次 6：2 栏空间瘦身、共享 Bug 卡片行、跨页行为一贯、能力页写径回归与内核清偿

## 用户旅程

```mermaid
flowchart LR
  U(("开发者")) --> S["2栏最大法则: 默认 1280×840 · 48px 图标侧栏 · 顶栏双图标零竖条收起左右栏"]
  S --> P["项目页诚实一贯: 精简概览 · 4 处共用 bug_row · 台账默认全部+Top5展收 · DAG横滚 · 泳道满宽"]
  S --> C["能力页稳健: 删除导入必刷新 · 非法/重名当场改名 · 编辑器不串写 · Toast 避状态栏"]
  S --> K["内核与工程: Markdown 专家托管标记 · 两级内置探测 · 导入 .staging · 跨平台测试与 vendor 清理"]
```

**根本需求界定**：作为 `studio-v5-ui-overhaul` **Wave 2a（壳层瘦身、零竖条导航与工程清偿）**，落地「2 栏最大法则」解放中心画布，精简概览页（移除内嵌「进行中」卡与工人右栏，清零 `config.rs` 直接 `std::fs` 调用以为同波后续 `forge-ui-layering-read-paths` 铺平道路），抽取共享 `common/widgets/bug_row.rs` 一次性统一全应用 4 处 Bug 列表与 Bug 台账，消除诱饵按钮与跨页分裂，并修复能力页写径回归、多文件编辑器串写与 `forge-agents` 托管标记漏洞。

**意图**：`fix` + `refactor`。所有条目均经 `HEAD (38556e6)` 源码核实；提交后逐条回填台账。

**同波与跨 Wave 边界（零倒置、零重复）**：

- **Wave 2 内部顺序**：**先执行本 Spec（`bug-paydown-6`），再执行 `forge-ui-layering-read-paths`**（本批精简概览右栏时一并清零 `pages/project/config.rs` 的 `std::fs` 读盘，使后者新增的 `std::fs` 位置门禁零冲突落地）。
- `2fa3bb8b` 与 `visual_walkthrough.rs` `robocopy.exe` 跨平台桩已前移至 **Wave 1**（`bug-paydown-5`）。
- 弹窗返回栈 `dialog_stack.rs`（`←` 返回）、`CommitDetail.message` + `commit_cache` 富悬浮、概览右栏 `Worktree` 实时读面卡片、`resolve_bug` 流转弹窗与左树搜索归 **Wave 3**（`studio-project-v5-alignment`）。
- `⌘B` / `⌘⇧B` 键盘快捷键与全局分层 `Esc` 绑定归 **Wave 5**（`studio-keyboard-ergonomics`）；本批交付顶栏 `PanelLeft` / `PanelRight` 图标点击切换与 `Studio` 跨页折叠状态。
- 概览页已按裁决移除内嵌「进行中」卡与 `worker_inspector` 右栏，原 `4fda0a0f` 中概览进行中部分随之消账（仅保留 `spec_detail/bugs.rs` 等存留视图去裸 UUID）。

## 方案

### 1. 2 栏最大法则、精简概览与零竖条左右抽屉

- 默认窗口提至 `1280×840`；全局侧栏默认收起为 `48px` 窄图标栏（每个图标带 `Tooltip`，两位数徽标不裁切 `bbf1e326`）。
- **精简概览页**：移除内嵌的 4 分段「进行中」卡、`worker_inspector` 右栏及第 5 格 KPI 悬空滚动回调；右栏移除与 Agent 域重复的项目专家/技能/MCP/Hook 四卡（同步清零 `config.rs` 全部 `std::fs` 直读与每帧 `is_dir()`），保留 `.forge/` 6 项产物目录与项目根目录（`Worktree` 实时卡片由 Wave 3 接入），修复 `overview.rs` `union_width` 断点误算入 168px 侧栏的缺陷；已完成规格默认折叠为可展开的「`▸ 已完成 N 个规格`」行。
- **零竖条左右收起**：`Studio` 维护 `left_tree_collapsed` 与 `right_drawer_collapsed` 状态，经顶栏固定双图标（`PanelLeft` / `PanelRight`，右栏图标仅在概览与规格详情页显示）一键收起/展开，收起后 `0px` 零竖条并跨页记忆状态。
- 修复 `roadmap_xray.rs` 4 列 `.min_w(px(190.)).flex_1().min_w_0()` 自抵消并补横向滚动。

### 2. 共享 `bug_row.rs` 与项目页行为一贯（DAG / 泳道 / 台账 / 面包屑）

- **新建 `crates/forge-ui/src/common/widgets/bug_row.rs`**：接收中立视图 `BugRowView<'a>`（不依赖具体页面或内核仓储路径，在 `common/widgets/mod.rs` 仅做 `mod` + `pub use` re-export），统一渲染全应用 4 处 Bug 列表行（概览待修复 Bug、里程碑关联 Bug、规格关联 Bug、Bug 台账）：
  - 首行：摘要 + 复发 Bug 可点琥珀 **`复发`** 胶囊（悬浮 `Tooltip::element` 展示前序 Bug 短 ID/状态/分支/摘要，点击直达前序 Bug 详情而不触发行点击）；
  - 次行：`Bug {short}` · 分支 · 可点 `commit_pill` · 时间/报告人（**不展示首发任务**）；
  - 右侧：纯等宽 `error_type` + 状态胶囊（修复里程碑关联 Bug 行不可点、裸 UUID 与英文状态原文缺陷）。
- **Bug 台账收口**：消除 `LedgerPage` 每帧 `cx.new` 新建 3 个图表 Entity 泄漏；主列表由 7 列 `DataTable` 切换为共享 `bug_row` 双行卡片列表 + 现有 `pager_bar_with` 分页条；**默认进页筛选态改为 `全部`**（点「清除筛选」回到 `全部`；从概览点击「待修复 Bug」KPI 跳入时预选 `待修复`；筛选无匹配且项目有缺陷时显「当前筛选无匹配」与「清除筛选」）；错误类型分布改为 **Top 5 + 双向展开/收起**（`▸ 展开其余 N 类（M 条）` / `▾ 收起`），点击复发环「首次登记」取消仅看复发筛选；补主区纵向滚动、去硬编码色值 `0x93_c5_fd`、补 `chart_card` 边框色。
- **DAG 与泳道**：`sd-view-dag` 通过 `overflow_x_scrollbar()` 提供底部主题横向滚动条（宽层居中、共箭头、不裁切），联动 KPI 筛选（`toggle_kpi` 同步 `sync_dag`）；泳道四列（`待办 / 进行中 / 阻塞 / 中断 / 已完成`，将 `interrupted` 归入「阻塞 / 中断」列）按比例 flex 铺满容器全宽不留右侧空白，窄屏支持横滚。
- **诚实交互与导航同步**：砍掉 Bug 台账「登记第一笔」、概览假「创建第一个规格」/「去路线图挑一个规格」、路线图弹窗跳回本页「进入详情」诱饵按钮；移除只读行的假 hover，保留里程碑/规格双列连线左列 AC 卡片点击聚焦锁定（Pin）及右列 Spec 卡片点击下钻；规格详情页头状态胶囊开放全合法边流转（移除仅限验收的两颗独立按钮）；AC 证据点任务胶囊打开任务详情弹窗；`SpecDetailPage` 响应 `seed.selection`；面包屑首项统一为「`项目`」并按真实归属链构造；全导航同步左树选中高亮（含概览/台账行 `list_active` 底色），`Studio::invalidate` 与 `jump_for_toast` 同步刷左树，修 `subscriptions` 泄漏与空项目弹层引导。

### 3. 能力页写径回归、多文件编辑器与内核清偿

- `theme.notification.margins.bottom = px(36.)` 避让 24px 状态栏（终结 `650b0d34`）；启用/禁用结果文案单源入 `labels.rs`（`2f448526`）。
- `confirm_delete` 与 `run_import` 完成后调 `reload_scan(cx)`（`d3a0df9a`），导入后自动选中并滚入视口；导入遇非法名称或重名均提供当场改名输入（内核 `ImportRequest` 新增 `target_name: Option<String>` 覆盖）；删除/导入取消清空待定态（`27f91cf4`）；删除失败组按 `project_key` 匹配、ElementId 按索引防碰撞（`617bc206` / `b30a97cf`）。
- 修复编辑自定义专家读失败静默进空草稿（`6c4b2020`）；修复技能多文件切换/新建/改名不刷 `source_area` 串写、`commit_new_file` 重名假成功、既有条目名称框未禁用、专家 `BeginEdit` 不切回源文及重复 `ElementId` / 嵌套滚动条；消除技能/专家渲染每帧同步读盘、`hooks_page` 启动同步扫 `PATH`、`import_dialog` 按键同步读盘；`hooks_page` 两级入口按 `(event_name, matcher)` 键配对。
- `forge-agents`：`render_expert` Markdown 分支追加 `<!-- forge-studio:expert -->` 托管标记；`catalog::builtin_entries` 按真实 `Scope` 解析落点；导入 staging 与覆盖备份迁 `cap_root/.staging`（`63246335`）；`import::commit` 补名称字符集校验；`record_rendered` 传真实作用域；`install_skill(Custom)` 保留用户自建文件；`on_disk_digest` 对无 `SKILL.md` 空目录判 `Missing`；`capabilities::delete` 清 `manifest.sources`；根 re-export `SourceShape` 与命名校验函数（`348680c4`）。
- 工程清偿：`forge-project` 剥离 `gpui-kit` dev 依赖（`c9a2eb6e`）；清 `vendor/` 残件与多余 `Cargo.lock`（`5b06c922`）；概览挂载不重复读树（`4f0cffd1`）；`shell.rs`/`studio_read.rs` 解除对 `tree_source` 直接依赖（`dcda1b17`）；补 `FORGE-PATCHES.md`（`320a1da6`）、路径分隔符 lint `.rsplit`（`0ae5bb5e`）、`lints/README.md` `--skip-snapshot-tests`（`7f1ddb67`）、超清单回填约定（`ae4407f7`）与 `943157c2` ADR；余下 3 处跨平台测试去 Windows 硬编码。

## 改动范围

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-ui/src/common/widgets/bug_row.rs`（新）、`common/widgets/mod.rs` | 新建/改 | 中立 `BugRowView` 双行卡片组件（摘要+`复发`悬浮胶囊+分支+`commit_pill`+错误类型+状态胶囊），4 处 Bug 列表单源复用 |
| `crates/forge-ui/src/lib.rs`、`shell.rs`、`theme.rs`、`common/labels.rs`、`common/wire.rs`、`common/charts.rs` | 改 | 默认窗 `1280×840`；48px 图标侧栏配 tooltip 与徽标防裁切；顶栏 `PanelLeft`/`PanelRight` 零竖条折叠状态；Toast 下边距 36px；真实归属链面包屑；左树全行选中高亮与刷新同步；图表去裸 hex |
| `crates/forge-ui/src/pages/project/{overview,overview_data,config,ledger,ledger_filter,milestone,roadmap_xray,spec_detail,detail_data}.rs`、`spec_detail/{page_head,dialogs,bugs,evidence,views/aclink,views/dag,views/swimlane}.rs`（及下线 `worker_inspector.rs` 概览挂载） | 改 | 精简概览（去内嵌进行中与工人右栏、清零 `config.rs` `std::fs`、已完成规格折叠）；4 页接入 `bug_row`；Ledger 去每帧 Entity 泄漏、默认「全部」+ KPI 跳入预选「待修复」、Top-5 双向展收、补纵滚；DAG 横滚+KPI 联动；泳道比例满宽+`interrupted` 归列；规格页头全边流转；里程碑 Spec/Bug 点击下钻；砍诱饵按钮 |
| `crates/forge-ui/src/skills_page.rs`、`experts_page.rs`、`hooks_page.rs`、`catalog.rs`、`integration_page.rs`、`common/widgets/import_dialog.rs` | 改 | 删除/导入后 `reload_scan` 与取消清态；失败组 key 匹配与索引 id；非法/重名当场改名；多文件编辑器防串写与重复 id 修复；去渲染/按键/启动期同步读盘；Hook `(event_name, matcher)` 配对；`builtin_entries` 按真实 `Scope` |
| `crates/forge-agents/src/{render,lib}.rs`、`capabilities/{mod,import,naming}.rs`、`install/{mod,expert,skill}.rs` | 改 | Markdown 专家托管标记；`ImportRequest.target_name`；`.staging` 隔离；`import::commit` 校验；`record_rendered` 传作用域；`install_skill(Custom)` 保用户文件；`on_disk_digest` 空目录修正；`delete` 清 `sources`；根 re-export `SourceShape` 与校验函数 |
| `crates/forge-project/Cargo.toml`、`crates/forge-project/tests/commit_reader.rs`、`crates/forge-ui/tests/`、`crates/forge-agents/tests/import_store.rs` | 改 | 迁 diff 兼容测试剥离 `forge-project` `gpui-kit` dev 依赖；修复 `doc_dialog.rs`/`integration_page.rs`/`import_dialog.rs` Windows 硬编码与 `d8f61702`/`3abdbb83`/`cda68bdb`/`ea0bf9ac` |
| `vendor/`、`lints/`、`.forge/adr/`、`docs/conventions/git.md`、`.forge/issues/subagent-mcp-tool-allowlist.md` | 改 | 清理 `vendor` 残件与 `FORGE-PATCHES.md`；路径分隔符 lint 补 `.rsplit` 与 `lints/README.md`；补 `943157c2` ADR、`ae4407f7` 文档与 `bc3cc487` 核查 |

## tiers 交付档位

- `ui`：2 栏空间瘦身与顶栏双图标零竖条折叠、精简概览、共享 `bug_row` 与台账收口、DAG 横滚与泳道满宽、跨页一致性、能力页写径与编辑器修复。
- `internal-api`：`forge-agents` 托管标记、`ImportRequest.target_name`、两级内置探测、`.staging` 与摘要/删除修复、渲染去同步读盘、Hook 键值配对。
- `chore`：走查竞争与跨平台测试适配、`bc3cc487` 复现核查、vendor 清理、依赖去耦、lint 补强。
- `docs`：ADR 补记、`FORGE-PATCHES`、`lints/README` 与流程约定。

## Goals 与 AC

### Goal 1 走查场景侧收尾与跨平台测试

- 修复 `a0b8a8eb`、`d8f61702`、`3abdbb83`：全量批跑下项目级重挂收敛、`experts.rs` 切启用前清旧 toast、`xray.rs` 重开弹窗 `settle_stable` 均稳定全绿。〔chore〕
- 修复 `cda68bdb` 与 `ea0bf9ac`：`import-hidden-windows` 标为 Windows 专有 `ignored: true` 并写明取舍；测试源文件里的判据编号引用式注释清零。〔chore〕
- 核查 `bc3cc487`（实跑派发复现或按台账流程结案写明原因）并修正 `.forge/issues/subagent-mcp-tool-allowlist.md` 过时路径。〔chore〕
- `doc_dialog.rs`、`integration_page.rs`、`import_dialog.rs` 3 处硬编码 Windows 工具/路径的测试完成跨平台适配，macOS/Linux 可编译通过。〔chore〕

### Goal 2 能力页写径回归、多文件编辑器与反馈

- 修复 `650b0d34` 残余尾项（设 `theme.notification.margins.bottom = px(36.)` 避让 24px 状态栏，以相对拓扑断言验证）与 `2f448526`（启用/禁用结果文案单源入 `common/labels.rs`）。〔ui〕
- 修复 `d3a0df9a`、`27f91cf4`、`617bc206`、`b30a97cf`：`confirm_delete` 与 `run_import` 完成后调 `reload_scan(cx)`（导入新项自动选中滚入视口），取消或关闭弹窗清空待定态，删除失败组按 `project_key` 匹配且失败行 `ElementId` 按索引构造防碰撞，自定义条目按名称稳定排序。〔ui〕
- 导入对话框遇非法名称或重名均提供当场改名输入，内核 `ImportRequest` 支持 `target_name` 覆盖，不再放行非法名破损资产落盘。〔internal-api〕
- 修复 `6c4b2020` 及编辑器串写缺陷：编辑自定义专家正本读失败弹错不进空草稿；技能多文件切换/新建/改名同步刷新 `source_area`；`commit_new_file` 清空输入且重名不发假成功 toast；编辑既有条目禁用名称框；专家 `BeginEdit` 重置至源文页签并消除重复 `ElementId` 与嵌套滚动条。〔ui〕
- 消除技能/专家渲染路径每帧同步读盘（读失败显错误态不伪造 `SKILL.md`）、`hooks_page` 启动期同步扫 `PATH` 与 `import_dialog` 按键同步读盘；新建名称/路径校验改调内核公开出口；两级 Hook 入口按 `(event_name, matcher)` 键配对。〔internal-api〕

### Goal 3 2 栏空间瘦身、共享 Bug 行与项目页一致性

- 落实 2 栏最大法则与顶栏双图标零竖条收起：默认窗口 `1280×840`；全局侧栏默认收为 `48px` 图标栏（配 `Tooltip`，修复 `bbf1e326` 两位数徽标裁切）；左项目导航与右信息栏（概览项目信息、规格详情右栏）经顶栏 `PanelLeft` / `PanelRight` 按钮一键收起为 `0px` 零竖条并跨页记忆状态；修复 `roadmap_xray.rs` 4 列最小宽自抵消并支持横向滚动。〔ui〕
- 精简概览页：移除内嵌「进行中」卡、`worker_inspector` 右栏及第 5 格 KPI 悬空滚动回调；右栏移除项目技能/专家/MCP/Hook 四卡并清零 `config.rs` 全部 `std::fs` 直读与每帧 `is_dir()`，保留 `.forge/` 6 项产物目录与项目根目录，修 `union_width` 断点；已完成规格默认折叠为可展开计数行；修未选里程碑假标题、`Accept`/`Reject` 后漏刷规格进度与未知状态胶囊。〔ui〕
- 新建 `common/widgets/bug_row.rs` 统一概览、里程碑、规格详情与 Bug 台账 4 处 Bug 列表行：首行摘要 + 可点琥珀「`复发`」胶囊（悬浮展示前序短 ID/状态/分支/摘要，点击跳前序 Bug），次行 `Bug {short}` · 分支 · 可点 `commit_pill` · 时间/报告人（不展示首发任务，消除 `spec_detail` 与 `milestone` 裸 UUID 及英文状态词）。〔ui〕
- 收口 `LedgerPage`：消除每帧新建 3 个图表 `Entity` 泄漏，主列表改用共享 `bug_row` + 分页条；默认进页筛选 `全部`（从概览「待修复 Bug」KPI 跳入时预选 `待修复`，点「清除筛选」回 `全部`，无匹配且有历史缺陷显「当前筛选无匹配」）；错误类型分布改 Top 5 + 双向展开/收起，点击「首次登记」取消复发筛选；补主区纵滚、修筛选条裁切与图表裸 hex / 漏边框色。〔ui〕
- 修复 `6f9055a1` 与 `25840372`：任务 DAG 居中共箭头、通过 `overflow_x_scrollbar()` 提供底部主题横向滚动条并联动 KPI 筛选；任务泳道四列（`待办 / 进行中 / 阻塞 / 中断 / 已完成`，`interrupted` 归入第 3 列）按比例铺满全宽不留右侧空白，窄屏横滚。〔ui〕
- 跨页动作与导航一贯：砍掉台账/概览/透视弹窗 3 处诱饵按钮与只读行假 hover（保留双列连线左列 AC 点击 Pin 聚焦与里程碑右列 Spec 点击下钻）；规格详情页头状态胶囊开放全合法边流转；AC 证据点任务胶囊进任务详情弹窗；`SpecDetailPage` 响应 `seed.selection` 并补主题滚动条；面包屑首项统一为「`项目`」按真实归属链构造；去左树子级灰竖线（`e687a9b4`），全导航同步左树 `list_active` 选中高亮，`Studio::invalidate`/`jump_for_toast` 刷左树，修 `subscriptions` 泄漏、空项目弹层引导与 `studio_read` `forge_root` 透传；修复 `7c9c1665`、`cd5d0838`、`741c2d82`、`133b3e28`、`a931d733`（Diff 失败态、`CommitPhase` 注释、零克隆与提交详情装配收敛）。〔ui〕

### Goal 4 内核、vendor、依赖与 lint

- 修复 `forge-agents` 自定义专家 Markdown 托管标记缺失：`render_expert` Markdown 分支统一追加 `<!-- forge-studio:expert -->`，安装→更新→卸载全链路生效并补单测。〔internal-api〕
- 修复 `catalog::builtin_entries` 忽略 `scope` 参数，内置技能与专家按真实 `Scope` 解析落点布局。〔internal-api〕
- 修复 `63246335` 与导入/安装内核缺陷：`.import-tmp-*` 与 `.import-backup-*` 迁至 `cap_root/.staging`；`import::commit` 补名称校验；`record_rendered` 传真实作用域与 `project_root`；`install_skill(Custom)` 保留用户自建文件；`on_disk_digest` 对无 `SKILL.md` 空目录判 `Missing`；`capabilities::delete` 清 `manifest.sources`。〔internal-api〕
- 修复 `348680c4`：`forge-agents` 根 re-export `SourceShape` 与命名校验函数，`catalog.rs` 只走根路径。〔internal-api〕
- 修复 `943157c2` 与 `ae4407f7`：清理 `import_public.rs` 过时注释并在 `.forge/adr/` 补记裁决；超清单回填 `scope` 约定落 `docs/conventions/git.md`。〔docs〕
- 修复 `c9a2eb6e`、`5b06c922`、`4f0cffd1`、`dcda1b17`、`320a1da6`、`0ae5bb5e`、`7f1ddb67`：剥离 `forge-project` `gpui-kit` dev 依赖；清理 `vendor/` 残件与多余 `Cargo.lock`；概览挂载不重复读树；`shell.rs`/`studio_read.rs` 解除对 `tree_source` 直接依赖；补 `FORGE-PATCHES.md`、路径分隔符 lint `.rsplit` 与 `lints/README.md` `--skip-snapshot-tests`。〔chore〕

## 设计引用

流程与交互口径见 `docs/design/flow-and-interaction.md`；页面布局以 `.forge/specs/forge-studio/design/ui-design.md` 为正本。
