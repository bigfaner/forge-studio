# studio-ui-kit-reuse 架构设计

Spec：`.forge/specs/studio-ui-kit-reuse/spec.md`（已批准）。本文只做设计，不改代码。

## 0. 前置依赖（先落地的产物是本 spec 的起点）

- `studio-capability-edit` ui-1..ui-4：ui-1（滚动/查看态）已完成；ui-2（宽度/按钮行/开关对比度）进行中；ui-3（toast）、ui-4（18 处 `overflow_y_scroll()` 换 `*_scrollbar`）随后。本 spec 的 G5 规则在其 ui-4 之后才启用拦截。
- `structure-dedup-1` G2：hooks/mcp 页面 helper 提入 widgets。本 spec 的 G2-AC3（hooks/mcp/integration 条目卡片换 ListItem）以其落在 widgets 里的 helper 为输入；helper 最终命名以该 spec 实际落地为准（未核实）。

## 1. 模块图与各层进出规则

```mermaid
graph TD
    subgraph 页面层["页面层 crates/forge-ui/src/*_page.rs + shell.rs"]
        P1[skills_page] 
        P2[experts_page]
        P3[hooks_page / mcp_page / integration_page]
        P4[shell.rs（侧栏与 Studio 状态）]
    end
    subgraph 共享展示层["共享展示层 crates/forge-ui/src/widgets/ 目录模块"]
        W["widgets/mod.rs：只做 re-export（pub use），不含实现<br/>chip.rs / controls.rs / item.rs / desc.rs / feedback.rs / group.rs / tree.rs / page.rs"]
    end
    subgraph 组件库["gpui-kit"]
        G[Tag / DescriptionList / Clipboard / ListItem / Empty / Alert / GroupBox / Tree / Sidebar]
    end
    P1 --> W
    P2 --> W
    P3 --> W
    P4 --> G
    W --> G
    W -.仅 catalog / forge-agents / forge-mcp.-> DOM[crate::catalog + forge-agents + forge-mcp]
    P1 -.状态归约.-> ST[页面自身 Entity 状态]
    P2 -.状态归约.-> ST
```

进出规则（可被 forge-lints 依赖边界检查覆盖，G6-AC2 已有）：

- **widgets 是 Studio 通用组件的唯一入口，在 gpui-kit 之上固化预设**：页面不直接 import gpui-kit 的展示组件（Tag / Alert / Empty / Clipboard / DescriptionList / ListItem / GroupBox），一切用法经 widgets 的预设函数（见第 1.1 节子模块划分与第 2.5 节预设清单）；widgets 子模块内部允许直接用 gpui-kit，把样式裁决（ui-usage.md）固化在预设里。
- widgets/** **不得** import 任何页面模块；对页面的一切回传只能走函数参数里的闭包。mod.rs 只做 re-export，页面侧 import 路径维持 `crate::widgets::*` 不变，拆目录对调用方零改动。
- 页面之间不互相 import；共享的东西只允许沉到 widgets。
- widgets 允许依赖：gpui-kit、`crate::catalog`、forge-agents、forge-mcp（依赖面维持现状；子模块之间允许互相引用，如 item.rs 用 chip.rs 的徽标）。
- 页面特有、gpui-kit 无等价物的组件（`page_header`、`mono_text_block`、`floating_note_panel`）保留在 widgets 的 page.rs，不强行对齐。

### widgets 目录模块划分（G0：单文件 → 目录）

现状 `widgets.rs` 共 24 个顶层 `pub fn`（简报列出的 22 个 + 简报未列的 `agent_select`（widgets.rs:64）、`dialog_footer_buttons`（widgets.rs:87）），全部按职责归入子模块；行号为拆分前现状（未核实拆分后行号，纯移动）：

| 子模块 | 职责 | 现状函数（widgets.rs 行号） |
|---|---|---|
| `chip.rs` | 徽标 / chip / 状态 tag | `mini_badge`（:247）、`pill`（:290）、`install_badges`（:338）、`status_word`（:350）、`status_pill_variant`（:362）、`status_badges`（:387）、`status_pills`（:408）；新增预设 `status_tag` 也落此（见第 2.5 节） |
| `controls.rs` | 按钮与输入控件 | `copy_button`（:113）、`segmented`（:221）、`search_input`（:57）、`agent_select`（:64）、`dialog_footer_buttons`（:87） |
| `item.rs` | 条目 / 列表行 | `entry_card`（:451）、`command_row`（:121） |
| `desc.rs` | 描述行 / 键值表 | `kv_row`（:158）、`split_frontmatter`（:848）、`frontmatter_table`（:979） |
| `feedback.rs` | 反馈提示 | 新增预设 `danger_alert` / `warning_alert` / `empty_state` 落此（现状无对应函数，错误行散在页面里，G3 收敛）；`page_header` 的 trailing 告警不在此 |
| `group.rs` | 分组框 | `section_block`（:187） |
| `tree.rs` | 文件树 | `file_list`（:789） |
| `page.rs` | 页面专属保留项（gpui-kit 无等价物） | `page_header`（:23）、`mono_text_block`（:516）、`mono_text_lines`（:532）、`floating_note_panel`（:692，含 `Docked` 等关联类型）、`markdown_block`（:1027） |

划分判据：一个子模块 = 一类 gpui-kit 目标组件 + 其预设；chip↔Tag、desc↔DescriptionList、item↔ListItem、feedback↔Alert/Empty、group↔GroupBox、tree↔Tree、controls↔Clipboard 等交互控件，一一对应第 2.5 节预设清单，替换发生时改动面收敛在单文件内。`mod.rs` 只写 `mod x; pub use x::*;`，不带任何逻辑。

### 回调注入形态（widgets 不沾页面类型）

widgets 只接受**泛型闭包**，不接受 `Entity<SkillsPage>` 之类的具体页面类型：

```rust
// widgets 侧：只见到闭包
pub fn entry_toggle(
    id: impl Into<ElementId>,
    enabled: bool,
    on_toggle: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> AnyElement;

// 页面侧：页面把自己的 Entity 闭进闭包里再传
widgets::entry_toggle(
    SharedString::from(format!("skill-toggle-{name}")),
    enabled,
    {
        let page = page.clone();          // page: Entity<SkillsPage>
        move |checked, _, cx| page.update(cx, |p, cx| p.toggle_enabled(&name, *checked, cx))
    },
);
```

对 `WeakEntity` 同理：页面在调用点 `page.clone()` 进闭包，widgets 的签名里只出现 `impl Fn(...) + 'static`。唯一例外是已存在的 `agent_select`（签名带 `Entity<AgentSelectState>`，状态实体属于 gpui-kit 自身的 `SelectState`，不违反规则）。

## 2. G2 六个合并函数在 widgets 里的形态

两页共用同一 `catalog::Entry`（`skills_page.rs:27`、`experts_page.rs:27`），这是 detail_head 能直提的前提。

| 函数 | 现状 | 抽取方式 | widgets 签名（固定后） |
|---|---|---|---|
| `detail_head` | 两页自由函数逐字重复（skills_page.rs:653 / experts_page.rs:458） | 参数化抽取（差异：元素 id 前缀、徽标来源、删除/编辑按钮有无） | `detail_head(cx, id_prefix: &'static str, entry: &Entry, busy: bool, badges: AnyElement, on_edit: Option<Rc<DetailAction>>, on_delete: Option<Rc<DetailAction>>, on_install: Rc<DetailAction>) -> AnyElement`；`type DetailAction = dyn Fn(&Entry, &mut Window, &mut App)` 一并上提 |
| `install_pick_row` | 两页自由函数逐字重复（skills_page.rs:796 / experts_page.rs:602） | 参数化抽取（差异：id 前缀、pick 回调指向哪页） | `install_pick_row(id_prefix: &'static str, ix: usize, agent: &'static str, enabled: bool, checked: bool, status: Option<EntryStatus>, border: Hsla, on_pick: impl Fn(&ClickEvent, &mut Window, &mut App) + Clone + 'static, cx: &mut App) -> AnyElement`；页面把 `WeakEntity<Page>` 闭进 `on_pick` |
| `agent_render_block` | 两页自由函数，**形状不同**：skill 是「多个 (rel_path, 文本)」，expert 是「单个路径 + 一段文本」（skills_page.rs:623 / experts_page.rs:429） | 参数化抽取到公共形状 | `agent_render_block(cx, unavailable: Option<String>, files: &[(String, String)]) -> AnyElement`；`unavailable` 走 `mono_text_block`，否则逐对渲染路径行 + `mono_text_lines`；页面把各自的 `SkillView` / `ExpertView` 映射成这两个入参 |
| `entry_toggle` | 两页自由函数逐字重复（skills_page.rs:782 / experts_page.rs:587） | 参数化抽取（差异：id 前缀、目标页状态归约） | 见第 1 节示例；页面闭包持有 `Entity<Page>` |
| `render_report` | 两页方法，逐字重复（skills_page.rs:1561 / experts_page.rs:1259），仅元素 id 前缀不同 | 方法 → 自由函数参数化 | `render_report(cx, id: &'static str, reports: &[ReportLine]) -> Option<AnyElement>`；`ReportLine { ok: bool, text: String }` 结构体上提到 widgets（两页 `state.reports` 若为各自类型，页面做一次映射；是否同型未核实） |
| `render_toolbar` | 两页方法，**行为有差异**：skills 多 agent 下拉与目标目录提示（skills_page.rs:851），experts 只有分段视图（experts_page.rs:658） | 方法 → 自由函数参数化 | `view_toolbar(id: &'static str, view_label: &'static str, options: &[&'static str], selected: usize, on_segment: impl Fn(&usize, &mut Window, &mut App) + 'static, leading: Option<AnyElement>, trailing: Option<AnyElement>) -> AnyElement`；skills 传 `leading=agent_select`、`trailing=目标目录提示`，experts 两者为 `None`；两页各自的 listener 闭进 `on_segment` |

回调路由单测（G2-AC1/AC2）：在测试进程内 `cx.new` 构造最小页面状态（或直接断言闭包触发了状态归约），触发 widgets 函数的回调，断言对应页面状态的 `toggle_enabled` / `pick_agent` / view 切换发生。

## 2.5. 预设（preset）清单（G0-AC2）

预设 = widgets 里以 gpui-kit 组件为底、固化 ui-usage.md 样式裁决的包装函数。每个预设的**样式值正本是 ui-usage.md 对应节**，本节只给签名与裁决值的出处，不复述数值。落点子模块见第 1 节划分表。

| 预设（子模块） | 签名（固定后） | 固定的样式裁决（正本出处） |
|---|---|---|
| `status_tag`（chip.rs） | `pub fn status_tag(id: impl Into<ElementId>, status: StatusTagKind, agent: Option<&'static str>) -> AnyElement`（`agent` 缺省时不带前缀词） | Tag 变体映射与「全部带状态词」裁决：ui-usage.md §2 两表（EntryStatus 六态 + Agent 四态）；中性边框兜底走 Tag::custom(#F1F3F6/#4B5563/#D1D5DB)（§2 对比度兜底） |
| `kv_row`（desc.rs） | `pub fn kv_row(cx: &App, key: &str, value: impl IntoElement) -> AnyElement`（签名不变） | `DescriptionList::horizontal().bordered(false).columns(1).label_width(px(84.))`：ui-usage.md §1.2 #1/#4/#5 |
| `frontmatter_table`（desc.rs） | `pub fn frontmatter_table(cx: &App, entries: &[FrontmatterEntry]) -> AnyElement`（签名不变） | `DescriptionList::horizontal().columns(1).label_width(px(150.))` + 标签 mono 经 `DescriptionText::AnyElement`：ui-usage.md §1.2 #2/#3/#4 |
| `copy_button`（controls.rs） | `pub fn copy_button(id: impl Into<ElementId>) -> impl IntoElement`（`text` 参数删——文字变图标后不再收文案） | `Clipboard::new(id).with_size(Size::Small)` + `.tooltip("复制")` + `.accessibility_label("复制")`：ui-usage.md §1.3 全表 |
| `danger_alert` / `warning_alert`（feedback.rs） | `pub fn danger_alert(id: impl Into<ElementId>, msg: impl Into<SharedString>) -> AnyElement`（warning_alert 同型） | `Alert::error/warning(id, msg).with_size(Size::Small)`，不加 `on_close`、非 banner：ui-usage.md §1.6 #1/#2/#4；banner 型对账横幅不设预设，需要时在调用点 `.banner()`（§1.6 #5） |
| `empty_state`（feedback.rs） | `pub fn empty_state(title: impl Into<SharedString>, content: Option<AnyElement>) -> AnyElement` | `EmptyHeader` + 可选 `EmptyContent` 动作槽，虚线框 + radius xl 接受组件默认：ui-usage.md §1.5 全表 |
| `entry_card`（item.rs） | `pub fn entry_card(card: EntryCard, cx: &App) -> AnyElement`（`EntryCard` 结构体字段不变，调用方零改动，ui-usage.md §3 #7） | ListItem 包装：children 三行 v_flex、开关进 `suffix` 槽、`list_active = #E6ECF5` / `list_hover = #EEF1F5` 令牌、`.px(px(12.)).py(px(10.))`、`.border_b_1()`：ui-usage.md §3 #1–#6 |
| `section_block`（group.rs） | `pub fn section_block(id: impl Into<ElementId>, title: impl Into<SharedString>, tools: Option<AnyElement>, body: AnyElement) -> AnyElement` | `GroupBox::outline()` + title 槽 `h_flex().justify_between()` + `.title_style(text_sm semibold + foreground)`：ui-usage.md §1.7 #1–#4（Fill/Normal 不采用，§1.7 #5） |

### `status_tag` 的输入类型：统一枚举 `StatusTagKind`

现状三个函数各说各话：`status_pill_variant`（widgets.rs:362）把 `EntryStatus` 映射到 PillVariant，`status_badges`/`status_pills`（widgets.rs:387/408）再拼 agent 名与文案，Agent 安装态另有 `install_badges`（widgets.rs:338）自己的变体逻辑。收拢方式——**一个枚举吃下两个来源**：

```rust
pub enum StatusTagKind {
    Installed,          // Tag::success
    Missing,            // Tag::secondary
    Stale,              // Tag::warning
    PendingUninstall,   // Tag::warning
    Foreign,            // Tag::secondary().outline()
    Unknown,            // Tag::secondary().outline()
    HandModified,       // Tag::warning（Agent「被手改」，ui-usage.md §2 Agent 四态）
}

impl From<forge_agents::EntryStatus> for StatusTagKind { /* 六态直映 */ }
impl From<(AgentInstallState)> for StatusTagKind { /* 已装→Installed、未装→Missing、待更新→Stale、被手改→HandModified */ }
```

- Agent 侧四态是 EntryStatus 六态的子集语义（已装=Installed、未装=Missing、待更新=Stale），只有「被手改」是新增档，故枚举取并集七档；Tag 变体映射全落在 `StatusTagKind → Tag 变体` 一处（ui-usage.md §2 两表合并后无冲突：同档两表变体一致）。
- `status_pill_variant` / `status_badges` / `status_pills` 收进 `status_tag` 后删除；`status_word`（widgets.rs:350）保留为纯文案函数被 `status_tag` 内部复用；`install_badges` 改为对每项调 `status_tag` 的薄循环。
- `AgentInstallState` 若在 forge-agents/forge-mcp 侧无现成枚举可复用（未核实），widgets 本地定义并由页面映射，不上提到业务 crate。



## 3. ast-grep 结构规则

### 规则 A：条目卡片同构构造只许出现在 widgets（G2-AC3）

- **判定结构特征**：在页面文件（`skills_page.rs`、`experts_page.rs`、`hooks_page.rs`、`mcp_page.rs`、`integration_page.rs`，widgets.rs 豁免）中出现一条 `v_flex()` 链同时携带：
  - `.when($cond, |$it| $it.bg($sel))` 形态的选中态底色（`bg` 出现在 `.when` 内部）
  - `.on_click($h)`
  - `.border_b_1()`
  三个特征齐备即判为「手写条目卡片」。只命中其一（如页面自有的分区布局、带点击的文件树行）不报，避免误伤页面特有布局。
- **已知漏报面**（写进规则 note）：
  1. 宏定义体内的调用不被匹配；
  2. 链被拆成中间变量分多步拼接时可能不匹配；
  3. 经页面内一层局部 `fn` 间接构造的卡片不匹配（helper 本身应放 widgets，页面内再写 helper 即违规，但规则抓不到这个间接层，靠评审兜）。

### 规则 B：滚动容器拦截（G5）

- **判定结构特征**：三条 `method_call` 形态规则，匹配 `crates/forge-ui/src` 下 `$obj.overflow_y_scroll()` / `$obj.overflow_x_scroll()` / `$obj.overflow_scroll()`；`*_scrollbar` 版本因方法名不同天然不命中，无需正则。
- **已知漏报面**：宏定义体内的调用不被匹配——写进规则 note。
- 正反用例按 AC：invalid 含链中段调用与无轴调用；valid 含 `*_scrollbar`、自有同尾名函数、注释与字符串字面量。

### 规则 C：绕开预设直用 gpui-kit 展示组件即报（G0，随各 preset 落地）

- **判定对象**：七个有预设的 gpui-kit 展示组件各一条规则——`Tag`、`Alert`、`Empty`、`Clipboard`、`DescriptionList`、`ListItem`、`GroupBox`。页面（及 shell.rs）要用它们只能经 widgets 预设（第 2.5 节），这是「widgets 是 Studio 通用组件唯一入口」的机械化。
- **判定特征选 import 面（G0-AC3 评审定稿），不选构造调用**：
  - 两种匹配形态：① `use` 语句——`use gpui_kit::tag::Tag` / `use gpui_kit::Tag` / 混合导入 `use gpui_kit::{Tag, Alert}`（含嵌套花括号路径）；② 全限定路径取用——未 import 而直接 `gpui_kit::ListItem::new(...)` 的就地取用。
  - import 面漏报严格少于构造调用：它覆盖直接取用的全部形态——`ListItem::new(...)` 构造、`.selected(...)` 等链式方法调用、只引用关联类型（如 `ListItem` 的子元素类型）等；纯构造调用特征只是它的真子集，漏掉后两类。
  - 误伤面可控：这七个组件在页面层**没有合法直用场景**（一切用法都该走 widgets 预设，第 2.5 节），import 命中即真违规，不存在「页面偶尔要直用」的豁免需求；widgets 子模块内部的 import 不在 files 范围，天然不报。
  - 各组件入口构造形态（以 gpui-kit 本地源码为准，逐一签名**未核实**）：`Tag::new/custom/success/warning/danger/secondary`（tag.rs）、`Alert::warning/error` 等（alert.rs:77-133）、`Empty` + `EmptyHeader/EmptyContent`（empty.rs:64-82）、`Clipboard::new`（clipboard.rs:37,98）、`DescriptionList::new/horizontal`（description_list.rs:125-151）、`ListItem::new`（list/list_item.rs:46）、`GroupBox::outline` 等（group_box.rs:75-101）——用于核对 use 路径与组件 crate 模块路径的对应，实现时以源码为准。
- **`files` 范围排除 widgets 目录本身**：沿用 test-strategy.md §4.2 的做法——`files` 精确列出页面文件（`crates/forge-ui/src/*_page.rs` 与 `shell.rs`），widgets/** 天然不在范围内，不需要 `inside` 反向豁免，无误伤面。**不**用「宽 files + 排除 widgets 豁免」：那样会把扫描面扩大到 catalog、forge-agents、forge-mcp 等非页面 crate，徒增误伤核查成本。日后若有其它 crate 也要求走预设，把其文件精确加进 files 即可。
- **与规则 A、test-strategy.md §4.2 规则 B 的关系——三者不重复，合并如下**：
  - test-strategy.md §4.2 的「规则 B：页面文件内 `ListItem::new` 即报」是本规则 C 中 ListItem 一条的**特例**——实现时并入规则 C 的 ListItem 条，不再单列；其「D 黑名单同构兜底」语义由规则 A 承担（见下）。
  - 规则 A（三特征手写 `v_flex` 卡）与规则 C 的 ListItem 条**不重叠**：C 拦「页面直用 ListItem 构造」，A 拦「页面不用 ListItem 名字、复制条目卡同构（`v_flex` + 选中底色 + `on_click` + `border_b_1`）」。替换完成后页面再写条目卡必落二者之一：直用组件被 C 报，绕开组件复制同构被 A 报。A 保留为兜底同构规则，特征与漏报面注记不变。
  - 合流台账：G5 滚动三条（规则 B 本文件版）不变；规则 C 七条随各自 preset 同一提交落地、同一 gate；规则 A 随 C4（entry_card → ListItem）落地不变。

## 4. 常驻状态实体归属表

| 状态实体 | 归属 | 理由与约束 |
|---|---|---|
| `Entity<TreeState>`（`file_list` → `Tree`） | 页面实体持有，**编辑态与只读态各一**（G4-AC2） | `Tree::new(&Entity<TreeState>, render_item)` 只渲染不持有（gpui-kit `tree.rs:15-42`；`TreeState::new(cx).items(items)` 构造见 tree.rs:199）；widgets 的 `file_list` 签名改为收 `&Entity<TreeState>`，页面在 `render_edit`（编辑草稿树）与查看态（只读预览树）各持一个字段，切换模式互不串状态 |
| `ListState<D>` | **不引入** | G2-AC3 只用 `ListItem`（`list/list_item.rs:46-133`）：选中态经 `.selected(bool)` 显式传入，悬停态组件自带，无需 `List` 虚拟化的 delegate/`ListState`；若后续条目量大到需要虚拟列表再升级（届时另立 spec） |
| 虚拟列表承载（`uniform_list` / `v_virtual_list` / `List`） | 条目数可超过视口行数的列表**必须**经其承载 | GPUI 一帧重建整页视图树，`v_flex` 逐行堆全量条目 = 每帧全量 layout；虚拟列表只 layout 可见行（spec.md「渲染模型与性能约束」）。等高行 `uniform_list`（`Tree` 内部即此，base/src/tree.rs:510），变高行 `v_virtual_list`（base/src/virtual_list.rs），可选中有 delegate 用 `List` + `ListState`（component/src/list/list.rs） |
| 侧栏用户宽度 `sidebar_width: f32` | `shell.rs` 的 Studio 状态继续持有（shell.rs:77-124） | 换 `SidebarCollapsible::Icon` 后，用户拖出的宽度必须**写进 Sidebar 的 style width**（`.w(px(width))`）才能在展开后恢复：折叠/展开的 Animated 目标宽取 `expanded_width`（gpui-kit `sidebar/mod.rs:97-103`）；style 未设宽度时回落 `DEFAULT_WIDTH`（sidebar/mod.rs:458-461）。shell.rs:234 现有的 `px(self.sidebar_width)` 传参路径保留，改为写进 style |
| `Entity<AgentSelectState>`、`InputState` 等 | 页面持有（现状） | 不变 |

## 5. 落地顺序与提交切分

前置：capability-edit ui-4、structure-dedup-1 G2 完成后才开对应提交。每步独立 gate（单元回归 + 结构断言；截图配对只在收口跑一遍，见 G6）。

| 提交 | 对应 Goal | 内容 | gate |
|---|---|---|---|
| C0 | G0 | **widgets 拆目录模块（纯移动，零行为变化）**：widgets.rs → `widgets/` 目录 + 第 1 节八个子模块划分，mod.rs 只 re-export；调用方 import 路径 `crate::widgets::*` 不变，零改动。预设与规则都不在此步，保证移动与改写不混一批 | 单测回归 + `cargo gate`（零结构差异） |
| C1 | G1 | widgets 内部换实现 + 预设固化：`pill`/`mini_badge` → `Tag::custom`（tag.rs:185）并落 `status_tag` 预设（含 `StatusTagKind` 收拢 `status_pill_variant`/`status_badges`/`status_pills`）、`kv_row`/`frontmatter_table` → `DescriptionList::horizontal().label_width()`（description_list.rs:144-151）、`copy_button` → `Clipboard` + `on_copied`（clipboard.rs:37,98）。签名不变（`copy_button` 去 `text` 参除外），调用点零改动。**规则 C 的 Tag、DescriptionList、Clipboard 三条随同落地** | 单测 + 结构断言 + 规则 C 正反用例 + 截图配对 |
| C2 | G2-AC1 | `detail_head` / `install_pick_row` / `agent_render_block` / `entry_toggle` 上提 widgets（进 item.rs / controls.rs）+ 回调路由单测 | 单测 |
| C3 | G2-AC2 | `render_report` / `render_toolbar` 参数化上提 + 差异分支断言（工具条目标目录提示） | 单测 |
| C4 | G2-AC3 | `entry_card` 预设（item.rs，内部 ListItem）与 hooks/mcp/integration 条目卡片收敛；**规则 A 落地 + 规则 C 的 ListItem 条落地（吸收 test-strategy.md §4.2 规则 B，不再单列）** | 结构断言 + 规则正反用例 + 截图配对 |
| C5 | G3 | 空状态 → `Empty`、校验错误/未找到提示 → `Alert`（alert.rs:77-133），落 `empty_state` / `danger_alert` / `warning_alert` 预设；**规则 C 的 Alert、Empty 两条随同落地** | 元素树断言 + 规则正反用例 + 截图配对 |
| C6a | G4-AC1 | `section_block` → `GroupBox`（group_box.rs:75-101）预设（group.rs），工具槽走标题元素组合；**规则 C 的 GroupBox 条随同落地** | 结构断言 + 规则正反用例 + 截图配对 |
| C6b | G4-AC2 | `file_list` → `Tree` + 页面双 `TreeState`；键盘导航走查（tree.rs） | 状态断言 |
| C6c | G4-AC3 | 侧栏折叠 → `SidebarCollapsible::Icon`，宽度写 style；保留既有侧栏宽度单测 | 走查断言 |
| C7 | G5 | 规则 B 三条（可在 capability-edit ui-4 完成后随时落，不依赖 C0-C6） | `ast-grep test` + `cargo gate` |
| C8 | G6 | 收口：固定场景清单截图配对（掩膜口径）+ `cargo gate` + 依赖边界核对（含规则 C 全量回扫零豁免核对） | 全量 |

顺序约束：C0 是后续一切 widgets 改动的前提，先行落地（纯移动无依赖，可与 capability-edit ui-4 并行——不同文件面）；C4 依赖 structure-dedup-1 的 widgets helper；C7 依赖 capability-edit ui-4；其余按表序即可，C2/C3 可与 C1 并行（都只动 widgets 与两页调用点，冲突面小，仍建议串行提交避免同文件反复解突）。规则 C 各条不设独立提交，一律随其 preset 所在提交落地，保证「预设生效」与「绕开即报」同帧切换、不出现无预设可走却已被拦的窗口期。
