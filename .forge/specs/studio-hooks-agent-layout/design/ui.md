# Hooks 页信息架构设计方案（与 MCP 页同构）

```yaml
spec: studio-hooks-agent-layout
档位: ui
参照: crates/forge-ui/src/mcp_page.rs（同构基准）、crates/forge-ui/src/common/widgets/（组件词汇）、.forge/specs/forge-studio/design/ui-design.md §4.16/§4.15
```

## 0. 对账清单（spec AC ↔ 本方案章节）

| AC | 章节 |
|---|---|
| G1 左栏 Agent 清单 + 三态徽标 + 读失败琥珀 | §2 |
| G1 hook select 选项 = 事件名 + 匹配器简写，切换保持规则 | §3 |
| G2 详情卡（事件/匹配器/命令可复制/落点/状态，不可用琥珀） | §4 |
| G2 JSON 片段预览 | §5 |
| G2 说明面板（purpose + fields） | §6 |
| G3 纯函数派生 + 单元测试 | §7 |
| G3 分栏尺寸与 MCP 页一致 | §1 |

---

## 1. 页面布局

### 1.1 分栏尺寸（对齐 MCP 页，逐位取自 mcp_page.rs）

Hooks 页弃用现有 `h_resizable`（hooks_page.rs:589-604，240/860 可拖动分栏），改为 MCP 页同款的**固定左右分栏**：

```mermaid
flowchart LR
    subgraph 页面
        H["页头 page_header（'Hooks' + 'N 个 Agent' 计数）"] --- SPLIT
        SPLIT["h_flex 左右分栏"] --> L["左栏 Agent 清单<br/>固定 285px"]
        SPLIT --> R["右栏 详情区 flex_1<br/>border_l_1 分隔"]
    end
```

| 项 | 值 | 来源（现状真身） |
|---|---|---|
| 左栏宽度 | 固定 `w(px(285.))` | mcp_page.rs:227 |
| 左栏内边距 | `py(px(6.)) .px(px(6.))`，纵向滚动 | mcp_page.rs:230-231 |
| 左右分隔 | 右栏 `border_l_1() .border_color(theme.border)` | mcp_page.rs:304-305 |
| 右栏内容列 | `max_w(px(660.))`，`gap_3()`，外层 `p(px(16.))`，纵向滚动 | mcp_page.rs:314-323 |
| 右栏头行 | `px(px(16.)) .py(px(10.))`，`border_b_1`，`gap_2` | mcp_page.rs:283-286 |
| 空态居中 | `flex_1 .items_center .justify_center`，12.5px muted | mcp_page.rs:266-273 |

与现状差异只有一处：左栏行内容从 hook 入口换成 Agent 卡（§2），右栏头行从「Agent 名 + 状态 pill」换成「hook select + 状态 pill」（§3）。其余尺寸、间距、滚动容器结构逐位照 MCP 页，不自创数值。

### 1.2 1280×820 下的呈现

- 一级图标栏收窄后主区约 1200px：左栏 285 + 右栏约 915，内容列被 `max_w(660)` 钳住，右侧留白与 MCP 页一致，**无横向滚动**。
- 说明面板为浮动面板（`floating_note_panel`，note.rs:135），宽度自带 `clamped_panel_width(viewport_w)` 钳制，不挤压右栏。
- 右栏内容（头行 select + 详情卡 + 片段预览）在 820px 高度下超出一屏，走 `overflow_y_scrollbar`（同 MCP `mcp-detail-scroll`，mcp_page.rs:317-318）。

### 1.3 右栏层次与间距

```mermaid
flowchart TB
    HEAD["头行：hook select + 所选 hook 状态 pill（border_b_1）"]
    HEAD --> COL["滚动内容列 p(16) max_w 660 gap_3"]
    COL --> D1["详情卡 section_block『hook 详情』"]
    COL --> D2["片段预览 section_block『JSON 配置片段预览』"]
    D2 -.浮动.-> P["说明面板 floating_note_panel（右下角停靠，可拖动/折叠）"]
```

纵向顺序固定为：头行 → 详情卡 → 片段预览，块间 `gap_3`（12px，同 MCP 内容列）。说明面板不在内容列流内，浮动于右下（现状 hooks_page.rs:578-579、606 的挂载方式保留）。

### 1.4 空态与读失败态

| 态 | 位置 | 呈现 |
|---|---|---|
| 无 Agent 被选 | 右栏整区 | 居中灰字「未选择 Agent」（逐位同 MCP，mcp_page.rs:272） |
| 所选 Agent 无 hook 入口（`entries` 为空） | 右栏 | 头行 select 显示空选项占位「—（无 hook 入口）」且不可展开；详情区居中灰字「该 Agent 未定义 hook 入口」；片段预览与说明面板不渲染（说明面板沿用现状 `fields.is_empty()` 不挂载规则，hooks_page.rs:578） |
| hooks 文件读不出（`ViewStatus::Unavailable`） | 左栏行徽标 | 琥珀 pill「不可用」，徽标悬停提示显示原因（§2.2） |
| 同上（右栏内） | 详情卡 | 状态行琥珀 pill「不可用」+ 原因灰字（§4.3）；select 选项仍列出（入口定义存在，只是读不出安装态） |

---

## 2. 左栏 Agent 行

### 2.1 行形态

复用 `widgets::entry_card`（common/widgets/entry.rs:36）逐位同 MCP 页（mcp_page.rs:244-256）：

- `name` = Agent 显示名（`catalog::agent_display_names()`，等宽 SEMIBOLD 13px，entry.rs:60-67）。
- `description` = `{N} 个 hook 入口`（该 Agent `entries.len()`，muted 12px）。对应 MCP 行的 format_label 位。
- `builtin` = false（无「内置」pill）。
- `badges` 位 = 单枚安装状态 pill（§2.2）。现状 hooks 页的 mini_badge 多徽标横排（hooks_page.rs:373-384）不再用于左栏——每行只属于一个 Agent，一枚徽标语义即足。
- `toggle` = None。整行点击选中（`on_select` → `HooksEvent::SelectAgent`）。

### 2.2 徽标三态 + 读失败态（对齐 MCP 页 pill variant，mcp_page.rs:82-90）

| 派生条件 | PillVariant | 文案 |
|---|---|---|
| 该 Agent 全部 hook 入口 `installed == Ok(true)` 且非 unavailable | `Green`（Success，tag.rs:99） | 「已安装」 |
| 部分 `Ok(true)`、其余 `Ok(false)` | `Amber`（Warning，tag.rs:100） | 「部分」 |
| 全部 `Ok(false)` | `Default`（Secondary，tag.rs:98，同 MCP「未登记」的灰） | 「未安装」 |
| hooks 文件读不出（`ViewStatus::Unavailable(_)`） | `Amber` | 「不可用」 |

- 读失败态**覆盖**安装态：只要 `ViewStatus::Unavailable`，无论 entries 内 installed 如何，一律琥珀「不可用」（理由见 §7：状态是纯函数派生的单值，读不出时安装态不可信）。
- 现有 `hook_status_pill`（hooks_page.rs:126-135）已含 Green/Default/Amber 三档映射，逻辑直接沿用，仅文案「不可用」语义从单项扩展到整 Agent；新增「部分」档。

### 2.3 悬停提示（读失败原因）

- 形态：gpui-kit tooltip（组件清单内既有提示形态，不新造），挂在该行 pill 上，`tooltip_id` 按行命名（如 `hooks-agent-badge-{ix}`）。
- 内容：一行原因文本，来自 `ViewStatus::Unavailable(reason)` 的 `reason` 原文（如 `hooks.json: 无法读取`），不加工不改写——与 MCP 页 `detail_reason` 的透传口径一致（mcp_page.rs:106-112）。
- 非读失败态徽标不挂 tooltip（无信息可给，不给悬停噪音）。

---

## 3. hook select

### 3.1 位置与宽度

- 位于右栏**头行**（替代 MCP 头行的 Agent 名位置），使用 gpui-kit `Select` 组件（现状已有用例：hooks_page.rs:515-518、`SelectState`）。头行右侧仍放一枚所选 hook 的安装状态 pill（占据 MCP 头行 pill 的位），保持头行两端语义不变。
- select 尺寸 `.small()`（同现状），宽度固定 `w(px(300.))`：容纳最长选项「SubagentStart · Bash(?tool)"」不截断；不做 flex 撑满，避免挤压右侧 pill。

### 3.2 选项文案格式

选项 = 该 Agent `hook_view.entries` 逐项：

| matcher | 文案 |
|---|---|
| `Some("Bash")` | `PreToolUse · Bash` |
| `Some("Bash(?tool)")` | `PreToolUse · Bash(?tool)`（matcher 原文直拼） |
| `None` | `PreToolUse`（无简写段，不显示「—」，避免与详情卡的占位符混淆） |

拼法固定为 `{event_name} · {matcher}`，间隔符 `·`；纯函数 `hook_option_label(entry) -> String` 派生，进 §7 的可测面。

### 3.3 选中保持规则（交互呈现）

- 进入页面：默认选中**左栏第一条 Agent**（MCP 同款 initial，mcp_page.rs:125-133）及其**第一个 hook 选项**。
- 切换 Agent：select 选项整组重建；若切换前选中的 hook 在新 Agent 上存在**同 identity 入口**（`event_name` + `matcher` 均相等，即同一 `HookEntry`），保持选中该 identity；不存在则落新 Agent 的**第一项**。界面上表现为：同名 hook（如 PreToolUse · Bash 在三个 Agent 上都有）切换 Agent 后 select 显示值不变、详情/预览/说明面板换内容；不同 hook 集合的 Agent（如无 matcher 的入口）切换后 select 落到第一项。
- identity 用 `HookEntry` 枚举值而非 index 判断（不同 Agent 的 entries 顺序可能不同），纯函数 `retain_hook(selected: Option<HookEntry>, entries) -> Option<HookEntry>` 进单测（G3）。

---

## 4. 详情卡

### 4.1 形态

`widgets::section_block(cx, "hook 详情", tools, body)`（common/widgets/section.rs:55），逐位同 MCP 页「登记描述」卡（mcp_page.rs:340-385）：`tools` 位放所选 hook 的安装状态 pill，body 为 `kv_row` 纵列（默认键列宽 84，section.rs:116）。

### 4.2 字段顺序

| 键 | 值形态 |
|---|---|
| 事件 | 文本（`event_name`，空时「—」） |
| 匹配器 | 等宽文本（`matcher_text`：None→「—」，沿用 hooks_page.rs:147-149） |
| 执行命令 | `widgets::command_row(cx, "执行命令", "hooks-copy-command", &command, amber)`（section.rs:18）——右侧 `copy_button` 一键复制 |
| 落点 | 等宽灰字 `hooks_file.display()`（MCP「落点」位同款 mono_value，mcp_page.rs:196-202） |
| 状态 | pill + 原因灰字（见 4.3），放末位与 MCP「状态」行同位 |

### 4.3 命令可复制与不可用态

- 复制：沿用 `command_row` 内置 `copy_button(id, text)`（section.rs:50），id 固定 `hooks-copy-command`；点击后按钮自身反馈，无弹层。命令文本等宽 12px。
- 不可用态（文件读不出 **或** `installed == Err(reason)` 命令不可达）：
  - 琥珀标注位置在**状态行**：`PillVariant::Amber`「不可用」+ 同行原因灰字（逐位同 MCP 状态行 reason 形态，mcp_page.rs:364-382），不做整卡变红/变琥珀。
  - `amber = true` 时「执行命令」命令文本与「事件」「匹配器」值染琥珀文字（现状 `kv_value` 的 amber 通道，hooks_page.rs:343-354），提示「以下内容以声明为准、未能核实」。
  - 原因取值优先级：`ViewStatus::Unavailable(reason)` 优先，其次 `installed` 的 `Err(reason)`（同现状 hooks_page.rs:423-426 的 or_else 链）。
- 正常态（`Ok(true/false)`）：状态行 pill Green「已安装」/ Default「未安装」，无原因字，字段值常规色。

---

## 5. 「JSON 配置片段预览」

- 形态：`widgets::section_block(cx, "JSON 配置片段预览", tools, body)`，逐位沿用现状（hooks_page.rs:501-554），仅数据源随 (Agent, hook) 联动。
- `tools` 行组成（现状保留）：`copy_button("hooks-copy-preview", preview)`（可复制整段 JSON）；exe 未定位时追加琥珀 pill「exe 未定位」（hooks_page.rs:526-528）。
- body：`widgets::mono_text_lines(cx, &preview)` 渲染 `HookEntryView.preview` 原文；exe 未定位时面板顶部加一行 muted 说明「未在本机定位到 forge 可执行文件，片段以占位路径展示」（现状文案，hooks_page.rs:543-545）。
- 刷新规则：切换 select 或切换 Agent 即整卡重建（数据为渲染期取数，无缓存态），所见即所选——WYSIWYG（coding.md「产品分层与界面硬约束」）。
- `preview` 为空字符串时：body 渲染 muted 占位「该入口无片段预览」，copy 按钮不渲染（无可复制物不给可复制入口）。

---

## 6. 说明面板

- 复用 `widgets::floating_note_panel`（common/widgets/note.rs:135）整套机制：停靠右下、头部拖拽移动、点头部折叠/展开（现状 hooks_page.rs:265-320 的拖拽/折叠接线全部保留）。
- 标题：`说明 · {agent_display_name}`（现状拼法，hooks_page.rs:286）；Agent 或 hook 切换即重建 fields，面板位置/折叠态保持（面板几何在 `FloatingPanelState`，与内容解耦）。
- 字段行 = `hook_note_fields(entry)`（hooks_page.rs:194-212，逻辑沿用）：
  - 首行「作用」= `purpose`（空则省略该行）。
  - 之后每个 field 一行：名称列 = `display_name`（中文名），正文列 = `{name} · {kind:?} · 必填`（非必填省略「必填」段）——即 `session_id · Text · 必填` 形态。`name`/`kind`/`required` 全部呈现在正文里，不省略 kind。
- `purpose` 与 `fields` 皆空时整面板不挂载（现状规则，hooks_page.rs:578-579）——空态即不渲染，符合「健康状态不占地方」。

---

## 7. 状态派生与词汇表（function 侧接口面）

页面状态纯数据：`(agents: Vec<AgentCard>, selected_agent: Option<usize>, selected_hook: Option<HookEntry>)`；以下均为纯函数（单元测试面，G3）：

| 纯函数 | 输入 → 输出 |
|---|---|
| `agent_badge(view) -> (PillVariant, &'static str)` | HookView → §2.2 四档 |
| `hook_option_label(entry) -> String` | HookEntryView → `事件 · 匹配器` |
| `retain_hook(selected, entries) -> Option<HookEntry>` | Agent 切换的选中保持规则（§3.3） |
| `hook_detail(view, entry) -> 详情派生` | pill 档 + 原因 + amber 布尔 |

### 状态词汇表（本页全部状态，全局唯一词汇）

| 位置 | 状态 | 文案 | 变体 | 说明 |
|---|---|---|---|---|
| 左栏行徽标 / 详情卡状态行 | 全部入口已安装 | 已安装 | `PillVariant::Green` | |
| 左栏行徽标 | 部分入口已安装 | 部分 | `PillVariant::Amber` | 仅左栏（单 hook 无「部分」语义） |
| 左栏行徽标 / 详情卡 | 全部（或该项）未安装 | 未安装 | `PillVariant::Default` | 灰，同 MCP「未登记」 |
| 左栏行徽标 / 详情卡 | hooks 文件读不出 / 命令不可达 | 不可用 | `PillVariant::Amber` | 左栏悬停显原因，详情卡行内显原因 |
| 片段预览 tools | forge exe 未定位 | exe 未定位 | `PillVariant::Amber` | 现状保留 |
| 头行 select 空选项 | 无 hook 入口 | —（无 hook 入口） | 灰字 | 不可展开 |

词汇边界：本页只用「已安装/部分/未安装/不可用」四词，不引入 MCP 页的「已登记/配置无效」（登记语义），不复用 experts 页的「已装/未装」缩写——hooks 域沿用现状 `hook_status_pill` 的「已安装/未安装」全称。

---

## 8. 与现状逐位一致的对照点

1. 分栏数值 285px / 内容列 660px / p16 / gap_3 / border_l_1 —— mcp_page.rs:227、230-231、304-305、319-323。
2. 空态居中「未选择 Agent」—— mcp_page.rs:266-273。
3. 徽标 variant 映射通道 `PillVariant` → `TagPreset` —— common/widgets/tag.rs:96-105，不新造颜色。
4. `entry_card` 行结构（名/描述/徽标位/无 toggle）—— common/widgets/entry.rs:13-93 与 mcp_page.rs:244-256 用法。
5. `command_row`、`section_block`、`kv_row(84)`、`mono_text_lines`、`copy_button` —— common/widgets/section.rs:18/55/116。
6. `floating_note_panel` 拖拽/折叠接线与字段行形态 —— common/widgets/note.rs:135-199 与 hooks_page.rs:265-320。
7. exe 未定位的琥珀 pill 与占位说明文案 —— hooks_page.rs:526-528、543-545 原样保留。

现状将移除的形态：`h_resizable` 分栏（hooks_page.rs:589-604）、左栏 mini_badge 多徽标横排（hooks_page.rs:373-384）、右栏三 Agent 卡纵向堆叠（hooks_page.rs:410-499）、预览 tools 行里的 Agent select（hooks_page.rs:515-518，迁到头行）。
