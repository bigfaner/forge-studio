# Studio 执行队列管理：界面使用方式与交互设计

```yaml
spec: studio-schedule-manage
scope: 概览页多并行「执行队列」区块布局、Worktree 归属投影与冲突提醒、状态词表、同队列拖拽与按钮调序、一键复制、创建/加入/停止对话框、历史折叠区、错误态与 ui-design.md 同步口径
status: 设计稿
基准事实源:
  - .forge/specs/studio-schedule-manage/spec.md
  - crates/forge-ui/src/pages/project/overview.rs
  - crates/forge-ui/src/pages/project/overview_data.rs
  - crates/forge-ui/src/theme.rs
  - crates/forge-ui/src/common/labels.rs
  - crates/forge-ui/src/common/widgets/{clipboard.rs, states.rs, dialog.rs, tag.rs}
  - docs/design/flow-and-interaction.md
  - .forge/specs/forge-studio/design/ui-design.md
```

---

## 1. 交互全貌与状态流转

```mermaid
flowchart TB
    MOUNT["进入项目概览页 → 后台并行装载 project_schedule"] --> CHECK{"读面结果"}
    CHECK -->|"失败"| ERR["错误态：failure_bar + 重试按钮"]
    ERR -->|"点击重试"| MOUNT
    CHECK -->|"装载中"| SKEL["加载态：loading_skeleton (2 行)"]
    CHECK -->|"成功 · 0 条活跃队列"| EMPTY["空态：紧凑单行「未设置执行队列」+「创建队列」"]
    CHECK -->|"成功 · 1..N 条并行活跃队列"| OPEN["生效态：区块总头 (活跃数 + 新建队列)<br/>下方按 chain_id 独立展示每条并行队列子区"]

    EMPTY -->|"点击「创建队列」"| D_CREATE["创建/新建队列对话框 (无需选 Worktree)<br/>筛选实现中/已批准且未入任一活跃队列 · 多选拖拽定序"]
    OPEN -->|"区块总头「新建队列」"| D_CREATE
    OPEN -->|"单队列「加入队列」"| D_APPEND["加入队列对话框 (目标 chain_id)<br/>同筛选范围排除所有活跃队列项 · 拖拽定序追加队尾"]
    OPEN -->|"单队列「停止队列」"| D_STOP["停止队列确认框 (目标 chain_id)<br/>必填停止原因 · 明示仅停本队列不影响其他队列"]
    OPEN -->|"单队列一键复制"| CLIP["format_schedule_copy_text → 剪贴板<br/>含队列短 ID / Worktree(若有) / 当前执行与文档路径"]
    OPEN -->|"点击规格内容区"| NAV["OverviewEvent::OpenSpec (SpecView::AcLink)"]
    OPEN -->|"同队列未完成项拖拽 / 上移 / 下移"| W_REORDER["后台 reorder_chain(chain_id) (保留 done)"]
    OPEN -->|"单队列非末项「移出」"| W_REMOVE["后台 update_chain(chain_id, remove)"]

    D_CREATE & D_APPEND & D_STOP --> W_OP["后台写径 (schedule_inflight 防重入)"]
    W_REORDER & W_REMOVE --> W_OP

    W_OP -->|"成功"| OK["成功 toast (5s 自动隐藏) + reload_schedule"]
    W_OP -->|"失败"| FAIL["错误 Notification (autohide=false) · 保持原队列不变"]

    EMPTY -.存在历史时底部挂接.-> HIS["Collapsible「历史队列 (N)」(默认收起)"]
    OPEN -.存在历史时底部挂接.-> HIS
```

---

## 2. 概览页落位与四种互斥态

### 2.1 中画布落位与视觉层级

- **画布子项顺序**（严格对照 `overview.rs` `overview-canvas-scroll`）：
  1. `header`（`ov-project-header`）
  2. `strip`（KPI 五格）
  3. `decisions_card`（`ov-dec-card`，条件渲染：`!decisions.is_empty() || decisions_failure.is_some() || !loaded.decisions`）
  4. **`schedule_card`（`ov-schedule-card`）** — 紧随 `decisions_card` 之后、`spec_card` 之前
  5. `spec_card`（`ov-spec-card`）
  6. `bug_card`（`ov-bug-card`）
- **锚点保护**：`OverviewBlock::Decisions` 的 `block_index` 仍为 `2`，新增区块在其后插入，不破坏 KPI「待裁决」格的程序化锚点滚动。
- **容器令牌**：复用 `overview.rs` 中性卡片外壳（`amber = false`），保持单色安静，不与上方琥珀边框的「待裁决」卡争抢注意力：
  - 外框背景 `theme.popover`，边框 `1px theme.border`，圆角 `theme.radius_lg`
  - 区块总头底色 `head_surface()`（`#fafbfc`），下边线 `1px theme.border`，内边距 `py(8px) px(14px)`
  - 标题字号 `12.5px FontWeight::SEMIBOLD`（与 `card_title` 一致）

### 2.2 四种互斥态判定与呈现

按以下严格优先级互斥渲染，确保**加载中不闪空态、读失败不误报空态、不阻塞概览页其余区块**：

| 优先级 | 状态 | 判定条件 | 精确呈现 | 复用组件与元素 ID |
|---|---|---|---|---|
| 1 | **错误态** | `schedule_failure.is_some()` | 完整卡片壳：总头「执行队列」；卡体红点 + `读取失败：{原因短语}——` + 「重试」按钮；点击重试清空失败槽并触发 `reload_schedule` | `widgets::failure_bar`（`ov-failure-schedule`）+ `widgets::next_step_button`（`ov-retry-schedule`），对照 `FailureFace::{Kpi,Decisions,Specs,Bugs}` |
| 2 | **加载态** | `!loaded.schedule` | 完整卡片壳：总头「执行队列」；卡体 2 行骨架占位 | `widgets::loading_skeleton("ov-schedule-skeleton", 2)` |
| 3 | **空态（紧凑单行）** | `loaded.schedule && open.is_empty()` | 折叠为紧凑单行容器（`py(9px) px(14px)`，无独立总头与空体两层结构）：左「执行队列」（`12.5px Semibold`）+ `·` + 「未设置执行队列」（`12px muted_foreground`）；右「创建队列」按钮。若 `history` 非空，底部以 `border_t_1` 贴挂默认收起的「历史队列 (N)」 | `ov-schedule-card`、`ov-schedule-empty`、`Button("ov-schedule-create").xsmall().outline()` |
| 4 | **生效态（1..N 条并行队列）** | `!open.is_empty()` | 完整卡片壳：区块总头（标题 + `{N} 条活跃` + 右侧「新建队列」按钮）；主体纵向排列 1..N 个并行队列子卡（`p(10px) gap(10px)`）；若 `history` 非空，底部挂接默认收起的「历史队列 (N)」 | `ov-schedule-card`、`ov-schedule-create`、`ov-schedule-chain-{chain_id}` |

---

## 3. 多并行生效态布局、Worktree 归属与一键复制

### 3.1 区块总头与多队列子卡线框

```text
┌────────────────────────────────────────────────────────────────────────────────┐
│ 执行队列  2 条活跃                                                 [新建队列]  │
├────────────────────────────────────────────────────────────────────────────────┤
│  ┌──────────────────────────────────────────────────────────────────────────┐  │
│  │ #a1b2c3d4 · ⎇ wt-auth  1/3 已完成                [📋] [加入队列] [停止队列] │  │
│  ├──────────────────────────────────────────────────────────────────────────┤  │
│  │   ●   1.  spec-a  基础读面补齐     [已完成]                               │  │
│  │           已完成 · 4/4 任务                                               │  │
│  │  ⋮⋮   2.  spec-b  队列可视化管理   [当前执行]            [↑]  [↓]  [移出] │  │
│  │           实现中 · 2/5 任务                                               │  │
│  │  ⋮⋮   3.  spec-c  端到端走查收敛   [排队中]              [↑]  [↓]  [移出] │  │
│  │           已批准 · 0/3 任务                                               │  │
│  └──────────────────────────────────────────────────────────────────────────┘  │
│  ┌──────────────────────────────────────────────────────────────────────────┐  │
│  │ #f9e8d7c6 · 待执行 · 未绑定 Worktree  0/2 已完成  [📋] [加入队列] [停止队列] │  │
│  ├──────────────────────────────────────────────────────────────────────────┤  │
│  │  ⋮⋮   1.  spec-d  工作区设置收敛   [当前执行]            [↑]  [↓]  [移出] │  │
│  │           实现中 · 1/4 任务                                               │  │
│  │  ⋮⋮   2.  spec-e  快捷键增强       [排队中]              [↑]  [↓]  [移出] │  │
│  │           已批准 · 0/2 任务                                               │  │
│  └──────────────────────────────────────────────────────────────────────────┘  │
├────────────────────────────────────────────────────────────────────────────────┤
│ ▸ 历史队列 (2)                                                                 │
└────────────────────────────────────────────────────────────────────────────────┘
```

- **区块总头**（`py(8px) px(14px)`，`bg(head_surface())`，`border_b_1 theme.border`）：
  - 左侧：`执行队列`（`12.5px Semibold`）+ `{open.len()} 条活跃`（`11.5px theme.muted_foreground`）
  - 右侧：`Button::new("ov-schedule-create").xsmall().outline().label("新建队列")`，`schedule_inflight` 为真时禁用。
- **单条活跃队列子卡**（`ov-schedule-chain-{chain_id}`）：
  - 外框：`bg(theme.popover)`、`border_1(theme.border)`、`rounded(theme.radius)`、`overflow_hidden`，子卡之间 `gap(10px)`，保证多条并行队列视觉边界清晰不串行。
  - **子卡头部**（`py(7px) px(12px)`，`bg(head_surface())`，`border_b_1 theme.border`，`h_flex().items_center().justify_between().gap(8px)`）：
    - **左侧信息组**（`h_flex().items_center().gap(8px).min_w_0().flex_1()`）：
      1. **队列短 ID**：`#{short_id(&chain_id)}`（等宽 `11.5px theme.muted_foreground`，tooltip 显示完整 `chain_id`）。
      2. **Worktree 归属标识**（`ov-schedule-wt-{chain_id}`）：
         - `worktree == Some(path)`：分支/目录图标（`IconName::GitBranch` 或 `IconName::FolderOpen`，`xsmall()`）+ 末级目录名（basename，等宽 `11.5px theme.foreground`，`text_ellipsis`），**悬停 tooltip 显示完整 worktree 绝对路径**。
         - `worktree == None`：中性次级文案 `待执行 · 未绑定 Worktree`（`11.5px theme.muted_foreground`）。
      3. **同 Worktree 冲突提醒**（仅当 `worktree_conflict == true` 时渲染）：紧随 Worktree 标识后显示琥珀胶囊 `pill(cx, PillVariant::Amber, "同 Worktree 并行")`（`ov-schedule-wt-conflict-{chain_id}`），tooltip 说明「多条活跃队列当前投影在同一 Worktree，建议分置不同 Worktree；不阻断当前操作」。
      4. **进度计数**：`{done_count}/{total_count} 已完成`（`11.5px theme.muted_foreground`，等宽数字）。
    - **右侧单队列动作条**（绑定本条 `chain_id`，`flex_shrink_0 h_flex gap(6px)`）：
      - **一键复制**：`widgets::copy_button_with_tooltip(format!("ov-schedule-copy-{chain_id}"), format_schedule_copy_text(...), "复制执行队列信息")`（gpui-kit `Clipboard` `.small()` 图标按钮，tooltip「复制执行队列信息」，点击写入剪贴板并内置对勾反馈）。
      - **加入队列**：`Button::new(format!("ov-schedule-append-{chain_id}")).xsmall().outline().label("加入队列")`；`schedule_inflight` 为真时禁用。
      - **停止队列**：`Button::new(format!("ov-schedule-stop-{chain_id}")).xsmall().outline().label("停止队列")`（遵守横切约定，常态破坏性按钮用中性描边，仅确认框内用红底）；`schedule_inflight` 为真时禁用。

### 3.2 行内三态词表与视觉规范

全区块严格遵守「去内部词」原则，禁止上屏 `schedule`、`编排链`、`链头`、`开链`、`停链`、`chain-completed` 等内部词。

| 队列节点状态 | 判定条件 | 视觉词表 | 色彩令牌 | 行首槽（宽 `18px`） | 允许交互 |
|---|---|---|---|---|---|
| **已完成** | `node.done == true` | 胶囊「已完成」 | `PillVariant::Green`（`soft_green()`）+ `dot_color(DOT_GREEN)` `6px` 圆点；标题用 `theme.muted_foreground` 降噪 | 居中 `6px` 绿点 | 点击内容区跳规格详情页；**不可拖拽、无上移/下移、无移出** |
| **当前执行** | `!node.done && node.is_head` | 胶囊「当前执行」 | `PillVariant::Amber`（`soft_amber()`），标识本队列唯一放行规格；标题 `theme.foreground` `Semibold` | 拖拽手柄（`GripVertical`，`cursor_grab`） | 点击内容区跳规格详情页；支持本队列内拖拽调序、上移/下移、移出 |
| **排队中** | `!node.done && !node.is_head` | 胶囊「排队中」 | `PillVariant::Gray`（`SecondaryOutline`）；标题 `theme.foreground` `Semibold` | 拖拽手柄（`GripVertical`，`cursor_grab`） | 点击内容区跳规格详情页；支持本队列内拖拽调序、上移/下移、移出 |

### 3.3 规格行元素构成与点击隔离

- 每行布局对齐 `overview.rs` `dense_row`（`py(9px) px(12px)`，`gap(12px)`，非末行 `border_b_1 theme.border`）：
  1. **左侧手柄/状态点槽**：固定宽 `18px`，保证已完成行与未完成行序号垂直对齐。
  2. **序号位**：固定宽 `20px` 右对齐，等宽 `11.5px muted_foreground`（`1.`、`2.`…）。
  3. **可点击内容主体**（`flex_1 min_w_0`，`id("ov-schedule-row-{chain_id}-{slug}-body")`，`cursor_pointer`，`hover(head_surface())`）：
     - 首行：`mono_text(slug)` + `strong_text(title)`（超长 `text_ellipsis`）+ 行内三态胶囊
     - 次行（`meta_line`）：`{spec_status 中文词} · {task_done}/{task_total} 任务`（Spec 状态取 `labels::spec_status_label`，未知值落「未知状态」）
     - 点击行为：发送 `OverviewEvent::OpenSpec { slug, view: SpecView::AcLink }` 跳转规格详情页；点击区仅包裹内容主体，与右侧按钮隔离（对齐 `spec_row` `body_click = true` 模式）。
  4. **右侧行内操作区**（仅 `!node.done` 渲染，`flex_shrink_0 h_flex gap(4px)`，全部绑定 `chain_id`）：
     - 上移：`Button::new("ov-schedule-up-{chain_id}-{slug}").xsmall().ghost().icon(IconName::ArrowUp)`，tooltip「上移」
     - 下移：`Button::new("ov-schedule-down-{chain_id}-{slug}").xsmall().ghost().icon(IconName::ArrowDown)`，tooltip「下移」
     - 移出：`Button::new("ov-schedule-remove-{chain_id}-{slug}").xsmall().ghost().label("移出")`

### 3.4 一键复制 Markdown 模板规范（`format_schedule_copy_text`）

纯函数位于 `overview_data.rs`，针对单条 `OpenScheduleView` 输出结构化 Markdown，方便直接转发给目标 Worktree 上的 Agent 启动执行：

```markdown
# 执行队列：{project_name_or_key}

- 项目: `{project_key}`
- 队列 ID: `{short_chain_id}`
- 当前 Worktree: `{worktree}`
- 当前执行: `{head_slug}`（{head_title}）
- 当前规格文档: `.forge/specs/{head_slug}/spec.md`
- 队列进度: {done_count}/{total_count} 已完成

## 规格顺序
1. [已完成] `{slug_1}` {title_1} — {spec_status_1} · {task_done_1}/{task_total_1} 任务
2. [当前执行] `{slug_2}` {title_2} — {spec_status_2} · {task_done_2}/{task_total_2} 任务
3. [排队中] `{slug_3}` {title_3} — {spec_status_3} · {task_done_3}/{task_total_3} 任务

## 执行指引
请在目标 Worktree 按上述执行队列顺序推进：当前放行的规格为 `{head_slug}`，请先阅读 `.forge/specs/{head_slug}/spec.md` 并推进其任务；领取任务后 Studio 将自动记录所在 Worktree，当前规格完成后队列自动放行下一个排队规格。
```

- 边界处理：
  - `project_name` 缺失时回落 `project_key`。
  - `short_chain_id` 取 `labels::short_id(&chain.chain_id)`（前 8 位）。
  - `worktree` 为 `None` 时省略 `- 当前 Worktree: ...` 一行，不输出空反引号。
  - `spec_status` 经 `labels::spec_status_label` 转中文词，未知值落「未知状态」。
  - `head` 异常缺席时（防御性兜底）省略「当前执行 / 当前规格文档」两行并调整指引句。

---

## 4. 同队列拖拽调序、按钮调序与移出交互

### 4.1 作用域隔离与未完成区间重排规则

- **同队列作用域隔离**：
  - 拖拽载荷定义：`ScheduleDragPayload { chain_id: String, slug: String, index: usize }`。
  - **禁止跨队列拖放**：目标行的 `drag_over` 与 `on_drop` 必须同时满足 `dragged.chain_id == target_chain_id && !target.done && dragged.slug != target.slug`。拖过另一条活跃队列或本队列已完成行时，**不显示落点指示线且不响应 `on_drop`**。
- **未完成区间不变式**：重排仅改变本队列未完成项（`!node.done`，含「当前执行」与「排队中」）的相对次序；本队列所有已完成项（`node.done == true`）的原索引位置与完成态严格保持不变。
- **拖拽视觉反馈**（基于 GPUI `on_drag` / `drag_over` / `on_drop`）：
  - **可拖拽源**：仅 `!node.done` 的行绑定 `on_drag`；`schedule_inflight == true` 或本队列未完成项数量 `<= 1` 时不启动拖拽。
  - **拖拽预览（Ghost）**：紧凑浮卡（`bg(theme.popover)`、`border_1(theme.ring)`、`rounded(theme.radius)`、`shadow_md`、`opacity(0.92)`、`px(10px) py(6px)`），显示手柄图标 + `mono(slug)` + 标题；原行降透明度 `opacity(0.4)`。
  - **落点指示（`drag_over`）**：同队列合法目标行上，拖向下方目标时在目标行**下缘**绘 `2px` 实线（`soft_accent().text`），拖向上方目标时在目标行**上缘**绘 `2px` 实线。
  - **松手提交（`on_drop`）**：构造本队列新顺序 `new_slugs`；若 `new_slugs == old_slugs` 则忽略不写库；否则立即置 `schedule_inflight = true`，后台调用 `ScheduleWrite::reorder_chain(project_key, chain_id, new_slugs)`。
- **上移 / 下移按钮**（绑定 `chain_id`）：
  - **上移**：与本队列未完成子序列中前一个未完成项交换；**本队列首个未完成项**（通常即「当前执行」项）**禁用上移按钮**。
  - **下移**：与本队列未完成子序列中后一个未完成项交换；**本队列最后一个未完成项**（通常即队列末项）**禁用下移按钮**。
  - 与拖拽共用同一 `reorder_chain(project_key, chain_id, new_slugs)` 写径与防重入锁；成功后刷新 `reload_schedule`，该队列「当前执行」即时更新，弹成功 toast「已调整执行队列顺序」。

### 4.2 移出按钮边界与单队列自动关链

| 场景 | 按钮状态 | 交互与反馈 |
|---|---|---|
| 本队列仅剩 1 项（`chain.nodes.len() == 1`） | **禁用** | Tooltip 固定提示：「本队列仅剩 1 项，请改用「停止队列」」 |
| 移出非末项，且本队列仍有未完成项 | 可点（inflight 禁用） | 属可逆单项，免确认框直接后台调用 `update_chain(project_key, chain_id, remove: [slug])`；成功后刷新本队列与「当前执行」，弹成功 toast「已从执行队列移出 {slug}」 |
| 移出本队列最后一个未完成项（尚有已完成项） | 可点（inflight 禁用） | 内核同事务自动关闭**本队列**（`auto_completed = true`）并归入历史区，**不影响同项目其他并行活跃队列**；刷新后移除本队列子卡（若已无其他活跃队列则区块回紧凑空态），弹成功 toast「已移出 {slug}，该队列已自动完成并归入历史」 |

### 4.3 防重入锁（`schedule_inflight`）

- 任意队列写操作发出前将 `schedule_inflight` 置 `true`，结算（成功或失败）后释放为 `false`。
- `schedule_inflight == true` 期间，禁用区块总头「新建队列」、所有队列头部的「加入队列 / 停止队列」及所有行内拖拽与上移/下移/移出按钮，杜绝并发覆盖。

---

## 5. 三个对话框布局与交互细节

全部对话框复用 `widgets::dialog::shell_dialog`（最小宽 `480px`，标题栏可拖，支持 `Esc` 关闭）与 `widgets::dialog_footer_buttons`；取消或关闭时立即清空弹窗临时草稿态，再次打开为干净状态。

**跨活跃队列互斥筛选公用口径**：设 `occupied_slugs` 为当前 `schedule.open` 中其他活跃队列里**未完成节点（`!node.done`）**的 `slug` 并集（加入队列模式额外并入当前目标队列全部已有 `slug`）。「创建/新建队列」与「加入队列」对话框均以当前项目**全量 Spec** 为基集，仅保留 `status ∈ {in_progress, approved}` 且 `!occupied_slugs.contains(slug)` 的规格（自动忽略已完成 `completed` 等不可编组状态以及被编入其他活跃队列的未完成规格），按 **实现中（`in_progress`）在前、已批准（`approved`）在后** 排序。**两者均不要求选择 Worktree**（Worktree 在任务领取时自动投影）。

### 5.1 创建队列 / 新建队列对话框（`ov-schedule-create-dialog`）

- **入口**：空态「创建队列」按钮与生效态总头「新建队列」按钮共用此对话框。
- **尺寸与标题**：宽度 `640px`，列表区最大高度 `360px` 内滚（`vertical_scroll_area`）；标题 `创建执行队列`（已有活跃队列时可称 `新建执行队列`）。
- **双栏布局**（有可用候选 Spec 时）：
  - **左栏「可选规格 ({N})」**（宽 `52%`）：顶部紧凑搜索框（按 slug / 标题过滤），下方多选列表；每行展示 Checkbox + `mono(slug)` + 标题 + Spec 状态胶囊（`spec_status_label`）+ `{tasks_done}/{tasks_total} 任务`。勾选即追加至右栏末尾，取消勾选即从右栏移出。
  - **右栏「已选顺序 ({M})」**（宽 `48%`，`border_l_1` 分隔）：顶部浅灰提示「无需指定 Worktree，任务领取后自动显示归属」；按执行顺序展示已选 Spec，每行含拖拽手柄（支持 `on_drag` / `drag_over` / `on_drop` 调序）+ 序号 `1.` `2.` + `mono(slug)` + 标题 + 紧凑「上移 / 下移 / 移除」按钮（首项禁上移、末项禁下移）。右栏为空时居中提示「从左侧勾选规格以编排顺序」。
- **无可编组 Spec 空态**：筛选后候选为空时，不渲染双栏，居中显示「当前项目没有可编入队列的「实现中」或「已批准」规格（或均已在活跃队列中）」。
- **底栏按钮**：`取消`（`ov-schedule-create-cancel`）+ `创建队列`（`ov-schedule-create-confirm`，`primary()`，已选为空或 `schedule_inflight` 时禁用）。

### 5.2 加入队列对话框（`ov-schedule-append-dialog`）

- **入口**：指定活跃队列（`chain_id`）头部的「加入队列」按钮。
- **尺寸与标题**：宽度 `640px`，标题 `加入执行队列`（副标显示目标队列短 ID `#{short_id}`）。
- **双栏布局**：与创建队列完全同构——左栏「可加入规格 ({N})」（已排除所有活跃队列中的 Spec），右栏「待追加顺序 ({M})」（支持拖拽与上移/下移/移除，副标提示「确认后将按此顺序追加至当前队列末尾」）。
- **无剩余可加入 Spec 空态**：筛选后候选为空时，居中显示「没有更多可加入的「实现中」或「已批准」规格（其余可能已在活跃队列中）」。
- **底栏按钮**：`取消`（`ov-schedule-append-cancel`）+ `加入队列`（`ov-schedule-append-confirm`，`primary()`，已选为空或 `schedule_inflight` 时禁用）。

### 5.3 停止队列确认框（`ov-schedule-stop-dialog`）

- **入口**：指定活跃队列（`chain_id`）头部的「停止队列」按钮。
- **尺寸与标题**：宽度 `480px`，标题 `停止执行队列`。
- **内容区**（`v_flex().gap_3()`）：
  1. **影响说明块**（复用 `widgets::warning_alert` 或浅琥珀提示条 `soft_amber()`）：
     - 文案：`停止后，仅关闭当前执行队列（#{short_id}）并归入历史记录，本队列内规格的顺序门禁同步解除；不影响同项目其他并行活跃队列。`
     - 附一行目标队列摘要（有 Worktree 时一并展示）：`当前执行：{head_slug} · 已完成 {done_count}/{total_count}`（`· Worktree：{wt_name}`）。
  2. **必填停止原因输入**：
     - 字段标签：`停止原因 *`（`12px Medium`，星号 `dot_color(DOT_RED)`）
     - 输入控件：gpui-kit `Input`（`ov-schedule-stop-reason`），占位提示「请填写停止原因，如：调整优先级、临时插单…」
     - 校验：`reason.trim().is_empty()` 时禁用确认按钮（纯空白不可提交）。
- **底栏按钮**：`取消`（`ov-schedule-stop-cancel`）+ `确认停止`（`ov-schedule-stop-confirm`，`danger()` 红底，原因空白或 `schedule_inflight` 时禁用）。提交后仅关闭该 `chain_id` 对应队列；若无剩余活跃队列则区块回紧凑空态，否则保留其余并行队列。

---

## 6. 历史队列折叠区与错误通知口径

### 6.1 历史队列折叠区（`Collapsible`）

- **显示条件**：仅当 `history.len() > 0` 时渲染（无历史记录时静默不渲染）。
- **落位**：挂接在 `ov-schedule-card` 底部（生效态与紧凑空态共用），以 `border_t_1 theme.border` 与上方主体分隔。
- **折叠控件**：复用 gpui-kit `Collapsible`（默认 `open = false` 收起）；触发行 `ov-schedule-history-toggle`（`py(7px) px(14px)`，`11.5px muted_foreground`，悬停 `head_surface()`，与 `completed_toggle_row` 视觉一致），显示 `ChevronRight / ChevronDown` + `历史队列 ({N})`。
- **列表容量**：按结束时间倒序排列；容器最大高度 `280px` 内滚，避免大量历史撑爆概览画布。
- **单条历史记录信息层级**（`ov-schedule-history-row-{ix}`，`py(8px) px(14px)`，非末行 `border_b_1`）：
  1. **首行**（左右两端对齐）：
     - 左：结束类型胶囊 + 完成数（`{done.len()}/{slugs.len()} 已完成`，等宽 `11.5px muted_foreground`）
     - 右：结束时间（`labels::time_label(&stopped_at)`，`11.5px muted_foreground`）
  2. **次行（规格顺序）**：流式 `flex_wrap` 展示有序 slug 序列（如 `✓ spec-a → ✓ spec-b → spec-c`，等宽 `11.5px`；已完成项标 `✓` 并用 `theme.foreground`，未完成项用 `theme.muted_foreground`）。
  3. **第三行（停止原因，按需）**：当 `reason` 非空且不等于内部自动完成常量 `chain-completed` 时，以 `11.5px muted_foreground` 展示 `原因：{reason}`。

- **历史结束类型词表**（集中登记进 `common/labels.rs`）：

| 内核 `close_kind` | 显示词 | 胶囊变体 |
|---|---|---|
| `auto_completed`（自动完成） | `已完成` | `PillVariant::Green`（`soft_green()`） |
| `manual_stopped`（手动停止） | `已停止` | `PillVariant::Gray`（`SecondaryOutline`） |
| `replaced`（历史单链遗留被替换事件） | `已替换` | `PillVariant::Gray`（`SecondaryOutline`） |
| 其他未知值 | `未知状态` | `PillVariant::Gray`（遵循状态认不出兜底口径） |

### 6.2 写操作失败通知口径

- 全部 5 类写操作失败时，经 `window.push_notification(Notification::error(format!("{动作名}失败：{failure}")).autohide(false), cx)` 弹出**非自动隐藏**错误提示：
  - 动作名固定词表：`创建队列` / `加入队列` / `调整队列顺序` / `移出规格` / `停止队列`。
  - 落位遵循 `theme.rs` 全局配置（右下角 `Anchor::BottomRight`，底边距 `36px` 避让 `24px` 状态栏）。
  - 失败后立即释放 `schedule_inflight`，保持原队列状态与界面一致，不静默吞错。
- 写操作成功时，推默认 5 秒自动隐藏的 `Notification::success(...)` 并触发 `reload_schedule(cx)`。

---

## 7. 组件复用与对齐判据清单

| 区域 | 选型（全部出 gpui-kit / `common/widgets`） | 令牌 / 源码对齐判据 |
|---|---|---|
| 区块外框 | `overview.rs::card(..., amber = false)` | 与 `spec_card` / `bug_card` 逐位一致（`theme.popover`、`theme.border`、`theme.radius_lg`、`head_surface()`） |
| 并行队列子卡 | 内嵌圆角子卡（`theme.popover` + `border_1` + `theme.radius`） | 子卡头沿用 `head_surface()`，多条并行队列边界清晰 |
| 错误态 | `widgets::failure_bar` + `widgets::next_step_button` | 与 `FailureFace::{Kpi,Decisions,Specs,Bugs}` 完全一致 |
| 加载态 | `widgets::loading_skeleton` | 与 `ov-dec-skeleton` / `ov-specs-skeleton` 一致 |
| 一键复制 | `widgets::copy_button_with_tooltip` | 与 `bug_row` / 详情页复制按钮同源 |
| 状态与提醒胶囊 | `widgets::pill` + `labels::spec_status_label` | 琥珀仅给「当前执行」与「同 Worktree 并行」提醒；绿给「已完成」；灰给「排队中 / 已停止 / 已替换」 |
| 三对话框 | `widgets::dialog::shell_dialog` + `dialog_footer_buttons` + `Input` + `Checkbox` | 宽 `640px`（双栏）/ `480px`（停止确认），确认框内「确认停止」用 `danger()` |
| 历史折叠区 | gpui-kit `Collapsible` | 触发行视觉与 `completed_toggle_row` 一致（`11.5px muted_foreground` + `ChevronRight/Down`） |
| 错误通知 | gpui-kit `Notification::error(...).autohide(false)` | 右下角避让状态栏，对照 `flow-and-interaction.md` §2 toast 口径 |

---

## 8. 向 `ui-design.md` §4.2 同步的精简增量口径

以下增量可直接并入 `.forge/specs/forge-studio/design/ui-design.md` 4.2 节「项目总览页」：

- **多并行执行队列区块落位**：位于概览页中画布「待裁决」与「规格进度」之间（不改变「待裁决」滚动锚点），中性卡片外壳，支持同项目 1..N 条并行活跃队列。
- **四态与健康静默**：读失败显示 `failure_bar` + 重试（与空态可区分，不阻塞其余区块）；加载中出骨架；0 条活跃队列时折叠为紧凑单行「未设置执行队列」+「创建队列」按钮；存在 1..N 条活跃队列时总头显示活跃数与「新建队列」按钮，下方按队列子卡独立呈现。
- **Worktree 归属投影与单队列头部**：每条队列头部显示短 ID、进度、由任务领取自动上报投影的 Worktree 归属（已上报显示目录名、悬停见全路径；尚未领取显示「待执行 · 未绑定 Worktree」；多条活跃队列落在同一 Worktree 时显示琥珀提醒胶囊「同 Worktree 并行」但不阻断操作），以及本队列独立的一键复制 / 加入队列 / 停止队列动作条。
- **三态词表与同队列操作**：行内区分「已完成」（绿点 + 绿胶囊 + 降噪只读）、「当前执行」（琥珀胶囊，本队列唯一放行规格）与「排队中」（中性灰胶囊）；点击内容区跳规格详情页；未完成项仅在本队列未完成区间内支持拖拽调序（按 `chain_id` 隔离，不跨队列拖放）与上移/下移按钮（首未完成项禁上移、末项禁下移）及「移出」（本队列仅剩 1 项禁用并提示改用「停止队列」；移出本队列最后未完成项随内核自动关链并归入历史，不影响其他并行队列）。
- **一键复制与对话框**：每条队列一键复制按钮（`copy_button_with_tooltip`，tooltip「复制执行队列信息」）输出含队列短 ID、Worktree（若有）、当前执行规格与文档路径及按序进度的结构化 Markdown；「创建/新建队列」与「加入队列」弹窗无需选 Worktree，筛选当前项目全量「实现中」与「已批准」Spec，自动忽略已完成 Spec 与被编入其他活跃队列的未完成 Spec（加入队列同时排除本队列已有项；双栏多选与拖拽定序）；「停止队列」确认框明示仅停止本队列不影响其他并行队列，要求填写非空停止原因。
- **历史区与错误提示**：存在历史队列时在区块底部提供默认收起的 `Collapsible`「历史队列 (N)」，展开倒序展示结束类型（已完成 / 已停止 / 已替换）、完成数、规格顺序与停止原因；队列写操作失败弹非自动隐藏错误 `Notification`。
