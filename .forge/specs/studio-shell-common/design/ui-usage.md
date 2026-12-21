# UI 落地手册：应用壳、项目切换、公共组件与公共弹窗

```yaml
spec: studio-shell-common
prototype: ../forge-studio/design/prototype/studio-v4.html
contract: ../forge-studio/design/project-management.md（令牌、裁决、数据缺口）
audience: 实现 forge-ui 的 agent；本手册被其余四份 Studio 手册引用，§0 为公共翻译层与行为规则
stack: gpui-kit（Z:\project\github\gpui-kit；签名以本地源码为准，本文引用的签名已对照 component crate 核过）
rule: 原型 CSS 只是事实源，不是实现形式；实现按 §0 的翻译规则把每个类映射到 gpui-kit 组件与 GPUI 样式调用，数值照抄、颜色换算成 rgb(0x…)；组件分层、复用 / 自研归属与组合规则见 [components.md](components.md)
```

> 文中的「原型锚点」是 `studio-v4.html` 里的函数名或 CSS 选择器，只用于打开源码对照事实；**实现时不写 CSS**，按 §0.C 找到对应组件，再按 §0.A/B 把手册里的 px / hex 换成 GPUI 表达式。其余四份手册共用本节。

## 0. 公共约定（五份手册共用）

### 0.A 翻译规则（CSS → GPUI）

| CSS 写法 | GPUI / gpui-kit 写法 |
|---|---|
| `px` 长度（`padding: 8px 11px`） | `px(8.)`：`.pt(px(8.)).pb(px(8.)).px(px(11.))`；`gap: 10px` → `.gap(px(10.))`；`width/height` → `.w(px(224.))` / `.h(px(42.))` |
| `1fr` / `minmax(0,1fr)` | `.flex_1().min_w_0()`；`224 / 1fr / 310` 三栏 → `h_flex().children([div().w(px(224.)), div().flex_1().min_w_0(), div().w(px(310.))])` |
| `#rrggbb` 颜色 | `rgb(0x111827)`；半透明 → `rgb(0x111827).opacity(0.08)` |
| `font-size: 13px` | `.text_size(px(13.))`；`font-weight: 500/600/650/700` → `.font_weight(FontWeight::MEDIUM / SEMIBOLD / SEMIBOLD / BOLD)`（650 按 600 落） |
| `font-family: var(--mono)` | `.font_family(cx.theme().mono_font_family.clone())` |
| `border-radius: 7px` | `.rounded(px(7.))`；全圆角 → `.rounded_full()`；主题统一值 `cx.theme().radius`（=7）/ `radius_lg`（=10） |
| `border: 1px solid var(--bd-1)` | `.border_1().border_color(rgb(0xe6e8ec))` |
| `background` / hover / active | `.bg(c)`；`.hover(\|x\| x.bg(hover_c))`；选中态用显式分支 `.when(selected, \|x\| x.bg(active_c))`，不用 `:active` |
| `display: flex; align-items: center` | `h_flex().items_center()`；纵向 → `v_flex()`；`space-between` → `.justify_between()` |
| 文本省略 `text-overflow: ellipsis` | `.text_ellipsis().whitespace_nowrap()` + 容器 `.min_w_0()` / `.overflow_hidden()` |
| `overflow-y: auto; max-height` | `.max_h(px(392.)).overflow_hidden()` 内包 `v_flex().id(..).overflow_y_scroll()`；长列表用 `List` / `UniformList`（forge-ui 现有页用 `DataTable`） |
| `box-shadow` | GPUI 无盒阴影：弹层用 `Dialog` / `Popover` 自带阴影；卡片不画阴影，只靠边框与底色区分 |
| `transition` | 不做过渡动画（原型 0.12s 仅视觉润色）；需要时用 gpui-kit `motion`，非验收项 |
| 状态点 `.dot` | `div().size(px(7.)).rounded_full().bg(c)`；`.dot.spin` → `Spinner::new().color(c.into())`（`Spinner::color` 收 `Hsla`，`Badge::color` 收 `Into<Hsla>` 可直传） |
| 悬浮提示 | `el.tooltip(\|window, cx\| Tooltip::new(text).build(window, cx))`（forge-ui `integration_page.rs:520` 即此写法）。gpui-kit Tooltip 锚定在元素旁、popover 配色、有默认延迟，**不跟随鼠标、不是墨底**；要墨底白字用 `.bg(rgb(0x111827)).text_color(rgb(0xffffff)).text_size(px(12.))` 对 Tooltip 元素覆写，位置与延迟接受组件默认 |
| Toast | `window.push_notification(Notification::info(msg), cx)`；成功 `::success`、失败 `::error` |

### 0.B 令牌 → GPUI

颜色以 **Studio 主题** 注册到 gpui-kit `Theme`，组件（Button / Tag / Input / Dialog / TabBar / Pagination）从主题取色；手册正文里出现的 `--xxx` 变量一律按本表换成 `rgb(0x…)` 或主题字段。

| 令牌 | 值 | GPUI | 主题字段（注册时覆盖） |
|---|---|---|---|
| `--bg-app` | `#f6f7f9` | `rgb(0xf6f7f9)` | `ThemeColor::background` |
| `--bg-surface` | `#ffffff` | `rgb(0xffffff)` | `ThemeColor::popover` / 卡片显式 `.bg(rgb(0xffffff))` |
| `--bg-subtle` | `#f3f4f6` | `rgb(0xf3f4f6)` | `ThemeColor::muted` |
| `--bg-hover` | `#eef0f4` | `rgb(0xeef0f4)` | `ThemeColor::list_hover` / `button_hover` |
| `--bg-active` | `#eaedf2` | `rgb(0xeaedf2)` | `ThemeColor::list_active` / `button_active` |
| `--bd-1` | `#e6e8ec` | `rgb(0xe6e8ec)` | `ThemeColor::border` |
| `--bd-2` | `#d4d8df` | `rgb(0xd4d8df)` | `ThemeColor::input` / 显式边框 |
| `--tx-1` | `#111827` | `rgb(0x111827)` | `ThemeColor::foreground` |
| `--tx-2` | `#4b5563` | `rgb(0x4b5563)` | 正文次要色，显式 `.text_color()` |
| `--tx-3` | `#6b7280` | `rgb(0x6b7280)` | `ThemeColor::muted_foreground` |
| `--tx-4` | `#9ca3af` | `rgb(0x9ca3af)` | 占位 / 元信息，显式 |
| `--ink` / `--ink-hover` | `#111827` / `#272f3f` | `rgb(0x111827)` / `rgb(0x272f3f)` | `ThemeColor::primary` / `primary_hover`（注意：改 `primary` 会波及所有取 primary 的组件——按钮、焦点环、链接、进度条；注册主题后逐组件目检，不符处显式取色） |
| 琥珀 文字 / 点 / 底 / 边 | `#b45309 #d97706 #fffbeb #fde68a` | `rgb(0xb45309)` … | `ThemeColor::warning` / `_hover` / `_foreground`（Tag::warning、Button::warning 自动取） |
| 绿 | `#15803d #16a34a #f0fdf4 #bbf7d0` | 同上 | `ThemeColor::success` 系列 |
| 红 | `#b91c1c #dc2626 #fef2f2 #fecaca` | 同上 | `ThemeColor::danger` 系列 |
| 圆角 | 10 / 7 / 5 | `px(10.)` / `px(7.)` / `px(5.)` | `Theme::radius = px(7.)`，`radius_lg = px(10.)` |
| 字体 | 13px 正文 / 等宽 | `theme.font_size = px(13.)`；`font_family` 含 `Microsoft YaHei UI`、`PingFang SC`、`Segoe UI`；`mono_font_family = ui-monospace, Consolas` | `Theme::font_family / mono_font_family / font_size` |
| `--shadow-pop` | 见原型 | 不实现（用 Dialog / Popover 自带） | — |
| 类型调色板 `TYPE_PALETTE` | 12 色 | `rgb(0x2563eb) rgb(0x7c3aed) rgb(0x0891b2) rgb(0x059669) rgb(0xd97706) rgb(0xdc2626) rgb(0xdb2777) rgb(0x4f46e5) rgb(0x0d9488) rgb(0x9333ea) rgb(0xca8a04) rgb(0x65a30d)` | 常量数组，按类型排序序号取色 |
| 四态高亮边 | `hl #93c5fd/#f8fbff`、`hl-pass #86efac/#f6fef9`、`hl-wait #fcd34d/#fffdf5`、`hl-block #fca5a5/#fff8f8` | 对应 `rgb(0x…)` 边框 + 底色 | — |

### 0.C 组件映射（原型类名 → gpui-kit，签名已核）

| 原型类 / 锚点 | gpui-kit 落点 | 关键参数 |
|---|---|---|
| `.shell` 顶栏 / 图标栏 / 舞台 / 状态栏 | forge-ui 已有 `shell.rs`（`Sidebar` + `SidebarMenu` + `SidebarMenuItem`）；状态栏 → `StatusBar::new().left(..).right(..)` | 顶栏 `h_flex().h(px(42.))`；图标栏 `Sidebar` 折叠态宽是常量 `COLLAPSED_WIDTH = px(48.)`（`sidebar/mod.rs:35`）不可配，**接受 48**（与原型 52 差 4px，已裁决）；状态栏 `.h(px(24.))` |
| `.nav-btn` / `.nav-badge` | `SidebarMenuItem::new(label).icon(..).active(bool).collapsed(true).suffix(Badge)` | 徽标 `Badge::new().count(n).max(99).color(rgb(0xd97706))` |
| `.proj-switch` / `.cmd-btn` | `Button::new(id).label(..).outline()` + `.h(px(26.))`；`Kbd::label("⌘K")` | 胶囊 `.rounded_full()` |
| `.proj-pop` | `Popover::new(id).anchor(..).trigger(Button).content(\|w, cx\| ..).overlay_closable(true)` | 宽 `px(324.)` |
| `.crumbs` / `.crumb-btn` | `Breadcrumb::new().child(BreadcrumbItem::new(label).on_click(..))` | 当前项 `.disabled(true)` + 字重 |
| `.pill` / `.pill.amber·green·red` | forge-ui `widgets::pill(cx, PillVariant, text)`（已存在，等宽、高 20、圆角全）；或 `Tag::new().outline().rounded_full().warning()/success()/danger()` | 可点 pill 用 `Button::new(id).ghost().child(pill)` |
| `.dot` / `.dot.spin` | 见 §0.A；`Spinner::new()` | |
| `.btn` / `.sm` / `.xs` / `.primary` / `.ghost` / `.danger` | `Button::new(id).label(..)`；尺寸 `Sizable`：`.small()`（≈sm）/ `.xsmall()`（≈xs）；变体 `ButtonVariants`：`.primary()` / `.ghost()` / `.danger()`；绿 / 琥珀 → `.success()` / `.warning()` | 高 28 / 24 / 21：`.h(px(..))` |
| `.chip-file` | `Tag::new().outline().rounded(px(5.)).child(mono_text)`，可点时 `Button::new(id).ghost().child(Tag)` | 高 22 |
| `.seg` / `.seg-btn.active` | `TabBar::new(id).segmented().child(Tab::new().label(..)).selected_index(i).on_click(..)`；forge-ui `widgets::segmented` 已有 | 高 22+2 内边距 |
| `.kpi` / `.kpi.active` | `div().id(..).on_click(..)` 纵向：`small` 11px + `strong` 等宽 15.5 650；`.hover(\|x\| x.bg(hover))` | 选中态：`.border_color(bd2)` + 数字下划线用 `div().h(px(1.)).bg(bd2)` |
| `.card` / `.card-head` / `.sub` | forge-ui `widgets::section_block` / `page_header` 已有；`.card-head` = `h_flex().h(px(38.)).px(px(14.)).border_b_1()` | 卡 `.rounded(px(10.)).border_1()` |
| `.dec-card` / `.dec-row` | `v_flex().border_color(rgb(0xfde68a))` + 头 `.bg(rgb(0xfffbeb))`；行 `h_flex().py(px(9.)).px(px(14.))` | |
| `.dense-row` | `ListItem::new(id).selected(sel).on_click(..)` 内放三列 `h_flex()`（主体 `flex_1`、meta、动作）；或自绘 `h_flex().py(px(9.)).px(px(14.)).border_b_1()` | hover 用 `.hover(\|x\| x.bg(rgb(0xfafbfc)))` |
| `.list-cap` / `.pager` | 列表 `List::new(&state)` 或 `v_flex().max_h(px(392.)).overflow_hidden()` + `overflow_y_scroll()`；分页 `Pagination::new(id).current_page(i + 1).total_pages(n).compact().on_click(..)` + 左侧文案 | 单页不渲染分页 |
| `.wb-rail` / `.rail-item` / 三级树 | `let state = cx.new(\|cx\| TreeState::new(cx).items(items))`；渲染 `Tree::new(&state).item(\|item, window, cx\| ..)`（`gpui_kit::base::tree`，`base/src/tree.rs:223/569/580`）；节点 `TreeItem::new(id, label).children(..).expanded(bool)`，折叠由 state 管理并在会话内保持；自绘行缩进 `.pl(px(6./20./62.))`，树线 `div().w(px(1.)).bg(bd1)` | `.tree-more` = `Button::new(id).ghost().label(..)` |
| `.wb-inspector` / `.ins-box` / `.kv` | `DescriptionList::new().bordered(true).label_width(px(68.)).child(DescriptionItem::new(label).value(v))`；forge-ui `widgets::kv_row` 已有 | 右栏 `w(px(310.))` |
| `.cfg-row` / `.cfg-desc` | `Button::new(id).ghost().w_full().child(h_flex()[名称, 描述 ellipsis])` + `.tooltip(..)` | 描述 `text_ellipsis` |
| `.meta-grid`（两列）/ `.stacked`（单列） | `DescriptionList::new().columns(2)` / `.columns(1)` | 键列 68px |
| `.dlg-box` / `.dlg-head` / `.dlg-body` / `.dlg-foot` | `Dialog::new(cx).title(..).w(px(..)).close_button(true).footer(footer).content(\|w, cx\| ..)`；宽 460 / 690 / 800 / 1200 按手册 | 只读弹窗不传 footer；`.max_h(px(..))` 由 content 内滚动容器承担 |
| `.tr-opt` / `.tr-note` | `Radio::new(id).label(..)` 自定义子内容 + `Textarea::new(&state)`（`state: Entity<TextareaState>`）`.h(px(64.))` | 禁用边 `.disabled(true)` + 红字 |
| `.md-wide` | `Markdown::new(text).markdown_extensions(crate::diagrams::markdown::extensions())`（forge-ui 现有用法） | 限宽 `.max_w(px(860.))` 居中 |
| `.doc-image` | 读文件字节 → `Image::from_bytes(ImageFormat::Png, bytes)` → `img(Arc::new(image)).max_w_full()`（forge-ui `diagrams/mod.rs:63` 已有同款用法）；按宽自适应：`.w(px(min(natural, container)))`，高度按比例算；1:1 = 容器 `overflow_scroll()`；解码失败显示占位 | |
| `.tbl` / `.tbl-cap` | `DataTable::new(&entity).small()`（forge-ui 现有）；列宽 `px(..)`；表头固定由 DataTable 自带 | 最大高 `.max_h(px(460.))` |
| `.filter-bar` / `.msel-*` | `h_flex().px(px(14.)).py(px(8.)).bg(rgb(0xfafbfc))`；多选 `Popover::new(id).trigger(Button::new(id).label(文案)).content(\|w, cx\| v_flex().children(Checkbox::new(id).label(k).checked(b).on_click(..)))` | 面板宽 = 触发按钮宽；`Checkbox::label` |
| `.input` / 搜索 | `Input::new(&state)`（`state: Entity<InputState>`，`cx.new(\|cx\| InputState::new(window, cx).placeholder(..))`）`.w(px(220.))` | forge-ui `widgets::search_input` |
| `.empty` 空态 | 原型是居中一行灰字：直接 `v_flex().py(px(14.)).child(Label::new(text).text_color(muted))`；需要图标 / 标题时用 `Empty::new().header(EmptyHeader::new().title(EmptyTitle::new()).description(EmptyDescription::new()))` | |
| 加载态 | `Skeleton::new()` 行 | |
| `.xr-node` / `.link-node` / `.dag-node` | 自绘 `v_flex().rounded(px(8.)).border_1().border_color(..).bg(..)`，四态高亮用 `.when(state, ..)` 切换边框与底色 | |
| SVG 连线（`drawBipartiteWires` / `drawDagWires`） | `canvas(\|bounds, _, window, cx\| window.paint_path(path, color))`：按锚点元素 `Bounds`（渲染后 `window.element_bounds()` 或自算）连三次贝塞尔 `PathBuilder::move_to().curve_to()`；箭头用小三角 path。**悬浮不走画布命中**：节点 `on_mouse_enter/on_mouse_leave` 把悬浮锚点写入页面 state，state 派生每条线的颜色与每个节点的四态类，`cx.notify()` 触发整块重绘 | Popover 触发间距默认 4px（原型 6）属已知偏差 |
| `.donut` 环形图 | `PieChart::new(data).inner_radius_ratio(..).pad_angle(..).value(\|d\| d.count as f32).color(\|d\| d.color).label(..).tooltip_value(\|d, v, pct\| ..).interactive(true)` | 尺寸 72；中心文字另叠 `div()` |
| `.vchart` 柱图 | `BarChart::new(data).band(\|d\| d.name).value(\|d\| d.count).fill(\|d\| d.color).label_axis(true).value_axis(true).value_tick_count(3).grid(true).max_band_width(px(28.)).tooltip_value(..)` | 条数上限 20：先截数据再喂 |
| `.mini-bar` | `Progress::new(id).value(pct).color(rgb(0x16a34a))`，`.h(px(5.)).w(px(58.))` | |
| `.kbd` | `Kbd::label("⌘K")` | |
| `.tip` | `Tooltip::new(text).build(window, cx)`（跟随由组件处理） | 不自绘 |

### 0.D 行为规则

| 项 | 规则 |
|---|---|
| 染色 | 只有「等你」（琥珀）与「完成」（绿）染色，红只用于失败 / Bug；其余中性 |
| 悬停 | 浅灰底 `--bg-hover` 或边框 `--bd-2`，**不用黑描边**；黑描边只用于选中 / 焦点 |
| 输入去抖 | 搜索框输入 300 ms 去抖后再读；图表点击 / 多选勾选即时 |
| Tooltip | 全部走 gpui-kit `Tooltip`（锚定元素、组件默认延迟与位置；墨底白字经 Styled 覆写）；文案见各手册；不出现原生气泡 |
| 列表 | 分页拉取 `offset / limit` 每页 10 条；容器最大高 392px 内滚动；多页时底部「第 i / n 页」+ 上一页 / 下一页（首末禁用），单页不显示；计数放卡头右上 |
| 排序 | 同级未完成在前：待评审 / 待验收 / 阻塞 / 待修复 → 进行中 / 无法复现 → 待开始 / 草稿 → 已完成 / 已修复 / 已关闭 / 已废弃；同级保持原序 |
| 空态 | 居中一行灰字 13px `--tx-3`，padding 14px |
| 弹窗 | 只读弹窗无 footer，右上角 `×` 关闭；有动作时 footer 只放该动作；状态流转弹窗保留 footer |
| 列窗口 | 节点列（透视任务列 / Spec 列、DAG、泳道）默认渲染前 20 个节点，超出显示「展开更多（还有 n 个）」逐批放量；首帧渲染节点数与总量无关 |
| 重绘粒度 | GPUI 只在帧与页面两级按需：一次 `cx.notify()` 重建**整页**视图树，无局部重绘。写法约束：① 派生结果未变不 notify（highlight memo、排序 / 过滤结果同值短路）；② 条目数可超过视口的列表必须经 gpui-kit 虚拟列表承载（`uniform_list` / `v_virtual_list` / `List`），禁止 `v_flex` 逐行堆全量条目；③ 同帧多次 notify GPUI 自行合并，页面不做帧内合并 |

## 1. 应用壳（原型锚点：`.shell` `.topbar` `.nav-rail` `.statusbar`，`renderChrome`）

```text
┌ topbar 42px ───────────────────────────────────────────────────────┐
├ nav-rail 48px ┬ stage ──────────────────────────────────────────────┤
│               │                                                   │
├ statusbar 24px ────────────────────────────────────────────────────┤
```

| 区块 | 尺寸与样式 | 内容 | 行为 |
|---|---|---|---|
| 顶栏 | 高 42，白底，下边线 `--bd-1`，左右 padding 12，`space-between` 三组 | 左：`.brand`（20px 墨底白字方标 `F` + 「Forge Studio」）· 竖分隔 1×16 · `.proj-switch`（状态点 + 项目名等宽 12px + ▾，高 26，底 `--bg-subtle`，边 `--bd-1`）· 面包屑 `.crumbs`；中：无；右：`.cmd-btn`「命令面板」+ `.kbd` ⌘K（无同步 pill，已裁决去掉） | 品牌点击回概览；项目切换见 §2；面包屑见 §2.3（命令面板不在本 spec 范围，按钮保留无动作） |
| 图标栏 | 宽 48（`Sidebar` 折叠常量，原型 52 已裁决接受 48），白底，右边线；`.nav-btn` 36×36、圆角 7、图标 17px 线宽 1.7；`.nav-sep` 22×1 | 自上而下：项目管理（`nav-badge` 琥珀计数 = 全部项目待裁决之和）· 分隔 · 专家团 · 技能清单 · Hook · MCP · 知识库；底部设置 | hover `--bg-hover`，active `--bg-active`；点击切页 |
| 状态栏 | 高 24，白底，上边线，11.5px `--tx-3` | 左：`.sb-btn` 待裁决计数（非零琥珀底）· 「N 个工人运行中 · M 槽位」（运行中转圈点）；右：`forge.db`（等宽）· `⌘K 命令面板` | 待裁决按钮点击回概览 |

## 2. 项目切换与面包屑（`renderChrome` 中 `#projPop`、`#crumbs`）

### 2.1 项目切换弹层 `.proj-pop`
- 定位：`.proj-switch` 下方 6px、左对齐；宽 324；白底、边 `--bd-2`、圆角 10、内边距 6。
- 每项 `.proj-pop-item`：padding 8×10、圆角 7、左 `名称(等宽 600 12.5)` + `描述(11px --tx-3)`，右最多三枚 pill：`N 待裁决`（琥珀）或 `清空`（绿）、`N Bug`（红，仅非零）、`N ⟳`（运行中，仅非零）。
- 当前项目 `active`（`--bg-active`）；点击切换项目并关闭；点击弹层外关闭。
- 数据：已登记项目读面（过渡：枚举 `project.runtime_dir`），每项目的三类计数来自 forge-spec / forge-task / bug 内核。

### 2.2 项目名与状态点
- 名称等宽；点颜色：有待裁决 → 琥珀，否则绿。

### 2.3 面包屑 `.crumbs`
- 项之间 `/` 分隔（`--tx-4`）；可点项 `.crumb-btn`（12.5px `--tx-3`，hover 底灰），当前项 `.crumb-cur`（600 字重 `--tx-1`）；slug / 文件名用 `.crumb-mono` 等宽 12px；单级最长 180 / 220px 省略。
- 序列规则：概览 → `概览`；Roadmap 透视 → `slug`；里程碑 → `slug / 里程碑标题`；Bug 台账 → `Bug 台账`；Spec → `slug / spec-slug`（独立 Spec 显示「独立 Spec」），打开了文档再追加 `/ 文件名`。

## 3. 公共弹窗（被各页复用）

### 3.1 文档序列弹窗（`openDocSequenceDialog`，`.doc-wide`）
- 尺寸：宽 1200（上限 94vw），高度随内容、上限 80vh、超出滚动；翻页不改宽。
- 头 `.dlg-head`：文档名 + 右侧「N / M」+ `← 上一个` / `下一个 →`（首末禁用，单文件不显示）+ ×。←/→ 键盘翻页。
- 正文顶部元信息块 `.doc-meta-block`：路径（可点 → 经可注入 opener 发出「打开所属文件夹」请求，裁决 23）/ 类型 · 更新 · 大小 / 关联 AC + 关联任务 或 裁决项。
- 内容：markdown（限宽 860 居中）；图片按宽度自适应（高 ≤ 80vh − 190px），点击切换 1:1 后正文内滚动，图片下方不重复路径；图片不存在时占位「截图文件未找到 + 路径」。
- 底部 chip 列表（多文件时）：每个文件一枚 `.chip-file`，当前项墨色边。

### 3.2 状态流转弹窗（`openTransitionDialog`，宽 460，保留 footer）
- 头 `.dlg-head`：「状态流转 · 类型 标识」+ 当前状态 pill + ×。
- 正文三段：
  1. `.ins-box`「审核证据核验」：`.kv` 列表，每项「检查项 · 结果」，结果绿（通过）/ 琥珀（未通过）；下方最多 4 枚参考文档 `.chip-file`「⌁ 文件名」，点击 → 文档序列弹窗（序列 = 全部参考文档）。
  2. 「可选目标状态」：每条可用边一个 `.tr-opt` 单选卡（padding 9×11、圆角 7；选中墨色边 + 内描边）：`当前 pill → 目标 pill` + 右侧状态 pill（可切换 绿 / 须填说明 琥珀 / 不满足前置条件 红）；下一行边说明 12px；被禁用边内联红字「阻断原因：…」并 `disabled`（透明度 .55）。无边时显示「当前处于终态，无可用合法状态迁移。」
  3. 选中边要求理由时出现「流转说明（必填，记入审计台账）」+ `.tr-note` 文本域（最小高 64）。
- footer：`取消` + `确认切换`（主按钮；无选中边、边被禁用或理由为空时禁用）。
- 人专边与必填理由边按内核规则拒收并提示；确认成功后关闭并 toast。

### 3.3 修订记录卡（`renderHistoryCard`，正本在此；透视 / 里程碑 / 规格详情三页复用，只引用不复述）
- `.card-head`「修订记录」+ `.sub`「N 条」；数据为该对象的流转记录（transitions）与复核记录（reviews）按时间倒序合并。
- 每条 `.dense-row`（不可点）：左 = `from 状态 pill → to 状态 pill`，复核条目为 `review · passed/failed` pill（绿 / 红）；下一行备注 12px `--tx-2`；右侧操作者（`--tx-3`）+ 时间（等宽）。
- GPUI：`section_block` + `ListItem`（无 on_click），pill 用 `widgets::pill`。

### 3.4 节点详情弹窗两型（`openNodeDialog`）
- `stacked`：宽 690，`DescriptionList::columns(1).label_width(px(68.))`，值不折行——用于透视 / 里程碑 / Spec / Spec AC / 产品 AC / 模块 AC 摘要与宿主条目以外的小摘要。
- `wide`：宽 800，`DescriptionList::columns(2)`——用于任务详情、Bug 详情、宿主条目详情。
- 只读无 footer；有「进入…」动作时 footer 只放该动作。

## 4. 左树（项目上下文栏，所有项目页共用；`renderProjectTreeRail`）
- 宽 224，白底，右边线，padding 12，纵向滚动；在各页三栏 / 两栏布局的最左。
- 分区 `.rail-sec`，区间隔：上 14 + 1px 分隔线 + 下 12。
- 行 `.rail-item`：padding 6×8、圆角 5、12.5px `--tx-2`；hover `--bg-hover`；active `--bg-active` + 600。结构 `状态点 · 名称(.grow 省略) · 右侧 .meta(等宽 11px --tx-4) 或 pill`。
- 第一区：`概览`（有待裁决时右侧琥珀 pill 计数，否则 `.meta` = 规格数）、`Bug 台账`（开放数红 pill，否则总数）。
- 第二区：`.rail-title`（11px 600 大写字距 `--tx-3`）`Roadmap · N`；每条 Roadmap 一棵三级树：
  - 一级 `.tree-lvl-1`：`.tree-toggle`（16×16 ▸/▾）+ slug 等宽 12px 600；点击行进 Roadmap 透视，点击箭头折叠。
  - 二级 `.tree-lvl-2`（缩进 20，左侧 1px 竖线在 13px）：状态点（completed 绿 / awaiting_acceptance 琥珀 / in_progress 转圈）+ 标题 + `.meta` `acDone/acTotal`；有子 Spec 时带箭头；点击进里程碑视图。
  - 三级 `.tree-lvl-3`（缩进 62，两条竖线 13 / 47px，等宽 11.5px）：状态点 + slug；点击进 Spec 详情。
- 第三区：`独立 Spec · N`，行同三级无树线；为空显示「暂无独立 Spec」灰字。
- 量控：每层先露 5 个，超出显示 `.tree-more`「展开更多（还有 n 项）」（缩进 20，11.5px `--tx-3`，hover 下划线），点一次全展开（裁决 22）。
- 排序：同级未完成在前（§0.D）。折叠状态会话内保持。数据经 `project_tree` 读模型（studio-read-faces api-usage §3.1）一次调用；读模型落地前过渡为 forge-spec 内核读面。

## 5. 连线画布与悬浮高亮（透视 / 里程碑 / 规格详情共用，正本在此）
- 组件：`common::wire`——节点卡（`v_flex().rounded(px(8.)).border_1()`，四态见下）+ `canvas` 画三次贝塞尔（`PathBuilder::move_to().curve_to()`，控制点取中点垂直切线；箭头用小三角 path）。
- 纯函数 `common::highlight`（不依赖 gpui，function 档单测）：输入 边列表 + 悬浮锚点 + 亲缘父链，输出 每条边的颜色类（上游染色 / 下游蓝 / 淡灰）与 每个节点的态（`hl` / `hl-pass` / `hl-wait` / `hl-block` / `dim` / 正常）。规则：
  - 上游 = 沿 `to → from` 闭包；下游 = 沿 `from → to` 闭包（排除已归上游的边）；
  - 兄弟：仅当悬浮的是子节点，与它同父的其它子节点一起亮；
  - 亲缘只向上：行亮 → 所属卡片亮；卡片因连线而亮不反推其它行；直接悬浮卡片本体时卡内行同亮；
  - 上游边按来源状态染色：completed `#4ade80`、blocked `#f87171`、其它 `#fbbf24`，宽 1.4；下游与兄弟边 `#93c5fd` 1.4；其余 `#e5e7eb` 1；默认 `#cbd5e1` 1.3。
- 四态边框与底色（常量收在 `theme.rs`）：`hl #93c5fd/#f8fbff`、`hl-pass #86efac/#f6fef9`、`hl-wait #fcd34d/#fffdf5`、`hl-block #fca5a5/#fff8f8`，阴影 `0 1px 4px rgba(…,0.08)` 不实现；`dim` 透明度 .22（AC 行 .3）。
- 悬浮不走画布命中：节点 `on_mouse_enter/on_mouse_leave` 把锚点写入页面 state → `highlight` 派生 → `cx.notify()` 整块重绘；两端尺寸为 0 的边不画；卡片级 `mouseenter` 只在事件目标是卡片本身时处理。
- DAG 变体：分层 = 依赖最长路径（无前置 = 0），同层按前置在上一层顺序排；边从前置底边中心到后继顶边中心 − 7px，多入 / 多出端点横向错开 26px；默认色按前置状态、线尾空心三角箭头。分层与排序为纯函数（`common::graph`，function 档）。

## 6. 架构落点（目录、依赖方向、状态模型、导航）

```text
crates/forge-ui/src/
  lib.rs          组合根：窗口装配、apply_studio_theme（替换现有「Studio V2 Light」主题，不并存）
  theme.rs        Studio 主题 + 例外色常量：TYPE_PALETTE、四态色对、状态三色
  shell.rs        Studio 根：顶栏 / 图标栏 / 状态栏、项目切换、面包屑栈、导航订阅
  pages.rs        PageId / PAGES / NavTarget / PageSeed 注册表
  common/         只依赖 gpui-kit，不依赖领域内核
    widgets.rs    pill / section_block / kv_row / segmented / search_input（现 widgets.rs 迁入）
    pager.rs      offset/limit 分页 state + Pagination 渲染
    sort.rs       未完成在前排序（function；秩值由调用方给）
    crumbs.rs     导航栈 → 面包屑序列（function）
    highlight.rs  悬浮高亮纯函数（function）
    graph.rs      DAG 分层、柱图截断、调色板分配（function）
    charts.rs     DonutChart（PieChart 包装）/ TypeBarChart（BarChart 包装）
    dialogs.rs    文档序列弹窗、状态流转弹窗、节点详情弹窗骨架
    wire.rs       连线画布 + 节点卡四态 + 左树
  pages/          既有五页 + project/{overview, roadmap_xray, spec_detail, ledger}
```

```mermaid
flowchart LR
    main["lib.rs 组合根"] --> shell["shell.rs Studio 根"]
    shell --> pages["pages.rs 注册表"]
    pages --> pg["pages/project/* 四页"]
    pages --> legacy["pages/*_page.rs 既有五页"]
    pg --> common["common/* 公共层"]
    legacy --> common
    pg --> kern["领域内核读面：forge-spec / forge-task / forge-dispatch / forge-agents::views / forge-infra::forge_dirs"]
    common --> gpui["gpui-kit"]
```

- **依赖方向**：页面模块之间零依赖，跳转一律经 `NavTarget` 回 Studio 根；`common` 只认识自己的数据结构（节点图、锚点、状态秩），内核类型由页面模块转换后喂入；forge-ui 新增对 forge-spec / forge-task / forge-dispatch / forge-infra 的内部依赖边，开工前先在 `lints` 的 `internal_allowed()` 登记。
- **读面口径**：各 spec AC 中的 `query_roadmap / list_specs / list_tasks / list_bugs / get_bug / query_spec / query_task / forge_dirs` 指 forge-mcp 工具背后的**领域内核服务函数**（如 `forge_spec::service::…`、`forge_task::query::query_task` 含 `QueryInclude` 四节、`forge_infra::forge_dirs::resolve`），forge-ui 直调内核，不经 MCP 层。
- **状态归属**：Studio 根持有——当前项目键、面包屑 / 回跳栈（`NavTarget` 序列）、壳级聚合计数（待裁决徽标、工人 / 槽位）；页面实体持有——筛选与选中、分页游标（offset / limit + 总数缓存）、树折叠、悬浮锚点、图表点击筛选。项目切换 → 清空已挂载视图、重置各页 state、面包屑回「概览」。
- **导航契约**：`NavTarget` 枚举 `Overview / Roadmap{slug} / Milestone{roadmap, id} / SpecDetail{slug, view} / Ledger` + 既有 `Selection`；页面 emit `NavTarget` → `Studio::navigate` 记栈 + 设 pending seed → 目标页 build 时由 `PageSeed` 注入 payload。`PageId` / `PAGES` 由定长数组改为可迭代注册表；项目管理组「一个图标入口（琥珀徽标 = 待裁决聚合）→ 多个子页」，`PageMeta` 增加「导航入口归属」字段，注册表测试随扩。
- **异步读模型**：页面实体持游标，gpui 后台 Task 拉取 → 写 state → `cx.notify()`；不在 build 时同步读盘。
- **取色纪律**：主题字段优先；例外色（TYPE_PALETTE、四态色对、状态三色）只引用 `theme.rs` 常量，页面模块不写裸 hex。
- **排序 helper 签名**：接收秩值（或调用方映射后的 `u8`），字符串 / 内核枚举 → 秩的映射由各页提供，公共层不依赖内核。

## 7. 数据缺口（开工前确认，正文见 project-management.md §5）
- 已登记项目读面（项目切换清单）；内核 list_* 的 offset / limit 支持面（尤其 list_specs、list_tasks）开工前核销。
