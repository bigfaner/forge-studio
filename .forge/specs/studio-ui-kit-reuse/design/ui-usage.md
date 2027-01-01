# studio-ui-kit-reuse 界面设计面：手写组件 → gpui-kit 对齐口径

```yaml
spec: studio-ui-kit-reuse
scope: forge-ui 手写展示原子换用 gpui-kit 后的视觉口径裁决（可见变化清单、状态语义、替换目标值）
created: 2026-12
status: 已裁决
依据:
  - Studio 主题 crates/forge-ui/src/lib.rs:22-84（apply_studio_theme / STUDIO_THEME）
  - gpui-kit 本地源码 Z:\project\github\gpui-kit\crates\component\src\
  - 现状实现 crates/forge-ui/src/widgets.rs
约定: 每条裁决三选一——「接受组件默认 / 经变体或实例层调回现状 / 走主题令牌」，并给出目标值
```

---

## 0. 总原则

- **三层样式口径**（spec.md「依据」节）：组件内部细节（悬停色、字号、内边距）实例层改不到，只能走主题令牌或接受组件默认；本涉的外层容器差异（圆角、间距、文字色）用实例层 `Styled` 覆盖。
- **颜色纪律不变**（forge-studio ui-design.md 第 1 节原则 2）：只有「等你」琥珀与「完成」绿染色；中性一律灰。Tag 的 Info / Primary / Color 彩色变体在 Studio 不使用。
- 主题令牌缺口统一处理：Studio 主题目前**没有** `description_list_label`、`description_list_label_foreground`、`list.active_highlight`、`list_active`、`list_hover` 等令牌（lib.rs:22-84），替换涉及的组件按第 1-6 节逐条补齐，不硬编码。

---

## 1. 可见变化清单（逐替换对裁决）

### 1.1 `pill` / `mini_badge` → `Tag`

现状：pill 高 20px、`rounded_full`、文字 11.5px、六种 PillVariant（widgets.rs:295-334）；mini_badge 高约 18px、圆角 4px、文字 10.5px、三种状态（widgets.rs:252-282）。Tag 只支持 Medium/Small/XSmall，Small 档字号 `rems(0.625)`、内边距 `px_1p5/py_0p5`，默认圆角取主题 `radius/2`（tag.rs:251-276）。

| # | 变化点 | 裁决 | 目标值 |
|---|---|---|---|
| 1 | 形状：Tag 默认圆角 radius/2，非全圆 | 实例层调回现状 | 统一 `.rounded_full()`（Tag 提供 rounded_full，tag.rs:217-220），保留胶囊语汇 |
| 2 | 尺寸：Tag Small 档字号小于现状 11.5px | 接受组件默认 | `Tag::small()`；具体像素值随主题 rem 换算，**未核实**精确 px，走查以「不大于现状、不小于 10px 观感」核对 |
| 3 | 六种 PillVariant 的映射 | 变体层 | 见下表 |
| 4 | mini_badge 与 pill 合并为同一组件 | 接受 | 两者都收敛到 Tag；mini_badge 用 Small、pill 用 Medium（或统一 Small，以实现后走查密度定，倾向统一 Small） |
| 5 | Tag 有 1px 边框（所有变体） | 接受组件默认 | 与现状 pill 一致（现状也带 border_1）；中性变体边框对比度见 1.1.3 表注 |

PillVariant → Tag 变体映射：

| PillVariant | 现状三色（bg/fg/border） | Tag 目标 | 说明 |
|---|---|---|---|
| Default | secondary / secondary_fg / border_strong #D1D5DB | `Tag::secondary()` + `.rounded_full()` | 中性实底 |
| Green | soft_green #F0FDF4/#15803D/#BBF7D0 | `Tag::success()` + `.rounded_full()` | 走主题令牌 success.*，软色板 soft_green 仅在 Accent 等无官方变体处保留 |
| Amber | soft_amber #FFFBEB/#B45309/#FDE68A | `Tag::warning()` + `.rounded_full()` | 同上，走 warning.* |
| Red | soft_red #FEF2F2/#B91C1C/#FECACA | `Tag::danger()` + `.rounded_full()` | 同上，走 danger.* |
| Accent | soft_accent #EFF6FF/#1D4ED8/#BDDbFE | `Tag::custom(soft_accent)` + `.rounded_full()` | 官方无「淡蓝软底」变体，Studio 又不用 Info 染色纪律之外的颜色做状态；Custom 三色直取现有 soft_accent()（lib.rs:119-121），不自造新色 |
| Gray | muted / muted_fg / border_strong | `Tag::secondary().outline()` + `.rounded_full()` | 用 outline 与 Default（实底）拉开「灰显」与「中性」的层次，不新增色 |

> 注：success/warning/danger 变体的淡底深字观感与现状软色板（soft_*）**不完全逐位一致**（组件内混色规则不可实例层干预，tag.rs:26-43）。裁决接受主题令牌驱动的官方观感，代价是现状软色板三色对仅保留给 Accent；走查时以「同屏内同类状态颜色可区分」为验收线，不做像素比对。soft_green/soft_red/soft_amber 仍被页面其它非 Tag 用途引用的，保留不动。

### 1.2 `kv_row` / `frontmatter_table` → `DescriptionList::horizontal()`

现状：kv_row 无外框、行底分隔线、标签列 84px 灰字（widgets.rs:163-189）；frontmatter_table 有外框圆角、标签列 150px 灰底 mono、行分隔线（widgets.rs:984-1029）。DescriptionList 默认 `bordered(true)`、3 列、label_width 120px，bordered 时标签格带 `description_list_label` 底色与左右分隔线（description_list.rs:125-136、294-372）。

| # | 变化点 | 裁决 | 目标值 |
|---|---|---|---|
| 1 | kv_row 现状无外框，组件默认带外框与标签底色 | 实例层调回现状 | `DescriptionList::horizontal().bordered(false).columns(1).label_width(px(84.))`；bordered(false) 时组件去内边距（description_list.rs:284-288），行距观感接近现状 |
| 2 | frontmatter_table 现状有外框与灰底标签列 | 接受组件默认 + 实例层 | `DescriptionList::horizontal()` 默认 bordered、`columns(1)`、`label_width(px(150.))`；标签 mono 字体用 `DescriptionItem::new` 的 label 传 `DescriptionText::AnyElement`（mono div）实现——组件不改字体，实例层可达 |
| 3 | 标签底色/字色令牌缺失 | 走主题令牌 | STUDIO_THEME 补 `"description_list.label.background"` 与 `"description_list.label.foreground"`（键名以 gpui-kit theme 令牌表为准，**未核实**精确键名）；目标值对齐现状：底 #F1F3F6（= secondary.background）、字 #6B7280（= muted.foreground） |
| 4 | 默认 3 列布局 | 实例层 | 两处均 `columns(1)`，保持单列键值行；多列能力不在本次引入 |
| 5 | 值格字号组件固定 text_sm | 接受组件默认 | 现状 12.5px，text_sm 观感相当；值内多行（frontmatter 折叠块）由 value 传 AnyElement 多行 div 保留 |

### 1.3 `copy_button` → `Clipboard`

现状：small ghost 文字按钮「复制」，复制后无反馈（widgets.rs:118-123）。Clipboard：ghost 图标按钮 Copy，点击后变 Check 2 秒，支持 tooltip 与 a11y label，默认 XSmall（clipboard.rs:107-167）。

| # | 变化点 | 裁决 | 目标值 |
|---|---|---|---|
| 1 | 文字「复制」变图标 | 接受组件默认 | 图标 Copy ↔ Check；补 `.tooltip("复制")` 与 `.accessibility_label("复制")`，无障碍与可发现性不低于现状文字按钮 |
| 2 | 新增「已复制」勾选反馈 | 接受（这是收益） | 组件默认 2 秒 Check；现状无反馈，属接受的正向变化 |
| 3 | 尺寸变小（XSmall vs small） | 实例层 | `Clipboard::new(id).with_size(Size::Small)`，与相邻 small 控件对齐 |

### 1.4 五份手写条目卡片 → `ListItem`

见第 3 节专述。

### 1.5 空状态 → `Empty`

现状：页面内散写的居中灰字（如 skills_page.rs:1807-1818「请选择一个技能」），无边框。Empty：虚线边框 + radius xl + 居中 header/content 槽（empty.rs:64-82）。

| # | 变化点 | 裁决 | 目标值 |
|---|---|---|---|
| 1 | 新增虚线边框观感 | 接受组件默认 | 虚线框 + radius xl 是组件的「空态」视觉语汇，与原型空态形态一致（ui-design.md 4.1 空态口径），不调回 |
| 2 | 结构 | 接受组件默认 | `EmptyHeader`（media 可省 + title）+ `EmptyContent`（动作按钮，如「去创建」类缺数据给操作，原则 5）；文案沿用各页现状文案 |
| 3 | 面板内小空态（如右栏未选中）是否也带虚线框 | 接受组件默认 | 同一形态统一，不区分大小区；若小容器内显得重，实例层 `.border_0()` 降级——首版不做，留走查定 |

### 1.6 错误行与提示 → `Alert`

现状：错误/提示是纯文字行（琥珀/红字，skills_page.rs:1680-1699），无底无边无图标。Alert：图标 + 淡色底 + 1px 色边 + 可选标题/关闭（alert.rs:176-271）。

| # | 变化点 | 裁决 | 目标值 |
|---|---|---|---|
| 1 | 纯文字行变带底色提示条 | 接受组件默认 | `Alert::warning(id, msg)` / `Alert::error(id, msg)`；variant 混色底由组件内部决定，实例层不动 |
| 2 | 尺寸 | 实例层 | `.with_size(Size::Small)`（py 8px，alert.rs:184），适配行内告警密度 |
| 3 | 文案前缀 | 调整 | 「保存失败：」「读盘失败」等前缀移入 message 正文或 `.title()`，不再靠颜色前缀区分（图标已承载语义） |
| 4 | 是否可关闭 | 接受现状语义 | 现状错误行常驻不消失 → 不加 `on_close`；仅一次性提示（对账横幅类）才给关闭。可关闭与 toast 归 capability-edit 的 d037c326，本 spec 不引入 |
| 5 | 顶部横幅式对账提示（矩阵页等） | 变体层 | `Alert::warning(...).banner()` 用于全宽横幅位；普通行内告警不用 banner |

### 1.7 `section_block` → `GroupBox`

现状：外框圆角 + 头部条（标题 12.5px SEMIBOLD + 右侧工具按钮，头部下有分隔线）+ 无内边距 body（widgets.rs:192-223）。GroupBox：三变体，Outline = border + radius + 内部 p_4 + gap_4，标题在表面上方 muted 字（group_box.rs:141-190）。

| # | 变化点 | 裁决 | 目标值 |
|---|---|---|---|
| 1 | 头部条（底色/分隔线）消失 | 接受组件默认（形态变化） | `GroupBox::outline()`；标题走 `.title()` 槽。头部条是手写层多余装饰，收敛到组件默认的「标题 + 表面」结构 |
| 2 | 标题字色变 muted | 实例层调回 | `.title_style(text_sm semibold + foreground)`，保持标题为主层级而非注脚 |
| 3 | 右侧工具按钮无槽 | 实例层组合 | title 槽传 `h_flex().justify_between().child(标题).child(工具)`；工具按钮沿用现状（如 Clipboard） |
| 4 | 内容出现 p_4 内边距 | 接受组件默认 | 现状 body 贴边，收敛后统一 p_4；视觉密度走查确认 |
| 5 | Fill / Normal 变体 | 不采用 | Studio 分组框一律 Outline，跨页一致 |

### 1.8 `file_list` → `Tree`

见第 4 节专述。

### 1.9 侧栏折叠 → `SidebarCollapsible::Icon`

现状 shell.rs **已经在用** gpui-kit `Sidebar` + `SidebarCollapsible`（shell.rs:7、236-238），折叠宽度用本地常量 54px（shell.rs:21-23），组件库常量为 48px（sidebar/mod.rs:35）。

| # | 变化点 | 裁决 | 目标值 |
|---|---|---|---|
| 1 | 折叠宽度 54 vs 48 的分歧 | 走组件默认 | 删除本地折叠宽度分支，对齐 `COLLAPSED_WIDTH` 48px（sidebar/mod.rs:29-35）；折叠态由组件内部渲染（内容区 p_2、菜单仅图标），实例层不再手拼宽度 |
| 2 | 折叠态观感 | 接受组件默认 | 48px 图标列 + SidebarToggleButton（PanelLeftOpen/Close 图标，sidebar/mod.rs:371-400）；悬停出 tooltip 的现状口径不变（ui-design.md 7 中档描述） |
| 3 | 展开宽度恢复 | 用户裁决：记住拖拽宽度 | 现状 `sidebar_width` 是 Studio 状态字段、拖拽即改它，本就记忆；折叠再展开回到用户拖出的宽度（不退化现状）。实现约束见 architecture.md 第 4 节：宽度须写进 Sidebar 的 style width，否则展开回落 `DEFAULT_WIDTH` |

---

## 2. 六态徽标语义（EntryStatus × Agent 安装态 → Tag）

文案沿用 `status_word`（widgets.rs:355-364）；「已装 / 未装」现状只显示 agent 名不带词（widgets.rs:401-406），**裁决改为全部带状态词**——因为 Tag 化后中性态与「禁用/未装」的区分度问题（台账 fe53aa0b 所指的对比度问题，bug 卡在本项目台账未命中，get_bug 未取到原文，其按钮/开关部分细节**未核实**）要求文字不再缺席语义。Tag 上语义色与文案如下：

| 状态 | 文案 | Tag 变体 | 语义色 | 与现状辨识度对比 |
|---|---|---|---|---|
| Installed | `{agent} 已装` | `Tag::success()` | 绿（success.*） | 现状绿 mini_badge 仅 agent 名，无词；补词后盲区更小 |
| Missing | `{agent} 未装` | `Tag::secondary()` | 中性灰实底 | 现状灰 badge 仅 agent 名；补词后与已装靠色+词双通道区分 |
| Stale | `{agent} 待更新` | `Tag::warning()` | 琥珀（warning.*） | 同现状琥珀 |
| PendingUninstall | `{agent} 待卸载` | `Tag::warning()` | 琥珀 | 与 Stale 同色，靠词区分（同现状） |
| Foreign | `{agent} 外部` | `Tag::secondary().outline()` | 中性灰描边 | 与 Missing 的实底拉开：外部=存在但不受管，描边弱化 |
| Unknown | `{agent} 未知` | `Tag::secondary().outline()` | 中性灰描边 | 同现状 Gray 档；与 Foreign 同形态靠词区分 |

Agent 四态映射（矩阵/执行器口径，对齐 ui-design.md 第 5 节能力分发表）：

| Agent 态 | 文案 | Tag 变体 |
|---|---|---|
| 已装 | `{agent} 已装` | `Tag::success()` |
| 未装 | `{agent} 未装` | `Tag::secondary()` |
| 待更新 | `{agent} 待更新` | `Tag::warning()` |
| 被手改 | `{agent} 被手改` | `Tag::warning()`（琥珀，与 ui-design.md 5「modified 被手改 琥珀问号」一致） |

对比度兜底（对应 fe53aa0b 的教训）：

- 中性态 Tag 的边框走组件默认 `theme.border`（#E5E7EB），在 #F1F3F6 底上区分度低；**裁决走主题令牌**：STUDIO_THEME 的 `border` 保持不变（它服务全局面板分隔），中性徽标若走查不达标，降级方案为 `Tag::custom(bg=#F1F3F6, fg=#4B5563, border=#D1D5DB)`——border 用 border_strong，与现状 pill Default 逐位一致（widgets.rs:298-302）。
- 「禁用态开关与背景区分度」属 Switch 组件，走主题令牌层解决（switch 轨道色），目标：关态轨道与页面背景对比 ≥3:1，具体令牌键名**未核实**，不在此定值——只锁「不硬改组件内部、只动 STUDIO_THEME」的实现约束。
- 深色模式：Studio 当前只注册 Light 主题（lib.rs:22-84），Tag 的 Color/Custom 变体在暗色下有不同混色路径（tag.rs:34-41）；Custom 三色（Accent、中性兜底）为固定 RGB，暗色主题若日后引入需重审，本次不处理。

---

## 3. `entry_card` → `ListItem`：多行条目的摆放

现状 entry_card（widgets.rs:456-518）：纵向三行——① 名称（mono SEMIBOLD 13px）+ 右侧开关同排；② 一行描述（muted 12px，省略号）；③ 徽标行（内置 pill + status badges）。整行可点，active = 整行 #E6ECF5，hover = #EEF1F5（widgets.rs:481-482）。

ListItem（list_item.rs:188-279）：横向 flex、内部 `justify_between`，children 在左、`suffix` 槽在右；selected 态按主题 `list.active_highlight` 决定 `list_active` 底或 accent 底（list_item.rs:260-267）；hover 用组件内部 `tokens.list_hover`（list_item.rs:229-235，实例层 `.hover()` 不可用，注释明确）。

| # | 问题 | 裁决 | 目标值 |
|---|---|---|---|
| 1 | 三行内容放哪 | 实例层组合 | children 传一个 `v_flex`：名称 + 描述 + 徽标行，逐行结构与现状逐位一致（字号、省略、顺序都不动）；ListItem 自身的 `justify_between` 由这个整块 children 满足 |
| 2 | 开关放哪个槽 | 组件槽位 | `suffix` 槽——语义就是「行右侧的常驻控件」，开关点击需 `stop_propagation` 防触发整行选中（现状开关自带，迁移时保留）；不与 check_icon 混用 |
| 3 | 选中态 | 走主题令牌 | 现状是**整行浅蓝 #E6ECF5，无左条**（widgets.rs:465、481；「蓝底左条」描述与源码不符，以源码为准）。STUDIO_THEME 补 `list.active_highlight = true`、`list_active = #E6ECF5`（= secondary_active.background），走查判据：选中行与现状逐位同色；**未核实** list 令牌的 JSON 键名，实现时以 gpui-kit theme 令牌表为准 |
| 4 | hover 色 | 走主题令牌 | `list_hover = #EEF1F5`（= secondary.hover.background）；不可实例层覆盖（list_item.rs:176-179 注释），只能令牌 |
| 5 | 行密度 | 实例层 | ListItem 默认 `py_1 px_3`（list_item.rs:203-205），实例层 `.px(px(12.)).py(px(10.))` 调回现状内边距 |
| 6 | 分隔线 | 实例层 | 现状行间 `border_b_1`（widgets.rs:479-480）→ 实例层 `.border_b_1().border_color(theme.border)` 保留 |
| 7 | 五份重复卡片收敛 | 结构裁决 | skills/experts/hooks/mcp/integration 五处条目卡全部走同一个 widgets 包装函数（内部 ListItem），EntryCard 结构体字段（index/active/name/description/builtin/badges/toggle）签名不变，调用方零改动——这是 spec「换实现不改调用方签名」的落点 |

---

## 4. `file_list` → `Tree`：交互口径

现状 file_list（widgets.rs:794-844）：按 `depth` 手拼缩进（14px/级）的平铺行，行高 26px、mono 12px、active = #E6ECF5；无折叠、无键盘导航。使用处：skills_page.rs:1701（编辑态文件树）与 1911（详情文件树）；树面板头部有「＋ 文件」ghost 按钮（skills_page.rs:1746-1757）。

Tree：`TreeState` 管选中/折叠/键盘，行由调用方 render_item 返回 ListItem，自带垂直滚动条与右键菜单钩子（tree.rs:96-151）。

| # | 问题 | 裁决 | 目标值 |
|---|---|---|---|
| 1 | 哪些目录默认展开 | 实例层裁决 | **全部展开**。现状无折叠即全可见，收敛后默认态必须不丢失任何信息；首层目录多时的「默认只展第一层」留待真实数据走查再裁，首版不做 |
| 2 | 折叠交互 | 接受组件默认 | 目录行点击 = 折叠/展开 + 选中；展开箭头由组件渲染。新增交互，接受 |
| 3 | 键盘导航 | 接受组件默认 | 上下移动、Enter 选中、→/← 展开/折叠、Shift+F10 行菜单（tree.rs 测试锁定的行为，tree.rs:226-259）；具体键位表以组件文档为准，**未核实**全表 |
| 4 | 选中态样式 | 走主题令牌 | render_item 返回的 ListItem `.selected(...)`，与第 3 节同口径：`list_active = #E6ECF5`；hover 同 `list_hover`。判据：文件树选中行与条目列表选中行同色 |
| 5 | 行形态 | 实例层 | 行保持 mono 12px、高 26px：render_item 里 `ListItem::new(id).h(px(26.))` + children 传 mono div（tree.rs 测试示例同法，tree.rs:173-175）；缩进深度由 TreeState 控制，组件默认缩进值**未核实**，接受默认、不再手拼 14px |
| 6 | 「＋ 文件」按钮共存 | 布局裁决 | 按钮留在树面板头部行（标题「文件」+ 按钮，skills_page.rs:1733-1758），**不进树**——它是面板级动作不是节点；Tree 只替换头部以下的部分。新建文件成功后插入 TreeState 并选中该节点 |
| 7 | 标题「文件」小字头 | 保留现状 | file_list 的可选 title（widgets.rs:810-818）在 skills 两处实际传空串（skills_page.rs:1703），详情处另有头部行；收敛后 title 逻辑并入面板头部，不在 Tree 内实现 |
| 8 | 右键菜单 | 不启用 | 现状无右键操作，最小必要原则不引入 `context_menu`（tree.rs:61-68） |

---

## 5. 侧栏折叠态形态

现状（shell.rs:199-245）已经是 gpui-kit Sidebar：

| 态 | 形态 | 裁决后目标 |
|---|---|---|
| 展开 | 宽 168px（可拖 54–320），SidebarMenu 文字项 + 图标，底部折叠按钮 | 拖拽范围与默认值不变；折叠再展开恢复到用户拖出的宽度（用户裁决，见 1.9 表第 3 行） |
| 折叠 | 现宽 54px 手拼 | 48px（组件 `COLLAPSED_WIDTH`，sidebar/mod.rs:35），内容区组件内 p_2 渲染，菜单项只显示图标 |
| 过渡 | 无动画（直接换宽度） | 接受组件默认：200ms ease-in-out 宽度过渡（sidebar/mod.rs:36、587-591）——新增动效，接受 |
| 切换按钮 | 顶部 Expand/Collapse 自绘 SVG（icons.rs:27-28、63-68） | 评估换 `SidebarToggleButton`（组件自带 PanelLeftOpen/Close + aria_expanded，sidebar/mod.rs:371-400）；若现有图标与组件图标观感冲突，保留自绘按钮但接组件折叠状态。此项标记**待实现走查定**，两种都可接受 |

---

## 6. 走查对齐判据汇总

实现完成后逐条核对：

1. 所有状态徽标为胶囊形（rounded_full），绿/琥珀/中性灰三档，全部带状态词。
2. 条目卡选中行 = #E6ECF5 整行，hover = #EEF1F5，行间距与现状一致。
3. 复制按钮点击后图标变勾 2 秒。
4. 错误行有图标、淡色底、色边；无新增可关闭按钮。
5. 分组框为 Outline 形态：无头部条、标题在表面上方、内容有内边距。
6. 文件树默认全展开、可用键盘走完选中；「＋ 文件」仍在面板头部。
7. 侧栏折叠后 48px 纯图标，展开恢复 168px。
8. kv 行无外框；frontmatter 表有外框灰底标签列（150px）。

## 7. 未核实清单

- Tag Small 档在 Studio rem 下的精确像素（1.1 #2）。
- STUDIO_THEME 中 `description_list.label.*`、`list.active_highlight`、`list_active`、`list_hover`、switch 轨道等令牌的**精确 JSON 键名**（1.2 #3、3 #3/#4、2 兜底）——实现时以 gpui-kit theme 模块令牌表为准。
- bug fe53aa0b 原文（get_bug 在本项目台账未命中），其描述取自任务简报转述。
- Tree 键盘键位全表与目录缩进的组件默认值（4 #3/#5）。
- gpui-kit success/warning/danger 变体与现状 soft_* 软色板的观感差异幅度（1.1 表注）。
