# bug-paydown-4 架构与边界面设计

```yaml
spec: bug-paydown-4
面: 架构与边界
范围: Goal 1 / 3 / 4 / 6（读面与聚合口径）/ 7（harness 增量）/ 10
基准: .forge/docs/architecture.md、crates/forge-ui/AGENTS.md、lints/README.md、ui-design.md §8 第 11–20 条（已裁决，不重议）
日期: 2026-12
```

总原则：本批全部改动落在 forge-ui 现有三层内——`shell.rs`（壳）、`common/`（共用件）、`pages/`（页面）——不新增 crate，不动内核（forge-spec / forge-task 只读）。依赖方向维持 `pages → common → 内核读面`，页面互不 import 由既有 ast-grep 规则 `forge-ui-page-no-cross-import`（lints/rules/forge-ui-page-no-cross-import.yml）守住。

```mermaid
flowchart TB
    subgraph shell["shell.rs（Studio）"]
        ST[TreeRailState 持有<br/>sidebar_width / rail 宽度状态]
    end
    subgraph common["common/"]
        LBL[labels 显示词表]
        WIDGETS[widgets/: 任务详情浮层、连线卡片、对话框壳]
        WIRE[wire.rs: TreeRailState]
    end
    subgraph pages["pages/project/"]
        OV[overview] --> WIRE
        LD[ledger] --> WIRE
        MS[milestone] --> WIRE
        RM[roadmap_xray] --> WIDGETS
        SD[spec_detail] --> WIDGETS
        OV & LD & MS & RM & SD --> LBL
    end
    ST --> WIRE
    KERNEL[forge-spec / forge-task 读面] -.只读.-> common
```

---

## Goal 1 项目选中即装载、换页不重建左树

### 落点

- 改：`crates/forge-ui/src/shell.rs`（Studio 结构体 shell.rs:108-128，`select_project_default` shell.rs:319-326）
- 改：`crates/forge-ui/src/common/wire.rs`（TreeRailState wire.rs:320-432，不新增类型，只补壳层装配所需回调）
- 改：`crates/forge-ui/src/pages.rs`（PageSeed pages.rs:118 增加树引用字段）
- 改（删页面侧构造）：`pages/project/overview.rs:2688`、`ledger.rs:1174`、`milestone.rs:1203`、`roadmap_xray.rs:1797`、`spec_detail.rs:624` 五处 `TreeRailState::new(TreeRailModel::default(), …)` 与各自的 `load_tree_rail` 调用（overview.rs:531、ledger.rs:488、milestone.rs:260、roadmap_xray.rs:803、spec_detail.rs:630）
- 不改：`tree_source.rs`（load_tree_rail tree_source.rs:51、nav_target tree_source.rs:33 保持为页面侧数据模块）

### 结构

- **谁持有**：Studio 新增字段 `rail: Option<Entity<TreeRailState>>`。惰性创建：`select_project_default` 在设置 `project_key` 后创建一次（或 Studio 装配时创建空模型实例），此后项目切换只 `set_model`（wire.rs:367），实体不重建——折叠/展开集合（wire.rs:323-324）与树实体身份跨页、跨项目切换保持。
- **何时装载**：`select_project_default` 清 `views`（shell.rs:321）的语义不变——清的是页面视图，树在 Studio 上天然幸存。装载触发点在壳层：`select_project_default` 里 `cx.spawn` 后台调 `load_tree_rail(&reader, &key, sink)`，完成后 `rail.set_model(model, cx)`。这同时修 3afaeee2：启动默认选中与切项目后，页面视图由 `view()`（shell.rs:424-443）在下一帧重建时从共享 rail 取实体，主区数据由各页既有的挂载读径读「当前 project_key」，不需再点页面行。
- **页面接线**：PageSeed 增加 `rail: WeakEntity<TreeRailState>`（`view()` 组装 seed 时填入）。页面挂载只做两件事：① 布局里渲染该实体（不再自建）；② 按当前选中对象调 `set_selected`（wire.rs:385）回填高亮。行点击回调在壳层装配一次：`on_row_click = nav_target(key) → Studio::navigate`（shell.rs:406），页面侧不再各自装配 RowClickHandler。
- **读失败与重试**：壳层装载失败时模型带 `read_failed` 标记（既有 tree_source 返回 `Result` 语义不变），`on_retry`（wire.rs:374）在壳层装配为「重跑同一次 spawn 装载」。`forge-ui-tree-rail-set-model` 规则的守卫面随之自然满足：壳层 set_model 是唯一装配点。

### 依赖方向

shell → wire + tree_source（数据模块）；pages → 只经 seed 拿 WeakEntity，不 import 彼此。删除五处页面构造后，`load_tree_rail` 的调用数在页面挂载路径为 0（AC 的集成断言面：导航前后 rail 实体同一 + 页面挂载零调用，在 shell/views 层计数）。

### AC 对应

Goal 1 两条 AC 全覆盖；「树根 bounds 跨页一致」由走查场景断言（tests/visual/scenarios/tree_rail.rs 增补导航步骤）。

---

## Goal 3 common 显示词表 + lint

### 落点

- 新：`crates/forge-ui/src/common/labels.rs`（词表与映射函数；mod.rs 导出）
- 改：`crates/forge-ui/src/common/status.rs`（既有 objective_variant/status.rs:10、spec_variant/status.rs:21 保留为配色函数；label 取值改走 labels.rs，`history_status_pill` status.rs:66 的兜底「原值直渲」分支 status.rs:79-82 收掉）
- 改：`lints/rules/` 新规则文件 + `lints/rule-tests/` 同名正反用例；`lints/README.md` 新增登记小节
- 接线面（页面侧消费，不在本节展开实现）：spec_detail 页首/右栏、弹窗标题行（common/dialogs.rs `detail_title_row` dialogs.rs:862）、台账/概览列表行

### 结构

- **类型与签名形态**：词表不新建枚举——内核枚举已带中文（SpecStatus::label 等 forge-spec/src/machines.rs:48、71、93），且内核不再改。common 侧以「页面侧 From 映射」承接：
  - `impl From<SpecStatus> for StatusLabel`、`From<TaskStatus> for StatusLabel`、`From<ObjectiveStatus> for StatusLabel`（StatusLabel 为 common 内轻量展示值：`label: &'static str` + `variant: PillVariant`，与 HistoryPill status.rs:66 同构）；
  - 字符串原文（读面回传的 `&str` 状态）经既有 `spec_status_of` / `objective_status_of`（status.rs:31、52）反查后再映射，查不到不再落原值，落中性「未知状态」词；
  - 标识/时间/事件名（b8c74d6c）：`executor_label` 复用 forge-dispatch 会话身份表（architecture.md「会话身份规则」），uuid 降为次要信息由调用方排版（词表只出「行首主标识」），时间走本地短格式纯函数，中文事件名用 `match` 常量表。全部 `#[must_use] pub fn`，单元测试覆盖全部分支（AC 的 function 验证面）。
- **From 放哪**：全部在 `common/labels.rs`——forge-ui 是「页面侧」，内核不感知；这满足「不进内核」且不违反依赖白名单（forge-ui 已登记依赖 forge-spec / forge-task / forge-dispatch，lints/README.md「依赖边调整」节）。

### lint 规则

- **规则 id**：`forge-ui-no-raw-status-display`（lints/rules/forge-ui-no-raw-status-display.yml）。
- **匹配形态**（ast-grep，守卫面 `crates/forge-ui/src/**` 非测试源码）：
  1. 状态原值字符串字面量（枚举值集合：`draft`/`awaiting_approval`/…/`pending`/`blocked`/…）出现在显示文案构造位（`.child(…)` / `SharedString::from` / `format!` 实参）即报；
  2. 名字匹配 `*status*` / `*state*` 的变量/字段直接作为文案实参即报；
  3. 对内核状态类型（SpecStatus / TaskStatus / ObjectiveStatus 等）做 `{status:?}` Debug 直渲即报。
- **已知漏报面（登记 lints/README，review 兜底）**：改名后的变量携带原值、自定义 `Display`/`to_string` 包装、跨变量中转后字面量形态消失——与 README 既有各规则「已知漏报面」登记格式一致（参照 forge-ui-tree-rail-set-model 节 lints/README.md:84-89）。

### AC 对应

Goal 3 全部六条 AC：词表与函数（AC1、AC5 单测面）、胶囊接线（AC2）、标题行（AC3）、lint（AC4）。

---

## Goal 4 同一对象同一张卡、同一个弹窗

### 落点

- 新：`crates/forge-ui/src/common/widgets/task_detail.rs`——任务详情浮层自 `pages/project/task_dialog.rs` 下沉（`task_dialog` 构造 fn task_dialog.rs:596、`TaskDialogLinks`、`TaskDialogState` 整体迁移；task_dialog.rs 删文件）
- 改：`crates/forge-ui/src/common/widgets/wire_card.rs`（新）——泳道卡片与 AC 连线任务卡片共用的连线任务卡组件，泳道 views/swimlane.rs 与连线 views/aclink.rs 改为共同引用
- 改：`lints/rules/forge-ui-page-no-cross-import.yml`——删 ignores 里的 `**/task_dialog.rs` 条目与 rule 里的 `task_dialog` 豁免段
- 改：`common/widgets/description.rs`（markdown_block description.rs:183、frontmatter_table，已在 common）——文档序列弹窗已是调用方（dialogs.rs:816），本批补 frontmatter 表格化接线
- 接线：roadmap_xray.rs 经 `common::widgets::task_detail` 打开任务浮层；Roadmap/Milestone 对话框标题行走 Goal 3 词表

### 结构

- **页面互不 import 的 lint 下共用件放哪**：一律 `common/widgets/`。判定标准沿用 lint 规则的 note：被两个以上页面消费的组件进 common，页面只经 `crate::common::widgets::…` 引用；`*_data.rs` / `tree_source.rs` 这类数据模块留在 pages 根（规则已放行）。任务浮层的打开状态（task_dialog_target）留在所属页面实体上（spec_detail.rs:114 现状），common 只承接「给定 card + links → Dialog」的纯构造，不持有页面状态——common 不反向依赖 pages。
- **共用卡组件**：连线任务卡（首行 标题…状态胶囊、次行 专家·可读信息）做成一个构造函数，swimlane 与 aclink 传各自的行数据装配器；结构守卫用 ast-grep 断言两处引用同一组件名（AC 的 chore 验证面，可并进 Goal 3 新规则文件或独立 `forge-ui-wire-card-single-source.yml`）。

### 依赖方向

pages（roadmap_xray、spec_detail/views）→ common/widgets → common/labels（Goal 3）。`pages/project/mod.rs:13` 的 `pub mod task_dialog;` 删除。

### AC 对应

Goal 4 的 d7bdd03c（结构两条）、e5c4cdb3（结构条）、8ef28c91、15f9ef2c、13a2e4c5 直接落点；其余为页面接线，形态由 ui-design §4.6 已裁决结构承载。

---

## Goal 6 的读面与聚合口径

### 落点

- 新：`crates/forge-ui/tests/read_aggregation.rs`（集成测试，internal-api）
- 夹具复用：`tests/visual/fixtures.rs` 的预置库装配 + `tests/support/project_seed.rs`；读面入口 = `studio_read.rs`（唯一共享连接豁免根）与 `shell_counts.rs`
- 37cf9712 核实记录：登记在 bug 台账（对 37cf9712 的 bug 卡追加修订，含查询证据），不在源码

### 结构

- **聚合口径怎么钉**：一个夹具库，四类读面各取一次、断言同数：
  1. 壳计数 `load_shell_counts` / `shell_project_counts`（studio_read.rs）；
  2. 左树模型 `load_tree_rail` → TreeRailModel 各节点计数（tree_source.rs:51）；
  3. 概览区块读面（overview_data.rs）；
  4. 导航徽标（壳计数的 pending）。
  断言写成「同一夹具下四处对同一对象（如某 spec 的开放 bug 数、某 roadmap 的 milestone 数）相等」的对照式断言，而不是各写各的期望值——口径漂移时测试红在对照处，能直接指出哪两个读面分叉。
- **页面稳态一致**（c40052ec 页面条）归走查：场景里先 `settle_when` 等全部区块收敛（Goal 7 机制），再一条端际断言各区块计数一致 + 时间线翻页后首行文本变化。
- **37cf9712 核实记录形态**：台账 bug 卡修订一条，字段含——核实日期、库查询方式（SQL/工具调用原文）、查询结果（承接产品 AC 行数、修订记录有无）、结论分支（页面读面与库一致 → 修页面；库内不存在 → 改判数据缺失并附证据）。两分支按实际库况取其一，核实记录本身无条件存在；集成测试夹具按核实后的真实库形态造数据（AC 的 internal-api 验证面）。
- 718923e7（壳计数失效重读）沿用既有 `tests/shell_counts_invalidation.rs`，无新落点。

### AC 对应

c40052ec 两条、37cf9712、9（Goal 9 的 5af4afde ③ 计数一致断言同夹具复用本测试文件）。

---

## Goal 7 的 harness 增量

### 落点

全部在 `crates/forge-ui/tests/visual/harness.rs` 与入口 `tests/visual_walkthrough.rs`，产品源码零改动。

### 结构（各放哪个函数）

| AC | 机制 | 放哪 |
|---|---|---|
| a0e7d7ca ① hash 比对 | `snapshot()`（harness.rs:559）内对 `render_to_image` 结果算字节 hash，按 (scenario, name) 记入本场景槽；同场景内第二次同 hash → `record_failure` 报「字节相同截图」并计入失败清单（`run` harness.rs:818 末尾统一判红）。场景内记录在 `run_steps` 开始时清空（复用 take_recorded_failures 模式 harness.rs:891） | harness.rs `snapshot()` |
| a0e7d7ca ② 收敛等待 | 机制已齐：`settle_when`（harness.rs:116）/ `settle_stable`（harness.rs:136）/ `sample_when`（harness.rs:126），超时即 Err→failures.md（settle harness.rs:760）。本批是**纪律面**：弹窗/弹层/toast/页面场景的 `Snapshot` 步骤前必须插 settle 步骤；机械兜底 = hash 比对（同帧即说明没等到稳态）+ `snapshot()` 里若 bounds 旁表与上一帧相同且场景标记为弹层类则告警 | 场景文件 + harness.rs `snapshot()` |
| 健康度核对 | 新增 `harness::health_check(&out, &scenarios)`，在 `main()`（visual_walkthrough.rs:135）的 `write_index`（visual_walkthrough.rs:159）之前调用：① 场景数 = `scenarios::all()` 长度对 `scenarios/*.rs` 源码 `Scenario {` 出现总数的核对（读源码目录计数）；② 每场景输出目录有新时间戳 PNG（比对本轮运行时间）；③ 每场景至少一条断言类步骤（ExpectState / ProbePixel / ExpectWidth / Settle+闭包断言 / probe! 闭包），不足即 `record_failure` 使全量红 | 新 fn + visual_walkthrough.rs main 接线 |

### 依赖方向

harness 自包含于测试目标；`write_failures`（harness.rs:866）格式不变，57f8d045 的失败清单对照流程不受影响。

---

## Goal 10 分栏可拖动的壳层机制

### 结论：一套机制（gpui-kit `resize_handle`），三个持有者，不下沉新抽象

gpui-kit 已提供可拖动分栏机制：`resize_handle` + `HandleEdge`（shell.rs:13 已引入）。三处差异只在「宽度状态由谁持有」，不在机制：

| 目标 | 状态持有者 | 落点 |
|---|---|---|
| 对话框（31457423） | 对话框自身（gpui-kit `Dialog`） | 对话框壳统一收口在 `common/widgets/dialog.rs`：新增一个共用壳装配函数（标题栏挂拖动、左右缘挂 `resize_handle(Horizontal)`，最小宽度常量），`common/dialogs.rs` 三个构造（doc_sequence_dialog dialogs.rs:328、detail_dialog dialogs.rs:904、transition_dialog dialogs.rs:1262）与 Goal 4 下沉后的任务浮层全部经它装配——这是「共用对话框壳一处实现」的唯一落点。若 gpui-kit Dialog 缺拖动钩子，按知识库既定路径给 vendor 包打补丁（forge/ui·crate-git-apply 条目：以发布包为底、`--directory` 从根打），补丁结论沉淀回知识库 |
| 导航栏（b0927c0f） | Studio（`sidebar_width` / `nav_collapsed`，shell.rs:114-115） | 机制已存在：`drag_sidebar_width`（shell.rs:445）+ `apply_sidebar_width`（shell.rs:61，含收起阈值）+ `expand_sidebar`（shell.rs:76）。本批增量 = 收起态（48px）下拖右缘：阈值之下继续拖 → 越过 `SIDEBAR_MIN_WIDTH` 经 `expand_sidebar` 拉宽展开；纯壳层改动 |
| 项目树 / 右栏（b828d817） | `TreeRailState.rail_width`（wire.rs:330，`set_rail_width` wire.rs:393 已有响应式收窄）；右栏对称新增一个宽度字段挂在所属页面或 Studio | Goal 1 把 rail 上收到 Studio 后，「会话内跨页保持」自动成立（宽度随实体幸存）。分隔线在页面布局层挂 `resize_handle`，拖动调 `set_rail_width`；右栏同法。不下沉通用 Splitter 组件——两处调用 + 状态归属不同，抽抽象反而增加边界 |

三条互不新建模块；唯一新增共用物是对话框壳装配函数（消费者 >2，符合下沉判据）。

### AC 对应

Goal 10 三条 AC；走查断言用既有 `Step::DragBy`（harness.rs:51）+ bounds 旁表（bounds_document harness.rs:529）。

---

## 补：Goal 9 范围——台账「修复方式」列的取法与读面落位

- **取哪个字段**：`fix_approach`。台账行类型是 `forge_project::BugRow`（crates/forge-project/src/repos.rs:86，字段 repos.rs:101 `pub fix_approach: Option<String>`），列表查询已随行返回该列（repos.rs:155 的列清单含 `fix_approach`）。**不用 `close_reason`**——那是 BugOutcome::Unresolved / 关闭路径的原因字段（crates/forge-project/src/service.rs:1045-1061 的二选一校验：fixed 要求 fix_approach、unresolved 要求 close_reason），语义是「未解决原因」而非修复方式；两者是互斥的结案字段，列只取 fix_approach。
- **读面是否要改**：不要。forge-ui 读面零改动——`ledger.rs:118` 的 `rows: Vec<BugRow>` 已携带字段；本批只在表格列装配处（ledger.rs:126 `columns_count` / ledger.rs:141 一带的 `Column::new` 序列）新增一列，单元格取 `row.fix_approach`。
- **空值形态**：`None` 或 `Some("")` 均按未填写渲染「—」（与 common/dialogs.rs `bug_sections` 的空串过滤口径一致，dialogs.rs:1667、1672——内核写入侧已 trim（service.rs:906），但存量行可能有空串，显示侧统一过滤）。有则显原文、截断悬停全文（75354c4b 的 AC 口径）。
- **依赖方向**：forge-ui → forge-project 读面，无新读面入口、不动内核。

## 补：ui-shape.md §0.4 分栏最小宽度建议值与源码核对

| 建议值 | 源码既有 | 裁定 |
|---|---|---|
| 项目树 ≥200 | 默认 `TREE_RAIL_WIDTH = 224.`（common/wire.rs:44），响应式收窄下限 `RAIL_NARROW_WIDTH = 200.`（pages/project/overview.rs:69） | **一致**——200 已是现有响应式下限，Goal 10 把它固化为拖动最小宽度常量（挂在 wire.rs，与 TREE_RAIL_WIDTH 同处） |
| 右栏 ≥260 | `INSPECTOR_WIDTH = 310.`（overview.rs:70、spec_detail.rs:86，现为固定宽） | **不冲突**——310 固定宽下 260 无约束力；Goal 10 右栏改可拖时以 260 为新增最小值，默认仍 310 |
| 导航收起 ≥48 | `SIDEBAR_COLLAPSED_WIDTH = 48.`（shell.rs:48） | **一致** |
| 导航展开 ≥180 | `SIDEBAR_MIN_WIDTH = 54.`、默认 `SIDEBAR_DEFAULT_WIDTH = 168.`、上限 `SIDEBAR_MAX_WIDTH = 320.`（shell.rs:45-47） | **不一致，以源码为准**——展开域是 [54, 320]、默认 168（< 180）；180 不采纳，b0927c0f 的拖动实现沿用 `apply_sidebar_width`（shell.rs:61）的既有钳制，不引入 180 下限 |

---

## 实施顺序与依赖

```mermaid
flowchart LR
    G7["Goal 7 harness 增量"] --> G3["Goal 3 词表+lint"] --> G4["Goal 4 共用件下沉"]
    G3 --> G1["Goal 1 左树上收"]
    G1 --> G10["Goal 10 分栏"]
    G4 --> G10
    G1 --> G6["Goal 6 聚合口径钉住"]
```

1. **Goal 7 先行**：hash 比对与健康度核对是其余目标走查证据的可信度前提（a0e7d7ca 未修前弹窗截图不可作证据）。
2. **Goal 3 次之**：词表是各页接线的前置（Goal 4 卡片状态胶囊、Goal 1 树内无涉但弹窗标题行有涉）；lint 规则在词表接线完成后落地，避免误报存量。
3. **Goal 1**：结构改动最大（五处页面删构造），先于 Goal 10（rail 宽度持有者变更）与 Goal 6（树计数是聚合断言的一路）。
4. **Goal 4**：依赖 Goal 3 词表；task_dialog.rs 删除会同时收 lint 豁免，须与 Goal 3 的 lint 落地同批验证 `ast-grep scan` 无死豁免。
5. **Goal 10**：依赖 Goal 1（rail 上 Studio）与 Goal 4（对话框壳要覆盖下沉后的任务浮层）。
6. **Goal 6 最后**：聚合测试要在 Goal 1/4 改动稳定后钉口径，避免夹具跟着结构改动重写；37cf9712 核实记录（台账修订）随时可做，不阻塞代码面。

各目标内部仍按 `crates/forge-ui/AGENTS.md` 交付顺序执行（check → 单场景走查 → 秒级项 → gate --changed → 提交）。
