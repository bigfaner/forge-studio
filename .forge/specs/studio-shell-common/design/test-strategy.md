# 测试策略：Studio 壳与公共组件（studio-shell-common）

档位映射：function → 单元；internal-api → 集成；ui → e2e 走查；chore → 不设测试层，以质量门验证（见 §7）。走查基建：`crates/forge-ui/tests/visual_walkthrough.rs` + `tests/visual/{harness.rs, scenarios.rs}`；取证档位 `--release`、日常开发 `--profile walkthrough`，禁 debug（入口守卫已内置 panic）。

## 1. 按 AC 档位的验证方式表

| AC（前 20 字） | 档位 | 验证层 | 具体断言 |
|---|---|---|---|
| 注册 Studio 主题替换现有… | ui | e2e 走查 | 场景 `shell-theme-*`：逐组件截图 + ProbePixel 取样点取色（Button×5 / Tag×4 / Input / Dialog / TabBar / Pagination / Tooltip 共 13 张）；结构守卫：grep 断言页面模块无裸 hex（`rgb(0x…)` 只出现在 theme.rs），CI 快层跑 |
| 主题注册后逐组件截图核对… | ui | e2e 走查 | 同上 13 张截图对照原型取色；可红：改任一令牌即 ProbePixel 红 |
| 悬浮提示一律走 gpui-kit Tooltip… | ui | e2e 走查 | 场景含 Step::Hover + settle 后 Snapshot；ProbePixel 断言 tooltip 底色 = 0x111827；全库 grep 无第二处 Tooltip 构造（结构守卫） |
| 排序 helper（common::sort…） | function | 单元 | `common/sort.rs` 单测：四秩各一例 + 同级稳定性（同秩原序不重排）+ 空输入；用例见 §2 |
| 分页窗口 helper… | function | 单元 | `common/pager.rs` 单测：0 条 / 恰好整页 / 超界 page / 中间页，断言 offset、总页数、first/last 标记 |
| 列表分页组件：容器最大高 392… | ui | e2e 走查 | 多页夹具下 Snapshot（分页条在、首末禁用）；单页夹具 Snapshot（无分页条）；ExpectWidth 断言容器高 ≤392（表格 460） |
| 顶栏高 42… | ui | e2e 走查 | 场景 `shell-topbar`：Snapshot + ProbePixel（顶栏底白、下边线 e6e8ec、品牌方标 111827） |
| 图标栏 Sidebar 折叠态宽 48… | ui | e2e 走查 | 场景 `shell-rail` / `shell-rail-collapsed`：ExpectWidth 断言折叠 48±1；琥珀 Badge 计数来自夹具聚合值 |
| 状态栏 StatusBar 高 24… | ui | e2e 走查 | 场景 `shell-statusbar`：ProbePixel 非零待裁决琥珀底；Act 调 navigate 后断言回概览 |
| 项目切换弹层 324px… | ui | e2e 走查 | 场景 `shell-proj-pop`：点击 proj-switch → Snapshot（宽 324、当前项目 active）；点外部 → ExpectState 弹层关 |
| 项目切换的清单来自已登记项目读面… | internal-api | 集成 | 临时库登记两项目 → 读面函数返回两行且计数正确；读面未落地时过渡实现（枚举 runtime_dir）同样断言两行 |
| 项目切换后：清空已挂载视图… | ui | e2e 走查 | 场景 `shell-proj-switched`：先导航到透视页，切换项目后 ExpectState（current_page 回 Overview、面包屑状态回概览）+ Snapshot |
| 面包屑序列生成（common 纯函数）… | function | 单元 | `common/crumbs.rs` 单测：五条序列（概览 / Roadmap / 里程碑 / Ledger / Spec 含独立 Spec 与文档末级追加） |
| 面包屑 Breadcrumb 渲染… | ui | e2e 走查 | 场景 `shell-crumbs-*` 五张：非末级点击回跳（ExpectState 导航栈弹出）；超长 slug Snapshot 省略号 |
| 文档序列弹窗布局与翻页… | ui | e2e 走查 | 场景 `shell-doc-first/last/single`：Snapshot；Keystrokes "left"/"right" 翻页后 ExpectState 页码；单文件无翻页条 |
| 文档序列弹窗元信息块… | ui | e2e 走查 | 场景 `shell-doc-first` Snapshot 含元信息块；路径可点动作调用系统浏览器——只断言状态派生（打开请求发出），不强断言外部浏览器 |
| 文档序列弹窗内容：markdown 限宽… | ui | e2e 走查 | 场景 `shell-doc-image-1to1` / `shell-doc-missing`：夹具放真 PNG 与不存在路径各一，Snapshot（1:1 滚动态 / 占位文案） |
| 文档序列弹窗底部 chip 列表… | ui | e2e 走查 | 多文件夹具 Snapshot：chip 数 = 文件数、当前项墨边 |
| 节点详情弹窗两型… | ui | e2e 走查 | 场景 `shell-node-stacked` / `shell-node-wide`：Snapshot + ExpectWidth（690 / 800） |
| 修订记录卡… | ui | e2e 走查 | 夹具含 ≥2 条流转记录，Snapshot 断言 from→to pill 行数与倒序（状态可由 ExpectState 读数据源核对） |
| 状态流转弹窗渲染… | ui | e2e 走查 | 场景 `shell-transition-disabled / submit-ready / reason-required`：三态 Snapshot；禁用态 ExpectState footer 禁用 |
| 状态流转写径守卫… | internal-api | 集成 | 见 §3 错误路径表：typed 错误码 + 零落库（库内流转记录数、audit 数前后不变） |
| 左树宽 224 三区… | ui | e2e 走查 | 场景 `shell-tree`：ExpectWidth 224 + Snapshot（三区、缩进、树线、计数） |
| 同级未完成在前；每批 5 个… | ui + function | 单元 + 走查 | 排序在夹具读面输出上断言（集成）；「展开更多（还有 n 项）」场景 `shell-tree-more`：点击一次全展开，Snapshot |
| 数据经 forge-spec 内核读面… | internal-api | 集成 | 临时库多 Roadmap/里程碑/Spec → list_roadmaps / list_specs 返回结构与归属正确 |
| 行点击发出 NavTarget… | ui | e2e 走查 | 五类行各一点击：ExpectState 导航栈顶 = 对应 NavTarget；Snapshot 一张代表行 |
| 连线画布元素… | ui | e2e 走查 | 场景 `shell-wire`：Snapshot；两端尺寸为 0 的边不画——用夹具造一条零尺寸边，画布像素 ProbePixel 无默认色线 |
| 悬浮高亮纯函数… | function | 单元 | `common/highlight.rs` 四类用例（上游闭包 / 下游 / 兄弟 / 亲缘只向上 + dim），见 §2 |
| 四态渲染… | ui | e2e 走查 | 四态色对常量在 theme.rs（结构守卫）；走查场景 `shell-wire-hover` ProbePixel 四态边框取样点 |
| 悬浮不走画布命中… | ui | e2e 走查 | Step::Hover 节点卡 → ExpectState 页面 state 悬浮锚点 = 该节点 → Snapshot（重绘后高亮可见） |
| DAG 分层纯函数… | function | 单元 | `common/graph.rs`：最长路径分层、同层前置序、端点错开 26px / 抬高 7px 几何断言、柱图窗口边界、调色板相邻不同色 |
| NavTarget 枚举… PageSeed… | function | 单元 | `pages.rs` 注册表单测：导航栈 push/pop、面包屑序列联动、页面间零依赖（结构守卫：grep 页面模块互不 use） |
| PageId / PAGES 可迭代注册表… | function | 单元 | 注册表迭代含全部页 + PageMeta 归属字段断言 |
| 目录落位… | chore | 质量门 | 不设测试层：cargo clippy + `internal_allowed()` 登记后编译通过即判据；目录结构由 code review 核对 |
| 组件按 components.md 分层落位… | ui | 走查 + 结构守卫 | 走查截图覆盖 L2/L3 组件；颜色单源：grep 页面模块无裸 hex（CI 快层） |
| forge-ui 新增内部依赖边… | chore | 质量门 | `cargo check -p forge-ui`（lint 域规则）作为门禁判据 |
| 走查夹具库… | internal-api | 集成 | 夹具构造函数自身有集成测试：构造后经读面读回校验（见 §5） |
| 按「区块清单」逐行验收… | ui | e2e 走查 | §4 场景清单逐行对应区块清单 12 行，每行一张 1600 宽截图 |

## 2. function 档：纯函数用例清单（模块单测文件）

落点：`crates/forge-ui/src/common/{sort,pager,crumbs,highlight,graph}.rs` 内 `#[cfg(test)] mod tests`（或 `crates/forge-ui/tests/common_*.rs`，由实现者定，方案取前者——白盒可触内部约定）。

- **sort.rs**：输入 `[(秩, 原序号)]` → 期望输出序。用例：① 四秩乱序输入 → 按秩升序；② 同秩三项 → 原序号顺序不变；③ 空输入 → 空；④ 秩值超界（>3）→ 按数值序不 panic。
- **pager.rs**：① total=0 → 总页数 0（或 1，按约定定死并留注释）、无首页标记；② total=20,size=10 → 2 页、page=2 offset=10、last=true；③ page=99 超界 → clamp 到末页；④ total=21 → 3 页。
- **crumbs.rs**：① 导航栈 [Overview] → 「概览」；② [Overview, Roadmap{r1}, Milestone] → slug / 里程碑标题；③ SpecDetail{独立 Spec} → slug / 「独立 Spec」；④ 栈含打开文档 → 末级追加文件名；⑤ Ledger → 「Bug 台账」；⑥ 非末级节点 `clickable: true`、末级 false。
- **highlight.rs**（输入边表 + 锚点 + 父链 → 边色类 + 节点态）：① 上游闭包染色（completed 来源绿 / blocked 红 / 其它琥珀）；② 下游闭包蓝且排除已归上游边；③ 悬浮子节点 → 同父兄弟亮；④ 悬浮行 → 只向上亲缘（卡片亮但卡片连线亮不反推行）；⑤ 无关节点 dim .22；⑥ 锚点为空 → 全部默认态。
- **graph.rs**：① 依赖最长路径分层（菱形 0/1/2）；② 同层按前置在上一层顺序排；③ 端点错开 26px（双入双出节点）、终点抬高 7px；④ 柱图窗口：宽 1120 → 20 条上限 + 溢出计数、宽 55×2 → 1 条；⑤ 12 色调色板相邻不同色（循环取色回绕）。

## 3. internal-api 档：集成测试组装方式

落点：`crates/forge-ui/tests/kernel_reads.rs`（读面）与 `crates/forge-ui/tests/transition_guard.rs`（写径守卫）。组装：真实临时库（`tempfile` + forge-db 迁移），测试进程内直调内核服务函数（读面口径见 shell-common ui-usage §6）——无替身（内核本身是真实依赖，进程外依赖不存在，无需接口级替身）。

**读面组装**：临时库 → `forge_spec::service::create_spec` 建 Roadmap/里程碑/Spec（含独立 Spec）→ `forge_task::add::batch_add_tasks` 建任务链 → 读面函数断言返回行数、归属、计数。用例：① 多 Roadmap 归属正确；② 里程碑聚合（acDone/acTotal）；③ 项目切换清单读面（读面落地前过渡实现同样有用例）。

**写径守卫（错误路径）**：

| 用例 | 写径 | 期望 |
|---|---|---|
| 人专边拒收 | `forge_task::transition::transition_human`（非法人专边） | `TaskError` `code()` = typed 错误码；断言 list_tasks 状态不变 + audit `list_by_task` 行数不变（零落库） |
| 必填理由边空理由拒收 | 同上，reason 空 | 同上：typed 错误码 + 零落库 |
| 合法边落库 | 合法边 + 理由 | 状态变更 + audit 恰 1 条（含操作者与理由） |
| 规格侧流转守卫 | `forge_spec::service::transition_spec` 越权边 | typed 错误码 + spec 状态不变 |

## 4. ui 档：走查场景清单（1600 宽）

窗口 `size(px(1600.), px(900.))`——harness `Scenario.size` 已支持逐场景尺寸，现有 scenarios.rs 的全局 STUDIO_SIZE 只是默认值，新场景直接给 1600 宽即可，**无需补逐场景尺寸能力**。悬浮模拟：`Step::Hover { at: Anchor::By(节点 id) / Anchor::At }` 已支持；悬浮后 `settle_when`（等 `cx.notify()` 重绘收敛）再 Snapshot——harness 已有，仅新增一个 `hover_settle` 帮手。点击后截图：Click → ExpectState → Snapshot 现有链路够用。

| 区块清单行 | 场景名 | 期望锚点 / 截图 |
|---|---|---|
| 顶栏 | shell-topbar | Snapshot + ProbePixel（顶栏白底、边线、品牌方标） |
| 图标栏展开 / 折叠 | shell-rail / shell-rail-collapsed | ExpectWidth 48（折叠）+ 琥珀 Badge 计数 |
| 状态栏 | shell-statusbar | Snapshot + ProbePixel 琥珀待裁决 |
| 项目切换弹层 / 切换后 | shell-proj-pop / shell-proj-switched | Snapshot（324 宽、active 行）/ ExpectState（回概览）+ Snapshot |
| 面包屑五态 | shell-crumbs-overview/roadmap/milestone/ledger/spec-doc | 各 Snapshot；spec-doc 含文档末级追加 |
| 文档弹窗 | shell-doc-first / shell-doc-last / shell-doc-single / shell-doc-image-1to1 / shell-doc-missing | 各 Snapshot；first/last 验翻页禁用；←/→ Keystrokes 翻页 |
| 流转弹窗三态 | shell-transition-disabled / shell-transition-ready / shell-transition-reason | 各 Snapshot；ready 态 footer 可用 |
| 节点弹窗两型 | shell-node-stacked / shell-node-wide | Snapshot + ExpectWidth |
| 左树 | shell-tree / shell-tree-more / shell-tree-collapsed | Snapshot + ExpectWidth 224；more 点击全展开 |
| 连线悬浮态 | shell-wire-hover | Hover 节点 → settle → Snapshot（高亮重绘后）+ ProbePixel 四态取样 |
| 逐组件取色 | shell-theme-button/tag/input/dialog/tab/pagination/tooltip | 13 张 Snapshot，各自 ProbePixel ≥1 取样点 |

## 5. 夹具（G8 夹具库）

落点：`crates/forge-ui/tests/visual/fixtures.rs`（走查专用，供五份 spec 复用），构造函数全部经生产写径（forge-spec::service / forge-task::add / forge-task::transition / 宿主 record_bug），**不手工种行、无测试开关**。

| 构造函数 | 数据 | 写径 |
|---|---|---|
| `fx_two_projects()` | 两项目（含待裁决聚合） | create_spec 两库 / 两 runtime_dir |
| `fx_multi_roadmap()` | 2 Roadmap × 2 里程碑 × 多 Spec（含独立 Spec、跨批 >5 子节点） | create_spec / transition_milestone / transition_spec |
| `fx_task_chain()` | 任务链（前置边、阻塞→修复卡） | batch_add_tasks + insert_edge + transition_human |
| `fx_transition_states()` | 处于可流转状态的 spec/任务（禁用边、须填理由边在场） | create_spec + transition 序列 |
| `fx_docs()` | 证据文件 ≥3（含真 PNG、损坏 PNG、不存在路径） | 直接写文件 + create_spec 挂 evidence 路径 |
| `fx_history()` | ≥2 条流转记录（不同操作者） | transition_spec / transition_human |
| bug 系夹具（`fx_bug_types_20` / `fx_recurrence_chain`） | 归宿主 record_bug 写径，内核 bug 台账落地前**只能构造到宿主 ledger 层**，页面读面未落地前不进走查（见 §6） | record_bug（宿主） |

夹具库自身验证：每构造函数配一条集成测试，构造后经读面读回断言行数与归属（防夹具静默腐烂）。

## 6. 缺口数据下的可测性

- **已登记项目读面**（G3）：落地前走过渡实现（枚举 runtime_dir）——过渡实现照常集成测试；读面落地后增强断言「清单 = 已登记项目」。
- **bug 内核**（Bug 徽标计数、状态栏开放数）：内核 bug 台账未交付——相关 AC 在读面落地前走查场景只能验**零值态**（徽标不渲染、计数 0），落地后补琥珀/红计数态截图。夹具 `fx_bug_types_20` 先落宿主 ledger，读面接通即用。
- **文档弹窗「打开所属文件夹」**：外部系统行为，只断言打开请求状态派生，不强断言资源管理器。

## 7. 不测什么 / 预算配比

- **排除**：过渡动画（原型 0.12s 非验收项）、盒阴影（GPUI 无盒阴影，已裁决）、Popover 触发间距 4 vs 6 与图标栏 48 vs 52（已裁决偏差）、gpui-kit 组件内部行为（Button/Pagination 等归 gpui-kit 自身测试）、`--shadow-pop`。
- **预算**：function 单测 + 结构守卫 grep → 提交门禁（快层）；internal-api 集成 → 提交门禁；走查场景开发期跑 `--profile walkthrough`，最终取证（区块清单逐行 + 1600 宽截图）只在收口轮跑 `--release`——不为安全感把 13 张取色截图堆进每次提交。
