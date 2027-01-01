# 提交详情 UI 设计：提交 pill 与提交详情弹窗

```yaml
spec: studio-commit-detail
scope: Goal 1（提交 pill 与证据行/台账接入）与 Goal 3（提交详情弹窗）共 12 条 ui AC
设计正本: .forge/specs/forge-studio/design/ui-design.md（§5 状态词表）
组件事实源: Z:\project\github\gpui-kit\crates\component\src\diff\mod.rs、crates/kit/tests/integration/diff.rs
走查口径: crates/forge-ui/AGENTS.md、crates/forge-ui/tests/AGENTS.md
用户裁决: Diff 视图尽量采用组件原生，Split 模式；文件头、折叠按钮、统计、状态字、二进制提示、截断呈现全部零覆写；仅定制弹窗宽度与容器高度
```

弹窗状态机（四态 + 文件折叠态）：

```mermaid
stateDiagram-v2
    [*] --> Loading : 点击提交 pill
    Loading --> Loaded : 读面返回（同一哈希）<br/>默认全部文件收起
    Loading --> CommitNotFound : typed 错误：哈希不在工作区根
    Loading --> ReadFailed : 其余读取失败
    Loaded --> Loaded : 文件头 collapse-file 展开/收起（可多文件同开）
    Loaded --> Loading : 弹窗内切换哈希（generation+1，旧结果作废）
    CommitNotFound --> Loading : 重试入口同 pill 点击
    ReadFailed --> Loading : 「读取失败，请重试」点击重试
    Loaded --> [*] : Esc 关闭
    CommitNotFound --> [*] : Esc 关闭
    ReadFailed --> [*] : Esc 关闭
```

---

## 1. 提交 pill（Goal 1 AC1-4）

### 视觉与形态（AC1）

- 形态沿用既有 `named_pill(Gray)` 等宽：`Tag::secondary().outline()`，等宽字体（`cx.theme().mono_font_family`）、11px，与 `tier_chip` / `chip_file` 同口径；**不新增图标、不新增颜色变体**。
- 文本固定为完整哈希前 8 位（`&commit[..min(8, len)]`，现状 evidence.rs:263 已如此截取，保留）。
- 默认态：Gray pill 原样（现状视觉逐位一致）；**悬停态**：出 gpui-kit `Tooltip`，内容为完整哈希（`Tooltip::new(full_hash).build(window, cx)`，integration_page.rs:519 同款用法；不套 `ink_tooltip`，pill 无既有墨底覆写先例）。
- 点击态：pill 外包 `Button::xsmall().ghost()`（evidence.rs:242 任务 pill 同款包裹形态），`on_click` 上抛「打开提交详情」请求到页面实体，pill 自身无内联态样式。

### 共用落位（AC4）

- 新函数 `commit_pill(id, cx, full_hash) -> AnyElement`（内部：ghost Button + Gray 等宽 pill + tooltip + on_click 回调参数注入），落 `crates/forge-ui/src/common/widgets/tag.rs`（PillVariant / pill 所在文件）；回调经参数注入，common/ 不接页面类型（forge-ui-page-no-cross-import）。
- 读面类型（提交详情视图、typed 错误）只在 crate 根 `lib.rs` `pub use` 暴露，页面模块不经内部路径引用（forge-ui-no-kernel-internal-path）。
- 现状 `spec_detail/helpers.rs::named_pill` 保留不动（门禁/债务 pill 仍用）；证据行提交处改调 `commit_pill`。

### 两处接入（AC1/AC2）

- 证据行：`spec_detail/evidence.rs:266` 的 `named_pill("sd-ev-commit-{row_key}")` 换 `commit_pill("sd-ev-commit-{row_key}", …)`，元素 id 不变，落位与「提交」label 相对位置逐位一致。
- bug 卡浮层：`common/dialogs.rs::bug_meta_rows:1641` 的「提交哈希」`DetailValue::Text` 改 `DetailValue::LinkPill { variant: Gray, text: 前8位, on_click }`（dialogs.rs:619 已有该变体，回调只发打开弹窗请求）。

### 无 commit_hash（AC3）

- 不渲染任何 pill（现状 `filter(|c| !c.is_empty())` 保留）；走查断言 `try_find` pill 无命中且相邻「任务」label（`sd-ev-lbl-task-{row_key}`）在场。

## 2. 提交详情弹窗结构（Goal 3 AC1，内容区 = gpui-kit Diff Split）

落 `common/dialogs.rs`（与 doc_sequence_dialog 同文件），独立装配函数，复用 `dialog_header_row` 与既有视口常量口径：

- **标题区不变**：主标题 = 提交标题（一行截断，tooltip 全文）；meta kv 行（12px，label muted / 值 tx2，dialogs.rs:358 `meta_kv` 同款）：完整哈希（等宽 + clipboard 复制按钮）· 作者 · 时间。
- **内容区 = `component::diff::Diff`（Split 模式）**：`state.set_mode(DiffMode::Split)`；多文件共享组件自有的一个虚拟化列表，每文件一个文件头，展开后左右两栏（旧/新）。应用侧持有 `Entity<DiffState>`（多文件共用一个 state），patch 文本经读面 unified diff 喂入 `DiffFile` 解析。**文件头零覆写**：不加 prefix 字母、不自绘 caret、不覆写统计，用组件默认渲染（`file_header_bar`）。
- **宽度口径**：Split 两栏各含行号 gutter，800 宽下每栏仅 ~380px、代码列过窄 → **弹窗加宽到 1200**（与 doc_sequence_dialog:523 同宽、同一 max_w = 94vw 常量），`split_ratio` 默认 0.5 不动（各栏 ~590px）；长行横向滚动（`soft_wrap` 默认 false），两栏同步横滚（组件原生行为，不覆写）。
- **有界高度**：组件自持滚动、必须有界高度（mod.rs:224 契约；story 用 `h(rems(32.))`）。容器高 = `min(px(640.), viewport.height × 0.8 − 190).max(px(120.))`（沿用 doc_sequence_dialog:345 的 80vh 视口公式），`Diff` 上 `.h(容器高)`。
- 关闭：Esc 关闭弹窗回原页（浮层宿主，不裁切）；四态分叉见 §3。

## 3. 四态文案与形态（Goal 3 AC4/AC8/AC9/AC10）

| 态 | 触发 | 形态 |
|---|---|---|
| 骨架屏加载 | 读面 Task 未返回 | 内容区渲染 `Skeleton`（gpui-kit，kpi.rs:172 同款）占位行 ×5；标题区已知的短哈希可先行显示 |
| 空态 | 无变更文件 | 内容区一行中性文案「该提交没有变更文件」（muted 色，不渲染 Diff 组件） |
| 提交不在场 | typed 错误：工作区根下无此提交 | 内容区文案「当前工作区找不到该提交 {前8位}」 |
| 读取失败 | 其余 typed 错误 | 文案「读取失败，请重试」，「请重试」为可点动作（ghost Button，id 见 §7），点击重发同一哈希请求 |

- 三种终态文案互相可区分；不吞错、不以空态冒充失败（forge-ui AGENTS.md 读线程纪律）。

## 4. 文件头原生形态与折叠（Goal 3 AC2/AC5）

**零覆写**，文件头用组件默认 `file_header_bar`（mod.rs:1517）原样：

- 内容序：折叠按钮（组件自有 ghost Button，id `collapse-file`，ChevronRight/ChevronDown 随折叠态切换）→ 路径（R 显示 `旧 → 新`，mod.rs:1531）→ `+{additions} −{deletions}` 统计（`change_statistics`，`−` 为 U+2212）→ 组件 i18n 状态字：新增 `Diff.AddedFile` / 删除 / 重命名 / 复制显示，**修改不显示**（mod.rs:1541-1548）。状态词表并入 ui-design §5 时以组件状态字为准（中文化由 gpui-kit i18n 提供）。
- **默认全部收起**：装配 Loaded 数据后一次调用 `state.set_all_files_collapsed(true, cx)`（state.rs:804，一次 rebuild，勿逐文件 `set_file_collapsed`）。
- **折叠/展开交互**：点组件 `collapse-file` 按钮逐文件 toggle（组件内部调 `toggle_file_collapsed`）；多文件可同时展开；收起只留文件头一行。
- 走查锚：组件行包裹 `("diff-file", index)` 命名空间，折叠按钮经 `within(("diff-file", ix)).click("collapse-file")` 定位（kit integration diff.rs:530-537 同款写法）；展开态以栏内 `("old", 0)` / `("new", 0)` 的 `source` 在场断言（diff.rs:209-210 同款）。

## 5. 虚拟化滚动、二进制与截断（Goal 3 AC3/AC6/AC7）

### 虚拟化滚动（AC3）

- 文件清单与展开内容同在组件自有虚拟化列表（`list(scrollbar, …)`，多文件共享），**无应用侧「展开更多」窗口化、不引入 CHILD_BATCH**；走查断言：滚到底（`settle_when` 读 `DiffEvent::Scrolled` 或列表 offset）后末尾文件头在场可点。

### 二进制文件（AC6）

- 读面保留 `Binary files … differ` 行（Goal 2 AC5），解析后该文件无 source rows，组件展开后显示 **notice 行默认文案**（i18n `Diff.BinaryChanges`），不显示 diff 行——**零覆写**，不用 `Diff::notice` 自定义文案。
- 可展开（组件默认折叠按钮行为不变），展开后只有提示行；走查断言：展开后 notice 行在场且 diff `source` 行无命中。

### 截断标记（AC7）

- 读面超限截断时在 patch 末尾附加一行标记文本（Goal 2 AC5 约定，由 internal-api 定型），组件按普通行原样呈现——**视图零定制**即满足「显示组件默认截断标记」；走查断言该标记行文本在场。

## 6. Split 两栏呈现开关（Goal 3 AC5）

| 项 | 取值 | 理由 |
|---|---|---|
| 行号 | `line_number` 默认 true，**遵组件默认** | AC 明示带行号 |
| 语法高亮 | `syntax_highlight` 默认 true，**遵组件默认** | AC 明示语法高亮 |
| 红绿行高亮 | `change_background` 默认 true、`change_indicator` 默认 Signs，**遵组件默认** | 组件主题化红绿即既有口径，不另调色 |
| hunk 分隔 | `hunk_separator` 默认 Metadata（`@@ …` 头），**遵组件默认** | 与 unified patch 原文一致 |
| 分栏比例 | `split_ratio` 0.5，**遵组件默认** | 宽 1200 下两栏均衡 |
| 未变更行折叠 | 组件默认 disclosure 上下文行展开按钮原样保留 | 不做应用侧折叠 |

- 增删配色纪律：diff 行内的红绿是组件 diff 语义色（同既有增删计数同色相原则），不入 ui-design §5 状态词表染色约束；文件头状态字为组件 i18n 中性小字（mod.rs:1577 muted_foreground）。

## 7. 走查元素 id 清单（对照 AC）

组件内元素行级 id 带 `("diff-file", ix)` 行包裹命名空间，走查用 `window.within(("diff-file", ix))…` 定位（kit integration diff.rs 同款）；下表列可断言锚。

| 元素 id / 锚 | 对应 AC | 断言 |
|---|---|---|
| `sd-ev-commit-{row_key}` | G1-AC1 | pill 在场，文本 = 前 8 位；点击打开弹窗 |
| `sd-ev-lbl-commit-{row_key}` | G1-AC1 | 「提交」label 在场 |
| bug 卡 `bug-commit-pill` | G1-AC2 | pill 在场且文本前 8 位；点击开同一弹窗 |
| （无 commit 行）`sd-ev-lbl-task-{row_key}` | G1-AC3 | `try_find` 提交 pill 无命中且该 label 在场 |
| 质量门 lint | G1-AC4 | no-cross-import / no-kernel-internal-path 通过 |
| `cd-dialog` | G3-AC1 | 弹窗在场；`cd-hash` / `cd-title` / `cd-author` / `cd-time` 逐项在场 |
| `cd-diff`（Diff 根）+ `within(("diff-file", ix))` | G3-AC2 | 文件头：路径（R 行含 `旧 → 新`）+ `+N −N` 统计 + 组件状态字在场；字节序 |
| `cd-diff` 虚拟列表滚动 | G3-AC3 | 滚到底后末尾文件头在场可点（无「展开更多」行） |
| `cd-empty` | G3-AC4 | 文本「该提交没有变更文件」 |
| `("diff-file", ix)` + `collapse-file` | G3-AC5 | 默认收起（`within` 内 `try_find("source")` 无命中）；点击展开后 `("old", 0)` / `("new", 0)` 两栏 `source` 与行号在场；再点收起无命中；多文件可同开 |
| `("diff-file", ix)`（二进制文件） | G3-AC6 | 展开后 notice 行（`Diff.BinaryChanges` 文案）在场且 `source` 无命中 |
| patch 尾标记行 | G3-AC7 | 截断标记行文本在场（组件默认呈现） |
| `cd-not-found` | G3-AC8 | 文本「当前工作区找不到该提交 {前8位}」 |
| `cd-retry` | G3-AC9 | 「读取失败，请重试」在场且与 `cd-empty` / `cd-not-found` 互斥；点击重试 |
| `cd-skeleton` | G3-AC10 | 等待期在场；同哈希连点在途计数=1；切哈希旧文件头不回填 |

命名约定：弹窗内应用侧自绘元素一律 `cd-` 前缀 + `.test_support()` 且在 `track_focus` 之前；组件自有 id（`collapse-file`、`source`、`diff-body` 等）配合 `within(("diff-file", ix))` 作断言与点击锚。

## 8. 在途去重与旧结果不回填（实现者状态机简述）

弹窗宿主实体持三样：`current_hash`、`request_generation: u64`、`state`（Loading/Loaded/…）；Loaded 态另持 `Entity<DiffState>`。

1. 点击 pill（或重试）：哈希经 `validate_commit_hash` 归一化后与 `current_hash` 比较——**相同且 state == Loading → 忽略**（在途复用）；不同 → `generation += 1`，置 Loading，`cx.background_spawn` 发请求并捕获 generation。
2. 结果回流 UI 线程先比对 generation：不等 → 丢弃，不回填、不置终态；相等才写 state 并重建 `DiffState`（新哈希 = 新 patch 集，装配后 `set_all_files_collapsed(true)`）。
3. 失败按 typed 错误码分派：哈希不存在 → CommitNotFound；其余（非 git 目录 / git 不可用 / stderr / 超时 / 候选歧义）→ ReadFailed，均不吞错、不落空清单。
