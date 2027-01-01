# Studio UI 组件体系：分层、复用与自研清单

```yaml
spec: studio-shell-common
scope: 五份 Studio UI spec 共用的组件层级；决定哪些用 gpui-kit 现成组件、哪些包装、哪些自研
sources: gpui-kit crates/component/src（签名以本地源码为准）；forge-ui 现有 widgets.rs / shell.rs
usage: 页面实现只组合 L3 / L4；L1 原子可直接用但不得绕过 L2 的状态词 / 颜色映射；任何裸 hex 只允许出现在 theme.rs
```

## 1. 分层与依赖方向

```mermaid
flowchart TB
    L0["L0 令牌<br/>theme.rs：Studio 主题覆盖 · 常量色板（状态三色 / 四态色对 / TYPE_PALETTE）"]
    L1["L1 原子（gpui-kit 复用）<br/>Button · Tag · Badge · Kbd · Input · Checkbox · Radio · Tooltip · Popover · Dialog · TabBar · Pagination · Breadcrumb · Progress · Spinner · Skeleton · StatusBar · Markdown · PieChart · BarChart · DataTable · List · Tree · Sidebar · Notification · Combobox"]
    L2["L2 自研原子（studio 原语）<br/>Dot · Pill · StatusPill · ChipFile · MiniBar · TierChip · Card / CardHead / SectionBlock · DenseRow · KvRow · StudioTooltip"]
    L3["L3 自研复合（公共组件）<br/>KpiStrip · ListCap+Pager · Segmented · TreeRail · WireCanvas+NodeCard · DonutChart · TypeBarChart · DetailDialog(stacked/wide) · DocSequenceDialog · TransitionDialog · HistoryCard · CrumbsBar · ProjectSwitcher"]
    L4["L4 页面区块<br/>概览：DecisionsCard · ActiveCard · SpecProgressCard · OpenBugsCard · ProjectConfigPanel · WorkerInspector<br/>透视：XrayGrid · MilestoneCards<br/>详情：AcLink · AcEvidence · DagView · Swimlane · SpecInspector · TaskDialog<br/>台账：BugChartsRow · BugFilterBar · BugTable · BugDialog"]
    L5["L5 页面<br/>pages/project/{overview, roadmap_xray, spec_detail, ledger}"]
    F["纯函数（不依赖 gpui）<br/>common/{sort, pager, crumbs, highlight, graph}"]
    L0 --> L2 --> L3 --> L4 --> L5
    L1 --> L3
    L1 --> L4
    F --> L3
    F --> L4
```

- 页面（L5）只组合 L3 / L4，不直接拼 L1；L4 可直接用 L1 的 Button / Tag / Input 等做行内小件。
- `common/`（L2 + L3 + 纯函数）只依赖 gpui-kit 与自身数据结构；领域内核类型由 L4 / L5 转换后喂入。
- 颜色只从 `theme.rs`（L0）或主题字段取；状态词 → pill 颜色 / 排序秩的映射只在 L2 `StatusPill` 与 `common::sort` 两处。

## 2. L1 原子：直接复用 gpui-kit

| 需求 | gpui-kit 组件 | 关键用法 | 备注 |
|---|---|---|---|
| 按钮 | `Button` | `Button::new(id).label(..).small()/.xsmall()`；`ButtonVariants`：`.primary()/.ghost()/.danger()/.success()/.warning()`；`.outline()` | 高 28 / 24 / 21 用 `.h(px(..))` |
| 标签 / 徽标 | `Tag` / `Badge` | `Tag::new().outline().rounded_full().warning()/success()/danger()`；`Badge::new().count(n).max(99).color(..)` | 页面统一走 L2 `Pill` / `StatusPill`，不直接用 Tag 表状态 |
| 键帽 | `Kbd` | `Kbd::label("⌘K")` | |
| 输入 | `Input` / `Textarea` | `Input::new(&state)`（`Entity<InputState>`）；`Textarea::new(&state)` | 搜索框经 `widgets::search_input` |
| 勾选 / 单选 / 开关 | `Checkbox` / `Radio` / `Switch` | `Checkbox::new(id).label(k).checked(b).on_click(..)`；`Radio::new(id).label(..)` | 流转弹窗用 Radio |
| 下拉多选 | `Combobox` / `ComboboxState` | `ComboboxState::new(SearchableVec::new(..), vec![], window, cx).multiple(true)` + `Combobox::new(&state).id(..)`；`ComboboxEvent::Change(values)` 回调 | ledger 错误类型筛选走它 |
| 分段切换 | `TabBar` + `Tab` | `TabBar::new(id).segmented().child(Tab::new().label(..)).selected_index(i).on_click(..)` | 页面走 L3 `Segmented`（已有 `widgets::segmented`） |
| 分页 | `Pagination` | `Pagination::new(id).current_page(i + 1).total_pages(n).compact().on_click(..)` | 走 L3 `Pager` |
| 面包屑 | `Breadcrumb` / `BreadcrumbItem` | `BreadcrumbItem::new(label).on_click(..)`；当前项 `.disabled(true)` | 走 L3 `CrumbsBar` |
| 弹层 / 弹窗 | `Popover` / `Dialog` | `Popover::new(id).anchor(..).trigger(..).content(..).overlay_closable(true)`；`Dialog::new(cx).title(..).w(px(..)).close_button(true).footer(..).content(..)` | 触发间距默认 4（原型 6，已裁决） |
| 提示 / 通知 | `Tooltip` / `Notification` | `el.tooltip(\|w, cx\| Tooltip::new(text).build(w, cx))`；`window.push_notification(Notification::info(msg), cx)` | 墨底经 L2 `StudioTooltip` 封装 |
| 进度 / 加载 | `Progress` / `Spinner` / `Skeleton` | `Progress::new(id).value(pct).color(..)`；`Spinner::new().color(c.into())` | MiniBar 走 L2 |
| 状态栏 | `StatusBar` | `StatusBar::new().left(..).right(..)` | 高 24 由壳设置 |
| 文档 | `Markdown` | `Markdown::new(text).markdown_extensions(crate::diagrams::markdown::extensions())` | 限宽由容器给 |
| 图表 | `PieChart` / `BarChart` | `PieChart::new(data).inner_radius_ratio(..).pad_angle(..).value(..).color(..).tooltip_value(..).interactive(true)`；`BarChart::new(data).band(..).value(..).fill(..).label_axis(true).value_axis(true).value_tick_count(3).grid(true).max_band_width(px(28.))` | 走 L3 `DonutChart` / `TypeBarChart` 包装 |
| 表格 | `DataTable` | `DataTable::new(&entity).small()` | 列宽 `px(..)`，表头固定自带 |
| 列表 | `List` / `ListItem` | `ListItem::new(id).selected(sel).on_click(..)` | DenseRow 的载体 |
| 树 | `Tree` / `TreeState` / `TreeItem` | `TreeState::new(cx).items(..)`；`Tree::new(&state).item(\|item, w, cx\| ..)`；`TreeItem::new(id, label).children(..).expanded(bool)` | 走 L3 `TreeRail` |
| 侧栏 | `Sidebar` / `SidebarMenu` / `SidebarMenuItem` | `SidebarMenuItem::new(label).icon(..).active(b).collapsed(true).suffix(..)` | 折叠宽常量 48（已裁决） |
| 图片 | `img` + `Image` | `Image::from_bytes(ImageFormat::Png, bytes)` → `img(Arc::new(image)).max_w_full()` | 文档弹窗图片 |
| 空态 | `Label` / `Empty` | 原型空态是居中灰字：`Label::new(text).text_color(muted)` | 需要图标时才用 `Empty` |

## 3. L2 自研原子（studio 原语，`common/widgets.rs`）

| 组件 | 原型锚点 | 构成 | 规格要点 | 现状 |
|---|---|---|---|---|
| `Dot` | `.dot` | `div().size(px(7.)).rounded_full().bg(c)`；spin 态用 `Spinner` | 四色：绿 / 琥珀 / 红 / 灰 `--tx-4` | 新建 |
| `Pill` | `.pill` | `h_flex().h(px(21.)).px(px(7.)).rounded_full().border_1()` | 四色 amber / green / red / 中性；可点态包 `Button::ghost()` | 已有 `widgets::pill`（高 20），对齐到 21 |
| `StatusPill` | `statusBadge()` | `Pill` + `Dot` + 状态词 | 状态词表：规格 7 态 / 任务 8 态 / Bug 4 态 / 工人 8 态；颜色由映射给（Bug：待修复红、已修复绿、无法复现琥珀、已关闭灰）；可点时发流转弹窗 | 新建（词表 + 映射单源） |
| `ChipFile` | `.chip-file` | `Tag::outline().rounded(px(5.))` + 等宽文件名 + 前缀 ⌁ / ▣ | 高 22；点击 → 文档序列弹窗 | 新建 |
| `MiniBar` | `.mini-bar` | `Progress` + `.h(px(5.)).w(px(58.))` | 绿色，宽 = 百分比 | 新建 |
| `TierChip` | `.tier-chip` | `Tag` 等宽 11px 圆角 4 | 档位名 | 新建 |
| `Card` / `CardHead` / `SectionBlock` | `.card` / `.card-head` | `v_flex().rounded(px(10.)).border_1().bg(surface)`；头 `h_flex().h(px(38.)).px(px(14.)).border_b_1().bg(#fafbfc)` + 标题 + `.sub` 计数 | 已有 `section_block` / `page_header`，按原型收敛为一套 | 已有，收敛 |
| `DenseRow` | `.dense-row` | `ListItem` 三列：主体 `flex_1`（strong + small）/ meta / 动作 | hover `#fafbfc`、selected `--bg-active`；不可点变体 | 新建 |
| `KvRow` | `.kv` | `h_flex` 键 `--tx-3` / 值等宽右对齐；分组用 `DescriptionList::bordered(true).label_width(px(68.))` | 已有 `widgets::kv_row`（键列 84），对齐到 68 | 已有，对齐 |
| `StudioTooltip` | `.tip` | `Tooltip::new(text)` + 墨底白字 Styled 覆写 | 唯一 tooltip 入口 | 新建（helper） |

## 4. L3 自研复合（公共组件，`common/`）

| 组件 | 原型锚点 | 组成 | 行为要点 | 归属 |
|---|---|---|---|---|
| `KpiStrip` / `Kpi` | `.kpi-strip` / `.kpi` | 五等分 `h_flex`；每格 `div().on_click` 纵向：标签 11px + 数值等宽 600 15.5px | 染色由数据健康度给；选中态边 `--bd-2` + 数值下 1px 浅灰线；tooltip 去向文案 | `common/widgets.rs` |
| `ListCap` + `Pager` | `.list-cap` / `.pager` | 容器 `max_h(px(392.))`（表格 460）+ `overflow_y_scroll`；分页 `Pagination` + 「第 i / n 页」 | offset/limit 游标来自 `common::pager`；单页不渲染分页；计数放 `CardHead` 右上 | `common/pager.rs` |
| `Segmented` | `.seg` | `TabBar::segmented` | 已有 `widgets::segmented`，迁入 common | `common/widgets.rs` |
| `TreeRail` | `renderProjectTreeRail` | `Tree`/`TreeState` + 自绘行（`Dot` + 名称 + `meta`/`Pill`）+ `tree-more` 按钮 | 三级缩进 6/20/62、树线 13/47；每批 5 个、点一次全展开；未完成在前；行点击发 `NavTarget` | `common/wire.rs` |
| `NodeCard` | `.xr-node` / `.link-node` / `.dag-node` | `v_flex().rounded(px(8.)).border_1()` + 头（caret / 名称 / slug / `StatusPill`）+ AC 行 | 四态由 `highlight` 纯函数输出驱动 `.when()` | `common/wire.rs` |
| `WireCanvas` | `drawBipartiteWires` / `drawDagWires` | `canvas` 画三次贝塞尔 + 箭头；节点 `on_mouse_enter/leave` 写锚点 state | 只跨卡片画线；零尺寸边不画；state → `highlight` → 重绘；列窗口（默认 20 节点 + 展开更多）；path 几何缓存 | `common/wire.rs` |
| `DonutChart` | `renderDonut` | `PieChart`（72px）+ 中心总数 + 右侧图例（`Dot` + 名称 + 计数） | 0 值不画弧但列图例（淡显）；占比只在 tooltip；点击弧 / 图例回调筛选 | `common/charts.rs` |
| `TypeBarChart` | `renderTypeChart` | `BarChart` + 纵轴三刻度 + 横轴标签 | 条数 = 宽 ÷ 56 上限 20（`graph::bar_window`）；`TYPE_PALETTE` 相邻不同色（`graph::palette`）；点击柱回调 | `common/charts.rs` |
| `DetailDialog` | `openNodeDialog` | `Dialog` + `DescriptionList`（stacked 690 单列 / wide 800 两列）+ 分段正文 | 只读无 footer；有动作时 footer 只放该动作 | `common/dialogs.rs` |
| `DocSequenceDialog` | `openDocSequenceDialog` | `Dialog` 宽 1200 + 头（N/M + 翻页 + ×）+ 元信息块 + `Markdown` / `img` + 底部 `ChipFile` 列表 | ←/→ 翻页；路径点击经 opener 打开文件夹；图片 1:1 切换 | `common/dialogs.rs` |
| `TransitionDialog` | `openTransitionDialog` | `Dialog` 宽 460 + 「审核证据核验」`KvRow` 列表 + `Radio` 边卡 + `Textarea` + footer | 禁用边内联阻断原因；理由必填校验；人专边由内核拒收 | `common/dialogs.rs` |
| `HistoryCard` | `renderHistoryCard` | `Card` + `DenseRow`（from `StatusPill` → to `StatusPill` / review pill + 备注 + 操作者 + 时间） | 不可点；三页复用 | `common/widgets.rs` |
| `CrumbsBar` | `#crumbs` | `Breadcrumb`；序列由 `common::crumbs` 从导航栈生成 | 当前项 600、slug 等宽、单级省略 180 / 220 | `common/widgets.rs` |
| `ProjectSwitcher` | `.proj-switch` / `.proj-pop` | `Button` + `Popover` + 项目行（名称 / 描述 / 三类 `Pill`） | 当前项目高亮；点外部关闭；切换后 Studio 根重置 | `shell.rs` |

## 5. L4 页面区块（各页 `pages/project/*.rs`，只组合 L1–L3）

| 页面 | 区块 | 组成 |
|---|---|---|
| overview | `DecisionsCard` | `Card`（琥珀头）+ `DenseRow` 变体：`Pill` 阶段 + 标题 + 描述 + `ChipFile` + 按钮组 |
| | `ActiveCard` | `Card` + `Segmented`（四分段）+ `ListCap`/`Pager` + `DenseRow` 四种行形态 |
| | `SpecProgressCard` | `Card` + `ListCap`/`Pager` + `DenseRow`（`MiniBar` + `StatusPill`） |
| | `OpenBugsCard` | `Card` + `DenseRow`（错误类型 `Pill` + `StatusPill`） |
| | `ProjectConfigPanel` | `ins-head` + 五个 `KvRow` 组（`Card` 无头变体）+ 条目行（`Button::ghost` + 省略 + `StudioTooltip`） |
| | `WorkerInspector` | `KvRow` 组 + 事件流（`DenseRow` 不可点 + 等宽灰底块） |
| roadmap_xray | `XrayGrid` | 四列 `h_flex`（`minmax(190px,1fr)`）+ `NodeCard` ×N + `WireCanvas` |
| | `MilestoneCards` | 页头 `Card` + 「承接的 Roadmap AC」`DenseRow` 列表 + `WireCanvas`（AC ↔ Spec）+ 相关 Bug `DenseRow` |
| spec_detail | `AcLink` / `DagView` | `NodeCard` + `WireCanvas`（DAG 变体：分层 + 端点错开 + 箭头） |
| | `AcEvidence` | `Card` + Goal 块 + AC 行 + 按任务分组行（`StatusPill` / `Pill` / `ChipFile`） |
| | `Swimlane` | 四列灰底容器 + `NodeCard`（简版） |
| | `SpecInspector` | `KvRow` 组（档位 `TierChip`、检查点指标）+ 文档清单行 |
| | `TaskDialog` | `DetailDialog(wide)` + 九段正文 |
| ledger | `BugChartsRow` | `DonutChart` ×2（230 宽）+ `TypeBarChart`（吃满） |
| | `BugFilterBar` | `Segmented` + `Combobox`（multiple，gpui-kit）+ `Button` + 搜索 `Input` |
| | `BugTable` | `DataTable` + `ListCap`/`Pager` |
| | `BugDialog` | `DetailDialog(wide)` + 七段正文 |

## 6. 纯函数（`common/`，不依赖 gpui，function 档单测）

| 模块 | 职责 | 单测要点 |
|---|---|---|
| `sort.rs` | 未完成在前排序（输入秩值） | 四秩顺序、同级稳定 |
| `pager.rs` | offset / 总页数 / 首末标记 | 0 条、整页、超界 |
| `crumbs.rs` | 导航栈 → 面包屑序列 | 独立 Spec、文档末级 |
| `highlight.rs` | 边 + 锚点 + 父链 → 边色类 / 节点态 | 上游 / 下游 / 兄弟 / 亲缘 / dim |
| `graph.rs` | DAG 分层与同层排序；柱图窗口（宽 ÷ 56，上限 20，溢出计数）；调色板分配（相邻不同色） | 分层正确、窗口边界、相邻不同色 |

## 7. 自研 vs 复用 一览

| 来源 | 组件 |
|---|---|
| **直接复用 gpui-kit** | Button · Tag · Badge · Kbd · Input · Textarea · Checkbox · Radio · Tooltip · Popover · Dialog · TabBar · Pagination · Breadcrumb · Progress · Spinner · Skeleton · StatusBar · Markdown · PieChart · BarChart · DataTable · List / ListItem · Tree / TreeState · Sidebar · Notification · Combobox · img / Image · Label |
| **包装 gpui-kit（薄层，统一口径）** | Pill（Tag）· ChipFile（Tag）· MiniBar（Progress）· TierChip（Tag）· Segmented（TabBar）· Pager（Pagination）· CrumbsBar（Breadcrumb）· DonutChart（PieChart）· TypeBarChart（BarChart）· DenseRow（ListItem）· KvRow（DescriptionList）· StudioTooltip（Tooltip）· ProjectSwitcher（Popover）· TreeRail（Tree） |
| **纯自研（gpui-kit 无对应）** | Dot · StatusPill（词表映射）· Card / CardHead · Kpi / KpiStrip · ListCap · NodeCard · WireCanvas · DetailDialog / DocSequenceDialog / TransitionDialog（编排）· HistoryCard · 全部 L4 页面区块 |
| **纯函数** | sort · pager · crumbs · highlight · graph |

## 8. 走查用 ElementId 命名约定（走查 Anchor::By(id) 依赖）

| 元素 | id 形式 | 例 |
|---|---|---|
| KPI 格 | `kpi-{key}` | `kpi-decisions` |
| 左树行 | `tree-{kind}-{slug}` | `tree-ms-M3`、`tree-spec-task-dispatch` |
| 透视 / 连线节点卡 | `node-{anchor}`（anchor 去冒号） | `node-spac-task-dispatch-AC-1.1` |
| 列表行 | `row-{list}-{id}` | `row-bugs-BUG-42`、`row-specs-task-dispatch` |
| 卡片 | `card-{name}` | `card-decisions` |
| 弹窗 | `dialog-{kind}` | `dialog-doc`、`dialog-transition` |
| 多选 / 分段 | `seg-{name}`、`{page}-type-combobox` | `seg-active`、`ledger-type-combobox` |

规则：id 由页面在构造时按上表拼接，纯字符串、稳定、不含随机或序号；走查只按 id 定位，不按坐标。
