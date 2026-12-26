# 缺陷清偿批次 5：公共弹窗与词表、集成页用词、弹窗装配收敛、走查证据可信度

## 用户旅程

```mermaid
flowchart LR
  U(("开发者")) --> D["打开任意详情弹窗<br/>标签不折行 · 标题无 uuid · 状态胶囊有字"]
  D --> V["同一个概念全应用一个词<br/>已达成 / 未达成 / 未承接 · 已安装 / 未安装 · Forge 内置"]
  U --> I["Agent 集成页<br/>存储路径列可读 · 无空列 · 按钮计数 = 勾选 Agent 数"]
  U --> W["走查证据可信<br/>无跨场景重复帧 · 截图即目标状态"]
```

**根本需求界定**：把 2026-12-25 独立验收（capability-scope ui-verify）与用户走查登记的界面缺陷按面归并清偿，并补上让同类问题不再复发的机械拦截。

**意图**：`fix`。来源全部是台账 open 缺陷，按改动面分五个 Goal；每条 AC 以「修复 <bug 前缀>」指向台账正本，根因、复现与期望以台账为准，本文不复述。

**边界**：

- capability-scope 自身交付缺陷（toast 落位与重叠、删除级联失败行）在 `capability-scope` 容器内修复，不在本批。
- Agent 集成页表格按页头口径取根（76112353）由 `studio-integration-item-actions` G1 承接；本批只改用词、列宽与按钮计数，拆解时与该 spec 的集成页任务合并排序。
- 四页去作用范围由 `capability-scope-consolidation` 承接，本批不动四页的作用范围面。
- 提交信息形制类（46028659、d8ae91b2）只登台账不改历史提交。

## 方案

**词表单源**：状态词只在 `common/labels.rs` 定义一次，调用方只取词不自写；AC 结果三态「已达成（绿）/ 未达成（中性灰）/ 未承接（浅蓝 Accent）」，集成页用词「存储路径」「未安装」「Forge 内置」。

**弹窗装配单源**：每类实体一个 `DetailDialogData` 装配函数放 `common/dialog_data/`，页面只传实体与入口上下文；ast-grep 规则守卫「`DetailDialogData {` 字面量只出现在 `common/dialog_data/`」。

**布局随内容**：标签列与正文列按内容或容器自适应，不写死像素；图与滚动条接主题。

**走查证据**：harness 收尾期把跨场景同字节快照列入 failures.md；需要目标状态的场景 Snapshot 前 settle 并断言。

## 改动范围

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-ui/src/common/labels.rs` | 改 | AC 结果三态、集成页用词、PillVariant 配色 |
| `crates/forge-ui/src/common/widgets/tag.rs` | 改 | PillVariant::Red 前景色修正（红胶囊无字） |
| `crates/forge-ui/src/common/dialogs.rs` | 改 | detail_dialog 标签列自适应；doc-md 去单侧留白 |
| `crates/forge-ui/src/diagrams/mod.rs` | 改 | 图容器主题化滚动条、吃到对话框全宽 |
| `crates/forge-ui/src/common/widgets/task_detail.rs` | 改 | 改动范围标签、结算摘要标签、会话行来源标签左置、会话标题 |
| `crates/forge-ui/src/common/dialog_data/`（新） | 新建 | 实体弹窗装配函数收敛（自 roadmap_xray / milestone / overview / dialogs 迁入） |
| `crates/forge-ui/src/pages/project/{roadmap_xray,milestone,overview}.rs` | 改 | 改调共用装配函数 |
| `crates/forge-ui/src/integration_page.rs` | 改 | 用词、空列、列宽与截断、按钮计数 |
| `crates/forge-ui/src/mcp_page.rs` | 改 | 预览区命令完整可读、落点说明换行 |
| `crates/forge-ui/src/catalog.rs`、`skills_page.rs`、`experts_page.rs` | 改 | 级联扫描进后台 Task；报告行渲染件退役；user_root 下沉 |
| `crates/forge-ui/tests/visual/harness.rs` | 改 | 跨场景重复帧判红 |
| `crates/forge-ui/tests/visual/scenarios/*.rs` | 改 | 目标状态 settle 与断言补齐 |
| `lints/` | 改 | 新规则：DetailDialogData 字面量归属；受保护文件，改动须用户批准 |

**复用核销**：`PillVariant::Accent` 已有，不新增变体；`kv_row_w` 已支持按需键宽；`vertical_scrollbar(&handle)` 为主题化滚动条既有做法。

**验证约定**：每条「修复 <bug>」AC 以台账 expected 为判据，走查截图为 ui 证据；lint 规则以 ast-grep test 验证；词表以单测钉住三态映射。

## tiers 交付档位

- `ui`：弹窗与页面呈现修复。
- `internal-api`：会话标题读面、级联扫描后台化的装配后果。
- `chore`：lint 规则、死代码退役、依赖方向修正。

## Goals 与 AC

### Goal 1 公共弹窗与词表

- 修复 d449435b：红色状态胶囊内有可读文字。〔ui〕
- 修复 edfba07d：AC 结果词统一为「已达成 / 未达成」，不再出现「已达标 / 待达标 / 未达标」。〔ui〕
- 修复 9a3238f6：无任务承接的 AC 显示「未承接」（浅蓝），不再显示「未知状态」。〔ui〕
- 修复 f439eb91：Bug 状态未知值显示「未知状态」，不再谎报为「已关闭」；Bug 状态词全仓单源。〔ui〕
- 修复 ab1b6d47：AC 达标词、任务状态词、安装状态词的本地字面量副本全部改调词表，删除 met_word 等副本。〔chore〕
- 修复 4bddc2f0：详情弹窗标签列随最长标签自适应，标签不折行。〔ui〕
- 修复 1a012693：弹窗宽度档与标签宽由令牌单源，均带视口 max_w 保护。〔ui〕
- 修复 1611efb3：文档对话框宽屏下正文与图不留单侧空白。〔ui〕
- 修复 ef5bee58：mermaid 图容器滚动条在当前主题下可辨。〔ui〕
- 修复 e183426f：任务详情弹窗产物区只保留一处「产物」，挂接会话左列为来源标签且行尾无标签。〔ui〕
- 修复 b5eb1b3d：任务详情弹窗「改动范围」标签不重复，结算摘要带标签。〔ui〕
- 修复 63e78230：产品 AC / 模块 AC / AC 详情弹窗标题不用 .id，uuid 进可复制位。〔ui〕
- 修复 9bebf984：挂接会话行显示会话标题，无标题时显示 id。〔internal-api〕
- 修复 45248af5：流转弹窗所选边不需说明时不渲染说明块；核验项结论字「通过 / 未过」可读。〔ui〕
- 修复 106e528c：弹窗状态 chip 紧跟标题右侧，标题过长省略号，chip 不与关闭键相贴（bounds 间距断言）。〔ui〕
- 修复 afa224b3：任务转中断确认后，弹窗内填写的流转说明记入该任务的执行时间线。〔internal-api〕
- 流转史状态胶囊按实体种类选词表，spec 的流转行显示「实现中」而不是「进行中」。〔ui〕
- 任务流转弹窗的状态胶囊与成功 toast 状态词取自词表，不出现内核原文。〔ui〕
- 含一处畸形图片引用的文档，其后合法图片仍在文档弹窗中显示。〔ui〕
- 文档目录读取失败时界面显示读取失败占位，不显示「暂无文档」。〔ui〕
- 图片扩展名判定只保留一处正本，产物 chip 与文档弹窗图片解码同源。〔chore〕
- 新增 ast-grep：DetailDialogData 的 title 初始化不得含 .id。〔chore〕
- 新增 ast-grep：labels.rs 之外不得出现状态词字面量（白名单：筛段常量、typed 枚举 match）。〔chore〕
- 新增 ast-grep：match 的 `_ =>` 兜底词必须是「未知状态」。〔chore〕
- AC 结果三态与集成页用词的映射由单元测试钉住。〔chore〕

### Goal 2 Agent 集成页用词与表格

- 修复 12614537：表头「存储路径」、状态与卡片计数「未安装」。〔ui〕
- 修复 aebcd18a：来源列「Forge 内置」。〔ui〕
- 修复 1340bb8b：表格无空列。〔ui〕
- 修复 663314bd：存储路径列各行可区分，名称列超宽以省略号收尾。〔ui〕
- 修复 76f3bd63：整体安装按钮计数为勾选的 Agent 数。〔ui〕
- 修复 dadd33b0：MCP 页预览区手工登记命令完整可读，落点说明在卡片内换行。〔ui〕

### Goal 3 弹窗装配收敛

- 修复 73120bbc：DetailDialogData 与 TransitionDialogData 的构造下沉到各实体数据模块，页面文件中两结构体字面量为 0。〔chore〕
- 新增 lint：DetailDialogData / TransitionDialogData 字面量只允许出现在指定数据模块，ast-grep test 覆盖正反例。〔chore〕
- 收敛后里程碑页与透视页打开同一产品 AC 弹窗，标题、行与状态一致。〔ui〕
- 透视页 Spec AC 摘要弹窗不渲染无数据来源的「提交哈希」「质量门」行。〔ui〕
- TransitionDialogState::open 无调用方则删除，否则无条件以新数据整体替换回调，单测钉住。〔chore〕

### Goal 4 走查证据可信度

- 修复 bef4fd23：跨场景同字节、同场景不同名同字节截图列入 failures.md；逐 PNG 核对时间戳与张数。〔chore〕
- 修复 30851fc8：toast / 弹层 bounds ⊆ 视口且与页面锚不相交的公共断言；Snapshot 收尾消费 bounds.json 查越界。〔chore〕
- 需要悬停、切换或展开后状态的场景，Snapshot 前有目标状态断言。〔ui〕
- 预览命令文本断言 contains 剪贴板同款全量串；注册表↔画面一致性断言提升为公共步骤。〔ui〕
- commit-pill-tooltip 与 entry-selected-hover 两个场景在 Snapshot 前各有会红的目标状态断言。〔ui〕
- doc_dialog 翻页箭头 bounds 断言在箭头缺席时判红，不留兜空分支。〔ui〕
- 修复 ae26af2e：场景自起的后台任务内不出现 assert! / assert_eq! / expect，红断言经 probe 记入失败槽；机械检查零命中。〔chore〕
- 场景收尾等自起任务结束；遗留失败槽并入本场景失败清单，不被下一场景清空。〔chore〕
- settled 标记只在 bounds 收敛且像素两帧相同时授予；超时放行的落图按未收敛口径参与同字节判红。〔chore〕
- 收敛等待按实际轮询耗时自适应，不再用固定 2 秒墙钟；全量批跑下导航与 toast 类超时归零。〔chore〕
- 每个 toast 场景断言全部可见 toast 的 bounds 落在窗口视口内。〔ui〕
- 走查夹具中三处 raw SQL 手种行（项目行直插、归档键改写、forge_dir 直改）各写明为何无生产写径，或改走内核写径后删除。〔chore〕
- 场景源文件里的 Goal / AC / spec 节编号引用式注释清零（修复 ea0bf9ac 的存量点位）。〔chore〕

### Goal 5 共享层依赖方向与评审遗留

- 修复 89a586b8：ViewScope 下沉 common 或 catalog；catalog.rs 与 common/ 不再 import crate::pages；studio_read 倒置依赖理顺；config / worker_inspector 共用件下沉。〔chore〕
- 新增 lint：catalog.rs 与 common/ 禁引 crate::pages。〔chore〕
- 新增 lint：common/ 禁引 crate::catalog 与 crate::studio_read。〔chore〕
- 修复 173e1c95：报告行渲染件（ReportLine / render_report）退役。〔chore〕
- 修复 1df22366：project_digest_key 两侧同源约束在代码中表达。〔chore〕
- 修复 ca4d514a：落点路径文本断言按行 id 定位。〔chore〕
- 修复 0d60ac42：select_pick_project_b 泛化为谓词参数版，删副本。〔chore〕
- 修复 0f5bec22：源码里残留的文档节与任务指针注释清零。〔chore〕
- 文档弹窗的目录扫描与文件读取在后台 Task 执行，UI 线程零同步读盘。〔internal-api〕
- 文档弹窗图片解码经后台 Task 预取，UI 线程只消费已解码缓存。〔internal-api〕
- mermaid 图缓存未命中时不在 UI 线程同步渲染，先出占位再由后台回填。〔internal-api〕
- 集成页 Agent 卡片计数不在渲染路径读盘，扫描进后台 Task。〔internal-api〕
- MCP 页详情与列表共用同一份装配期视图，渲染路径零读盘。〔internal-api〕
- 技能页与专家页列表渲染不克隆整表条目，合并状态随扫描结果直传卡片。〔chore〕
- roadmap_ac_row 只保留一份文档注释。〔chore〕

## 修订（2026-12-26，代码深度评审）

四路只读评审（公共层、能力页、走查可信度、模块依赖）去重后并入 31 条新 AC，均为代码中核实的问题：

- Goal 1：任务转中断的说明被丢弃（`spec_detail/dialogs.rs`、`roadmap_xray.rs` 的 `let _ = note;`）；流转史胶囊忽略 `entity_kind`；任务流转弹窗与 toast 直显内核状态串；`split_images` 遇畸形引用提前 break；目录读取失败降级成「暂无文档」；图片扩展名判定三处副本（bmp 口径已分叉）。
- Goal 3：透视页 Spec AC 摘要的「提交哈希 / 质量门」恒为占位；`TransitionDialogState::open` 保留上一实体回调且无调用方。
- Goal 4：后台任务里的 `assert!` 会让整套走查 abort；场景收尾不等自起任务、失败槽被下一场景清空；`settle_render` 超时放行仍标 settled；固定 2 秒墙钟 × 每轮询整帧回读是负载时序红的 harness 侧共同成因；toast「不出视口」半边断言缺位；三处 raw SQL 手种夹具；`doc_dialog` 箭头缺席兜空。
- Goal 5：文档弹窗读盘、图片解码、mermaid 首次渲染、集成页卡片扫描、MCP 详情读盘均在 UI 线程；技能/专家列表每帧克隆整表；`common → catalog` 与 `common → studio_read` 两条反向边补 lint。
- 新增改动文件：`common/status.rs`、`diagrams/mod.rs`、`pages/project/spec_detail/dialogs.rs`、`tests/visual/scenarios/{theme_components,wire,list_capacity,doc_dialog,commit_detail,skills}.rs`、`tests/visual/scenarios/support.rs`、`tests/visual/fixtures.rs`。

模块级循环（catalog ↔ common、studio_read ↔ common）的拆解、UI 内手写 SQL 与 emit 前缀契约、读缓存失效，属结构性改动，另立 spec 承接，本批只落 lint。

## 修订（2026-12-25 晚，并入三位专家的同类排查）

- Goal 1 新增：f439eb91（Bug 状态兜底谎报「已关闭」）、ab1b6d47（状态词本地副本）、1a012693（弹窗宽度五档字面量无视口保护）、63e78230 扩为四个点位；新增三条 ast-grep（title 禁 .id、状态词字面量仅限 labels.rs、`_ =>` 兜底必须「未知状态」）。
- Goal 3 扩为 73120bbc 全量：DetailDialogData 12 处 + TransitionDialogData 7 处 + 页面内联 DetailPill/Row。
- Goal 4 新增：30851fc8（toast/弹层画面零断言、bounds.json 零消费）；bef4fd23 扩为 health_check 六条盲区。
- Goal 5 改名「共享层依赖方向与评审遗留」：89a586b8 扩为 ViewScope / studio_read / 兄弟页面三处反向依赖 + lint；0a3a49d4 移交 capability-scope/fix-7（与 4835ce54 渲染期同步读盘同修）。
- 评审另建议的 `capability-page-shared-shell`（技能/专家页删除与安装弹窗、note 面板、编辑条抽公共框架）体量大，待裁决是否独立成 spec，暂不纳入。
## 裁决记录

- 2026-12-26 用户批准改动受保护目录 `lints/`：本 spec 全部 ast-grep 规则（title 禁 .id、状态词字面量仅限 labels.rs、`_ =>` 兜底必须「未知状态」、DetailDialogData / TransitionDialogData 字面量归属、catalog.rs 与 common/ 禁引 crate::pages）可直接落地，按 lints/AGENTS.md 流程登记并补 test 正反例。
- 2026-12-25 用户裁决并入 G1：45248af5（流转弹窗正向边不显示说明块、核验结论字可读）、106e528c（状态 chip 紧跟标题右侧，标题过长省略，chip 不与关闭键相贴，补 bounds 断言）。

## 设计引用

流程与交互口径见 `docs/design/flow-and-interaction.md`（横切约定；旅程 B 的弹窗与证据）；页面布局以 `.forge/specs/forge-studio/design/ui-design.md` 为正本。
