# 缺陷清偿批次 5：公共弹窗、主题静默与词表、去内部词、弹窗装配收敛、走查可信度与分层守卫

## 用户旅程

```mermaid
flowchart LR
  U(("开发者")) --> D["任意详情与流转弹窗: 尺寸不超窗 · 可调宽调高 · 颜色可读 · 可重复打开 · 文档满宽"]
  D --> V["全应用人话单源词表: 静默 0 值 · 短词待办/进行中/挂起/已中断 · 已达成(绿)/未达成(灰)/未承接(浅蓝)"]
  U --> W["走查证据可信: macOS/Win 均可启动 · 跨场景防重帧 · 视口越界检查 · 后台断言不崩"]
  U --> L["分层门禁先行: 弹窗装配收敛 dialog_data/ · common 零逆向依赖守卫"]
```

**根本需求界定**：作为 `studio-v5-ui-overhaul` **Wave 1（底座止血与 Bug 清零）**，集中清偿阻碍全应用可读性与交互可靠性的公共层缺陷——主题红/绿/琥珀前景对比度、健康真静默、任务与 AC 单源词表、内部实现词清理、弹窗尺寸/满宽/锁死/短哈希防崩、弹窗装配单源收敛、走查引擎跨平台可启动与防假绿、以及共享层依赖方向与既有 lint 漏洞修复。

**意图**：`fix`。以台账 open 缺陷与源码实核缺陷为准，每条「修复 `<bug>`」提交后逐条回填台账。

**跨 Wave 边界（零重复立项、零废工）**：

- 旧版集成页单表与左卡片的 5 条台账项（`12614537`、`aebcd18a`、`1340bb8b`、`663314bd`、`76f3bd63`）及 MCP 卡片命令换行（`dadd33b0`）并入 **Wave 4**（`studio-integration-item-actions` / `capability-page-shared-shell`）随新 5 列双态表与平铺卡片一次成型并回填，不在 Wave 1 修即将删除的旧表。
- 2 栏最大法则、精简概览（移除内嵌「进行中」卡与 `worker_inspector` 右栏）、共享 `common/widgets/bug_row.rs` 统一 4 处 Bug 列表行、能力页写径回归与内核缺陷归 **Wave 2**（`bug-paydown-6`）。
- `forge-project` `CommitDetail.message` + `commit_cache` 富悬浮 tooltip、弹窗返回栈 `dialog_stack.rs`、`ac_projection` 穿透 `ac_results[].evidence` 与视频实证预览、概览 `Worktree` 实时卡片归 **Wave 3**（`studio-project-v5-alignment`）；本批仅完成 `evidence.rs` 移除源码芯片与 `gate` 汉化、`commit_detail_dialog` 二次打开与短哈希防 panic、`bug_dialog_data` 弹窗内首发任务格式化。
- 6 组全局桌面快捷键与分层 `Esc` 归 **Wave 5**（`studio-keyboard-ergonomics`）。
- `2fa3bb8b`（`ImportRequest.runner` 改 `crate::CommandRunner`）与 `visual_walkthrough.rs` `stub_claude_dir` 跨平台适配上移至本批落地，确保本批修复多段路径 lint 后门禁全绿、且 macOS 开发机可直接跑走查取证。
- `9bebf984`（挂接会话显示会话标题）因 `forge.db` 无会话标题列，留待前置存储设计；本批完成 `e183426f` / `b5eb1b3d`。`b54d735a` 与 `d449435b` 同根因一并修复双笔回填。

## 方案

### 1. 词表单源、去内部词与主题静默

- **状态词与胶囊配色只在 `common/labels.rs`（及 `status.rs`）单源定义**：
  - 任务状态词统一为短词 **`待办 / 进行中 / 挂起 / 已中断 / 阻塞 / 已完成 / 已跳过 / 已拒绝`**；其中 `已中断` 与 `阻塞 / 已拒绝` 同染红色（呼应「阻塞 / 中断」KPI 与泳道），`进行中`（含 Spec `实现中 / 已批准`、Roadmap/Milestone `进行中`）统一用**中性灰**保持常态静默，琥珀色专留给待人类裁决或待处理异常（`待评审 / 待验收 / 待更新 / 被手改 / 待卸载 / 无法复现`）；
  - AC 结果三态统一为 **`已达成`（绿）/ `未达成`（中性灰）/ `未承接`（浅蓝 `Accent`）**，全仓消除「已达标 / 待达标 / 未达标」；
  - `EntryStatus::Foreign` 统一为「`被手改`」，Bug 未知态兜底为「`未知状态`」，补齐 `review`、`gate: PASS/FAIL` → `通过 / 未通过`、`loop` 与档位（`界面 / 对外接口 / 内部接口 / 纯逻辑 / 工程事务 / 文档`）中文词条。
- **去内部实现语言与健康真静默**：底栏移除常驻 `forge.db`；全应用 `0` 值 KPI 与底栏空闲计数使用中性灰（禁染亮绿 `0`）；待裁决为 0 时底栏隐藏「待裁决已清空」；顶栏项目状态点按**当前项目**判色（健康态中性灰）；常态视图破坏性按钮（`删除`、`卸载`）改中性描边，仅确认框内用红底。
- **主题对比度、字体与字号分层**：修正 `danger.background`/`danger.foreground` 红底红字（`d449435b` + `b54d735a`）；修正全仓误用浅底色 `theme.success`（`#f0fdf4`）/ `theme.warning`（`#fffbeb`）作前景的隐形点位；`theme.rs` 按平台配置系统字体栈（macOS/Linux `PingFang SC`/`Menlo`，Windows `Microsoft YaHei UI`/`Consolas`）并拉开字号梯度（`16 / 13.5 / 12.5 / 11px`）。

### 2. 弹窗交互闭环、尺寸适配与装配收敛

- 弹窗构造统一收敛至 `pages/project/dialog_data/`（页面文件 `DetailDialogData {` 与 `TransitionDialogData {` 字面量清零，并在 `forge-ui-page-no-cross-import.yml` 豁免 `**/dialog_data/**`），删除死代码 `NodeDialog::Task` 与 `TransitionDialogState::open`。
- 任务转中断边标为 `NoteRequired`，与 `45248af5`（`Switchable` 边隐藏说明块且不阻断确认，空 `checks`/`docs` 不渲染空框）协同，打通 `studio_read` → `forge-task::transition_human` 使 `note` 真实落入 `task_records.note`（`afa224b3`）。
- 文档/提交详情弹窗宽上限收敛至 `min(960px, 90vw)` 并带视口 `max_w` 保护；移除 `dialogs.rs` `doc-md` 的 `max_w(px(860.))` 使文档正文/表格/代码块/mermaid 以 `w_full()` 铺满弹窗；标题栏增抓手光标并支持 `vendor/gpui-component/src/dialog/surface.rs` 上下调高；关闭任务/流转弹窗清目标锚支持二次打开；修复 Bug 弹窗内二次点击提交胶囊被 `has_active_dialog` 阻断；修复 `<8` 位短哈希 `&current_hash[..8]` 与空文档序列切片 panic；全部错误 toast 设 `.autohide(false)`。
- `evidence.rs` 移除源码文件芯片与 `source_toggle_button`（源码变更归同行 `提交` `commit_pill` Diff），显式标注 `任务 / 提交 / 门禁 / 证据` 标签并将门禁胶囊汉化为 `通过 / 未通过`。

### 3. 后台读盘、分层守卫与走查可信度

- 文档目录扫描、文件读取与图片解码下沉 `studio_read.rs` 经 `background_spawn` 执行；mermaid 缓存未命中先占位再后台回填；壳层与项目页裸 `cx.spawn` 及点击期 `open_forge_db` 迁入 `background_spawn`。
- 修复 `overview.rs:58` 对 `spec_detail::docs` 的隐藏跨页 import（改直引 `common::dialogs`）；落齐分层与词表 ast-grep 规则（其中 `catalog`/`common` 禁引 `crate::pages` 对 `catalog.rs` 与 `common/widgets/scope.rs` 的 `ViewScope` 登记存量豁免，待 Wave 4 退役 `ViewScope` 后清零）；修复 `forge-domain-api-no-infra-leak` 多段路径漏洞并同步修复 `crates/forge-agents/src/capabilities/import.rs` `ImportRequest.runner`（`2fa3bb8b`），修复 `forge-ui-no-hardcoded-path-separator` 正则笔误。
- `visual_walkthrough.rs` `stub_claude_dir` 补 `#[cfg(unix)]` 可执行脚本桩（去 `robocopy.exe` 硬编码）；`SnapshotHashLedger` 跨场景防重帧、`bounds.json` 越界检查（相对拓扑不等式断言，兼容双平台字体行高）、`settle_render` 自适应收敛、后台任务禁 `assert!`/`expect` 且收尾等待退出。

## 改动范围

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-ui/src/theme.rs`、`common/widgets/{tag,kpi,header,detail}.rs`、`vendor/gpui-component/src/{notification.rs,dialog/surface.rs,dialog/dialog.rs}`、`vendor/gpui-component/FORGE-PATCHES.md` | 改 | `danger.foreground` 修正（`d449435b` + `b54d735a`）；`theme.success`/`warning` 浅底作前景修正；跨平台字体栈与字号梯度；0 值 KPI 中性灰；常态破坏按钮中性描边；弹窗抓手光标与上下调高；单源 `is_image_artifact` |
| `crates/forge-ui/src/common/labels.rs`、`common/status.rs`、`common/widgets/history.rs` | 改 | 任务短词（`待办/进行中/挂起/已中断`）与静默配色、AC 三态（绿/中性灰/浅蓝）、`Foreign`→「被手改」、`review`/`gate`/`loop`/档位中文词条、`history_entries` 按 `entity_kind` 选词表 |
| `crates/forge-ui/src/common/dialogs.rs`、`common/widgets/{dialog,clipboard,task_detail}.rs` | 改 | 标签列自适应、宽上限 `min(960px, 90vw)`、`doc-md` `w_full()` 去右侧留白、标题+胶囊+关闭键间距、复制钮移短 ID 旁带明确 tooltip、`DescriptionList` 胶囊收宽、`bug_dialog_data` 首发任务 `{slug}/{local_id} {title}` 单行省略、`Switchable` 边免填说明、空核验框隐藏、提交弹窗二次打开与短哈希防 panic 与 `shell_dialog`、任务详情去重标签与三重 id 冗余、`task_transition_edges` `NoteRequired` |
| `crates/forge-ui/src/pages/project/dialog_data/`（新） | 新建 | `DetailDialogData` 与 `TransitionDialogData` 全量装配函数，统一里程碑与透视页产品 AC 弹窗、移除 Spec AC 伪行 |
| `crates/forge-ui/src/shell.rs`、`studio_read.rs`、`diagrams/{mod,markdown,sizing}.rs`、`pages/project/{roadmap_xray,milestone,overview,ledger,spec_detail,config}.rs`、`spec_detail/{dialogs,docs,evidence,helpers,inspector}.rs`、`mcp_page.rs`、`catalog.rs` | 改 | 接入 `dialog_data/`；`overview.rs:58` 去跨页 import；任务中断 `note` 落库；底栏去 `forge.db` 与 0 待裁决静默、顶栏项目点按当前项目判色；`evidence.rs` 移除源码芯片与 `gate` 汉化；弹窗关闭清锚；错误 toast `autohide(false)`；文档/图片/mermaid 后台化；删 `ReportLine`/`McpState::load`；`project_digest_key` 同源归一化 |
| `crates/forge-agents/src/capabilities/import.rs` | 改 | 修复 `2fa3bb8b`：`ImportRequest.runner` 改用 `crate::CommandRunner` 门面类型 |
| `crates/forge-ui/tests/visual_walkthrough.rs`、`tests/visual/{harness,fixtures}.rs`、`tests/visual/scenarios/*.rs`、`tests/support/project_seed.rs` | 改 | `stub_claude_dir` Unix/Win 跨平台桩；跨场景防重帧与 PNG 核对、`bounds.json` 视口包含拓扑断言、`settled` 严格收敛、后台任务禁 `assert!` 与收尾等待、raw SQL 收拢与注释编号清零 |
| `lints/` | 改 | 新增 6 条 ast-grep（含 `**/dialog_data/**` 放行与 `ViewScope` 存量豁免）；修复 `forge-domain-api-no-infra-leak` 多段路径与 `forge-ui-no-hardcoded-path-separator` 正则漏洞（用户已批准改动 `lints/`） |

**复用核销**：`PillVariant::Accent`、`kv_row_w`、`soft_red`/`success_foreground`/`warning_foreground`、`labels::short_id`、`Notification::autohide(false)`、`DialogSurfaces` 均已有现成底座直接复用。

**验证约定**：词表映射、AC 三态、`project_digest_key` 与主题对比度由单元测试钉住；lint 经 `ast-grep test --skip-snapshot-tests` 验证正反例；UI 项先走 `TestAppContext` 秒级断言（几何间距一律用相对拓扑不等式，不写死字体像素高），再跑单场景走查截图。

## tiers 交付档位

- `ui`：主题对比度与静默态、词表呈现、弹窗尺寸/满宽/二次打开、AC 证据去源码芯片与门禁汉化、走查视口包含验证。
- `internal-api`：任务中断 `note` 写径、文档/图片/mermaid/SQLite 后台化、`ImportRequest` 门面类型对齐。
- `function`：单源词表映射、AC 三态、主题对比度与 `project_digest_key` 归一化纯函数单测。
- `chore`：弹窗装配收敛、ast-grep 新增与漏洞修复、走查 harness 跨平台与可信度加固、死代码与注释清理。

## Goals 与 AC

### Goal 1 主题对比度、健康静默与单源词表

- 修复 `d449435b`（同步回填 `b54d735a`）：修正 `theme.rs` 红胶囊前景与背景色，全仓红色状态胶囊文字清晰可读。〔ui〕
- 全仓误用浅底色 `theme.success` / `theme.warning` 作前景的点位统一改为高对比前景令牌，`theme.rs` 按平台配置系统字体栈并拉开四档字号梯度（`16 / 13.5 / 12.5 / 11px`）。〔ui〕
- 修复 `ef5bee58`：主题补充滚动条颜色令牌，mermaid 图容器滚动条清晰可辨。〔ui〕
- 健康态真静默：全应用 `0` 值 KPI 与状态栏空闲计数使用中性灰；待裁决为 0 时底栏不显示「待裁决已清空」；顶栏项目状态点按当前项目判色（健康态中性灰）；常态删除/卸载按钮改中性描边，仅确认框用红底。〔ui〕
- 任务状态词统一为短词「`待办 / 进行中 / 挂起 / 已中断`」，`已中断` 与 `阻塞` 染红、`进行中 / 已批准` 用中性灰（琥珀专留给待裁决/待处理）；修复 `edfba07d` 与 `9a3238f6`，AC 三态统一为「`已达成`（绿）/ `未达成`（中性灰）/ `未承接`（浅蓝 `Accent`）」。〔ui〕
- 修复 `f439eb91` 与 `ab1b6d47`：Bug 未知态显示「`未知状态`」，`EntryStatus::Foreign` 统一为「`被手改`」，全仓状态词本地副本与裸英文全部改调 `common/labels.rs`，`history_entries` 按 `entity_kind` 选词表。〔chore〕
- 清除内部词与源码噪音：底栏移除常驻 `forge.db`；`spec_detail/evidence.rs` 移除源码文件芯片与 `source_toggle_button`，显式带 `任务 / 提交 / 门禁 / 证据` 标签并将 `gate: PASS/FAIL` 汉化为「`通过 / 未通过`」；`review`、`loop` 与交付档位统一走中文词表。〔ui〕
- 新增 ast-grep：`labels.rs` 外禁出现状态词中文字面量（白名单仅限筛段常量），状态映射函数 `_ =>` 兜底必为「未知状态」。〔chore〕
- 任务短词与配色、AC 三态、`Foreign` 词条与主题前景对比度由单元测试钉住。〔function〕

### Goal 2 公共弹窗尺寸、防崩与交互闭环

- 修复 `4bddc2f0` 与 `1a012693`：详情弹窗标签列随最长标签自适应不折行；弹窗宽度档单源且上限 `min(960px, 90vw)` 带视口 `max_w` 保护，`transition_dialog` 对齐 `DIALOG_MIN_WIDTH`，`commit_detail_dialog` 与 `open_import_dialog` 经 `shell_dialog` 包装；标题栏显抓手光标并支持上下调高。〔ui〕
- 修复 `1611efb3`：移除 `dialogs.rs` 文档弹窗 `doc-md` 的 `max_w(px(860.))` 硬上限，文档正文、表格、代码块与 mermaid 图以 `w_full()` 铺满弹窗内容区。〔ui〕
- 修复 `106e528c`：详情、流转、任务详情弹窗状态胶囊紧跟标题右侧，标题过长省略号，胶囊不与关闭键相贴（以相对拓扑间距断言验证）。〔ui〕
- 修复 `63e78230`（弹窗部分）：产品 AC / 模块 AC / Spec AC 详情弹窗标题不含 `.id`（并配 ast-grep 守卫 `DetailDialogData` `title` 禁含 `.id`）；复制按钮移至短 ID 紧右侧且 tooltip 写明具体复制对象；`DescriptionList` 内胶囊按内容收宽不横拉；`bug_dialog_data` 首发任务行按 `{slug}/{local_id} {title}` 单行省略展示并悬停全文，不渲染 36 位裸 UUID。〔ui〕
- 修复 `e183426f` 与 `b5eb1b3d`：任务详情弹窗产物/改动文件/测试区各只保留一处标签，结算摘要与证据说明带标签；挂接会话左列显示来源标签、正文显示执行器与短会话号（可复制完整 id），消除重复 `ElementId` 与三重 task-id 冗余。〔ui〕
- 修复 `45248af5` 与 `afa224b3`：流转弹窗所选边为 `Switchable` 时不渲染说明块且不阻断确认，`checks`/`docs` 均空时不渲染空框；`task_transition_edges` 转中断边标为 `NoteRequired`，填写的说明经 `studio_read` 真实写入 `task_records.note`，弹窗与成功 toast 均取中文词表。〔internal-api〕
- 任务详情与流转弹窗关闭后清空目标锚可重复打开同一任务；修复 `CommitDialogHost::consume` 在弹窗内二次点击提交胶囊静默失效；修复 `<8` 位短哈希与空文档序列切片 panic；全应用错误 toast 统一设 `.autohide(false)`。〔ui〕
- 含畸形图片语法的文档后续合法图片正常渲染；文档目录读取失败显失败占位与重试；点开图片不丢大小与时间元信息；图片扩展名判定单源（含 `bmp` 大小写一致）。〔ui〕

### Goal 3 弹窗装配收敛

- 修复 `73120bbc`：`DetailDialogData` 与 `TransitionDialogData` 构造全部收敛至 `pages/project/dialog_data/`，页面文件两结构体字面量为 0，删除死代码 `NodeDialog::Task` 与 `TransitionDialogState::open`。〔chore〕
- 新增 ast-grep：`DetailDialogData {` 与 `TransitionDialogData {` 字面量只允许出现在 `pages/project/dialog_data/` 与 `common/dialogs.rs`（同步在 `forge-ui-page-no-cross-import.yml` 放行 `**/dialog_data/**`），正反例测试覆盖。〔chore〕
- 收敛后里程碑页与透视页打开同一产品 AC 弹窗的标题、承接里程碑行与状态完全一致；透视页 Spec AC 摘要不再渲染无来源的「提交哈希」「质量门」占位行。〔ui〕

### Goal 4 走查引擎跨平台可启动与证据可信度

- `visual_walkthrough.rs` 的 `stub_claude_dir` 完成 Unix/Windows 跨平台桩适配（移除硬编码 `robocopy.exe`），macOS 与 Windows 均可直接启动走查二进制。〔chore〕
- 修复 `bef4fd23`：跨场景同字节、同场景不同名同字节截图均列入 `failures.md`，逐 PNG 核对时间戳与预期张数。〔chore〕
- 修复 `30851fc8`：提供 toast / 弹层 `bounds ⊆ 视口` 相对拓扑公共断言，Snapshot 收尾消费 `bounds.json` 查越界，全部 toast 场景断言可见 toast 落在视口内。〔ui〕
- 悬停、切换、展开与滚动类走查场景在 Snapshot 前补齐可红的目标状态断言，`doc_dialog` 翻页箭头缺席判红，toast 数量一致性断言提升为公共步骤。〔chore〕
- 修复 `ae26af2e`：走查场景自起后台任务内禁 `assert!` / `assert_eq!` / `expect`（配 ast-grep 零命中），场景收尾等待自起任务退出。〔chore〕
- `settled` 标记仅在 bounds 收敛且像素两帧相同时授予，收敛等待自适应并遵守 `settle_timeout()`；走查夹具 raw SQL 收拢至 `tests/support/project_seed.rs`，场景源文件编号注释清零。〔chore〕

### Goal 5 共享层依赖方向、后台读盘与既有 lint 修复

- 修复 `overview.rs:58` 对 `spec_detail::docs` 的跨页引用，`user_root` 下沉 `catalog.rs`，`studio_read.rs` 理顺对 `overview_data` 的倒置依赖，解除 `config` 与 `overview` 共用件双向循环。〔chore〕
- 新增 ast-grep：`catalog.rs` 与 `common/` 禁引 `crate::pages`（对 `catalog.rs` 与 `common/widgets/scope.rs` 的 `ViewScope` 登记存量豁免，由 Wave 4 退役后清零闭环 `89a586b8`）；`common/` 禁引 `crate::catalog` 与 `crate::studio_read`（登记存量豁免，由 Wave 2b `forge-ui-layering-read-paths` 清零）。〔chore〕
- 修复 `2fa3bb8b`（`ImportRequest.runner` 改用 `crate::CommandRunner`）并同步修复两条既有 ast-grep 漏洞：`forge-domain-api-no-infra-leak` 覆盖多段路径 `forge_infra::<submod>::<Type>`，`forge-ui-no-hardcoded-path-separator` 修正反斜杠正则笔误，补正反例测试。〔internal-api〕
- 文档目录扫描、文件读取与图片解码下沉 `studio_read.rs` 经 `background_spawn` 后台预取；mermaid 缓存未命中先占位再后台回填；壳层与项目页裸 `cx.spawn` 及点击期 `open_forge_db` 迁入 `background_spawn`。〔internal-api〕
- 修复 `1df22366`：`project_digest_key` 读写两侧末尾斜杠同源归一化并补单测。〔function〕
- 修复 `173e1c95`、`ca4d514a`、`0d60ac42`、`0f5bec22`：退役 `ReportLine`/`render_report` 与 `McpState::load` 死代码，合并 `select_pick_other*`，按行 id 断落点路径，清零 `roadmap_ac_row` 重复注释与文档节/任务指针注释。〔chore〕

## 设计引用

流程与交互口径见 `docs/design/flow-and-interaction.md`；页面布局以 `.forge/specs/forge-studio/design/ui-design.md` 为正本。
