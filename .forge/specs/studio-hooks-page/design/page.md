# Hooks 页 · 页面契约（设计四件套 · 页面契约部分）

```yaml
spec: studio-hooks-page
created: 2026-12
scope: 页面 layout 契约、组件选型、元素 id 锚点、状态词汇；不含视觉稿与实现
输入: spec.md（方案段已定）、原型 studio-v2.html renderHooksPage、同构先例 mcp_page.rs、widgets.rs、forge-agents/src/views.rs
```

来源标注约定：**[spec]** 来自 spec.md 既有裁决；**[原型]** 来自 studio-v2.html 现状；**[裁决]** 来自用户既有裁决；**[新增]** 本方案新增，附理由。

---

## 1. 布局契约

三栏并排，上方 `page_header`（复用 widgets 页头，标题 "Hooks"，计数 "N 项入口"）。

```mermaid
flowchart LR
    L["左栏 入口列表<br/>240px 固定"] --> M["中栏 按 Agent 分组<br/>resizable 500–800"] --> R["右区 说明面板<br/>浮动停靠右缘"]
```

1280 档主区 ≈1100px 下的像素分配：

| 栏 | 宽度 | resizable | 折叠态 |
|---|---|---|---|
| 左栏（入口列表） | 240px 固定 | 否。入口只有 4 条，无需拖宽 [新增] | 无折叠态 [新增]：4 条列表不挡内容，折叠无收益，不加交互 |
| 中栏（Agent 分组 + 片段预览） | 初始 860px；min 500 / max 无上限（吃剩余宽） | `h_resizable` + `resizable_panel`（同 skills/experts 页先例）[spec] | 无折叠态 [新增]：中栏是主阅读区，永不折叠 |
| 右区（说明面板） | 浮动面板，不占 layout 宽度；初始停靠右缘（offset 16,16，`FloatingPanelState::docked()` 口径）[裁决] | 不参与 `h_resizable`——浮动的拖动即其宽度/位置调节 [新增]（见 §5 判定） | 可折叠为窄标题栏（floating_note_panel 既有行为）[裁决] |

- **[新增]** 左栏固定 240px 的理由：mcp_page 左栏 285px 但只放单行卡；本页每卡有 3 枚 Agent 徽标（PreToolUse 等 4 入口 × 3 Agent），240px 内徽标行 `gap_1` 可容纳 3 枚短徽标；再宽则挤压中栏预览块。左栏不可拖的理由：拖动只服务「看长内容」，入口卡无长内容。
- **[spec]** spec 原文「1280 档主区约 1100px，三栏并排偏紧」由浮动面板化解：右区不参与分宽，中栏独得 860px，比 spec 预期的三等分宽裕（见 §5）。
- **走查锚** [spec]：走查截图在 1280 档主区宽度取证；对照点为左栏 240 / 中栏占满剩余 / 说明面板停靠右缘不遮预览块标题行。

## 2. 左栏 · 入口卡

- **形态**：复用 `entry_card`（widgets.rs）[新增-组合]：name=入口名（mono semibold）、description 留空（HookView 无入口级描述字段）、badges=每 Agent 一枚徽标、active=选中态（bg `secondary_active`，hover `secondary_hover`——entry_card 既有行为）。
- **徽标三态** [裁决+新增]：installed=Ok(true) → `MiniBadgeState::Synced`（agent 显示名）；Ok(false) → `MiniBadgeState::Default`；Err(reason) → `MiniBadgeState::Warn`。
- **[新增]** 不直接调 `install_badges`：该组件只收 `InstallBadge { agent, installed: bool }` 二态，表达不了 Err。改为逐枚调 `mini_badge` 组装徽标行——组合等价、不改 widgets 公共签名；若实现期认定三态徽标行会复用到 hooks-manage，再回 widgets 提三态版本（另行评估，本 spec 不改 widgets）。
- **[新增]** 徽标文字用 Agent 短显示名（与集成页徽标口径一致），Err 徽标不内联原因（太窄），原因在中栏对应 Agent 块内展示——同一条事实只在一个层级展开，避免窄行截断。
- **选中交互**：点击整卡切换 `selected_entry`；默认选中第一条 [原型]（原型 `globalHooks[0]` 兜底同款）。
- **与原型的差异点（声明）**：原型卡上的启用开关（switch）与「内置·只读/自定义」pill 均不搬入——启用态留 `studio-hooks-manage` [spec 不做条款]；本页入口全部来自 Agent 定义正本，无自定义形态。

## 3. 中栏 · 按 Agent 分组

数据全部来自 HookView [spec]：对当前选中入口，按 `catalog::agent_display_names()` 顺序，每 Agent 一块。

每块结构：

1. **块头**：Agent 显示名（semibold）+ 状态 pill [新增]：Ok(true)→Green「已安装」、Ok(false)→Default「未安装」、Err→Amber「不可用」（同 mcp_page `status_pill` 的 variant 分配口径）。
2. **hooks 文件落点行**：`HookView.hooks_file` 绝对路径，mono 11.5px [原型]（原型 blk-tools 内 mono 路径同款）。每个 Agent 块各带自己的落点——`hook_view` 是按 Agent 调用的，落点本就按 Agent 不同。
3. **条目行**（kv_row 结构，同 mcp_page）：
   - 事件：`event_name`（mono）
   - 匹配器：`matcher`（mono；None 显示 `—` [新增]：空值显式占位优于留白，走查可判）
   - 执行命令：`command`（mono）+ 「复制」按钮 [原型-同构]：原型命令在 input 里天然可复制；实现页无 input，复用 mcp_page `command_row` + `copy_button` 的既有形态（clipboard 写入），id 见 §6
4. **异常态** [spec]：
   - `installed: Err(reason)`：该条目行标琥珀（pill Amber「不可用」+ reason 文字，muted 11.5px 排在行内，同 mcp_page detail_reason 排法）。
   - `ViewStatus::Unavailable(reason)`：整个 Agent 块标琥珀——块头 pill Amber「不可用」，块体保留（落点行照显示），条目行整行琥珀 + reason；此时该 Agent 的 `installed` 亦为 Err，行级与块级显示同一 reason 不重复排 [新增]：块级已展示的 reason 行内不再复述。
   - 琥珀取色一律 `soft_amber()`（widgets 既有 token），不自造色 [裁决-soft token 口径]。

无选中入口时不出现（入口列表恒有 ≥1 条）[新增]：定义正本保证 4 条入口，无空态分支，不加空态 UI。

## 4. 片段预览

- **Agent 切换控件：下拉** [裁决-统一]：用户刚裁决技能页用下拉（数量不固定）；本页 Agent 数同由定义正本决定、同样不固定，统一用下拉，不用 `segmented`。下拉落位同原型 `blk-tools`：预览块头右侧放「目标 Agent」select + mono 落点路径。
- **预览块**：section_block「JSON 配置片段预览」（mcp_page `section_block` 同构），块体 `mono_text_block` 渲染 `HookEntryView.preview`（`entry_preview` 产物，含语法缩进的 JSON 文本）[spec]。
- **复制**：preview 整块加「复制」按钮（块头 tools 区，命令行复制之外再给全文复制）[新增]：预览的用途是粘贴进用户 hooks 文件，无复制则需手动框选 mono 块；与命令行复制同词汇（「复制」）。
- **exe 占位口径** [spec]：exe 未定位时页面向 `hook_view` 传占位路径（catalog 既有 exe 定位失败分支），preview 文本天然含占位路径——不在渲染层二次替换。
- **占位说明文案位置** [新增]：块头 tools 区在落点路径旁放一枚 `pill(Amber, "exe 未定位")`；说明文案（"未在本机定位到 forge 可执行文件，片段以占位路径展示" 一句）排预览块体顶部、mono 文本上方一行 muted 12px。理由：说明要贴着被解释的对象（预览文本），放页头或 toast 会被忽略；块头 pill 提供走查可截的可视锚。
- **切换联动**：切下拉 = `SelectAgent` 事件，preview、落点、说明面板三者同步 [spec]；下拉选中值不持久化（页面态）[新增]：本页无存储触点。

## 5. 说明面板 · 浮动 vs 「最右侧」判定

- **形态**：复用 `floating_note_panel`（widgets 既有），内容 `title="说明"` + NoteField 列表：首项「作用」= `purpose`，其后每 `HookFieldDoc` 一项——`display_name` 为名、文本为 `"{kind 标签} · {required 时 '必填' }"` [spec-字段逐项；新增-拼法]。required 标记以文本后缀「必填」呈现（fields 已按 required 优先排序，views.rs `field_docs` 排序直接沿用）；FieldKind 显示为原枚举文本（kind 是既有枚举，不在 UI 层再造同义词）。
- **判定：不冲突，分层调和。**
  - spec「最右侧」定义的是**信息位置与同步关系**：说明面板属于「当前入口 × 当前 Agent」组合、随 Agent 切换同步更新——这是语义层要求，浮动面板完全满足。
  - spec「与中栏经 resizable 共享可拖宽度」是**宽度分配手段**（写 spec 时为 1280 档偏紧给出的对策）；用户裁决的浮动+可拖动是更强的同一诉求解法：面板悬浮于中栏之上，中栏独得全宽，比分宽更彻底地解决「并排偏紧」。用户裁决后于 spec 且具体到组件行为（capability-views 已交付 `floating_note_panel`），故**形态从用户裁决，位置语义从 spec**。
  - 实现口径：面板初始 `FloatingPanelState::docked()`（停靠右缘 offset 16,16）= spec 的「最右侧」落位；可拖动、可折叠窄标题栏、不透明（popover bg 不透明）= 用户裁决；spec 的 resizable 子句在本页不再成立（中栏自行 `h_resizable` 仅服务左/中无需拖动——见 §1，实际不设）。
  - 走查记录需注明此偏差：spec 方案段的 resizable 共享宽度条款被浮动形态取代，属裁决后修订，非实现走样。
- **显隐条件** [裁决-映射]：用户裁决「无落盘差异时整体隐藏」针对 capability-views 的差异说明面板；本页映射为——`purpose` 为空串且 `fields` 为空时整个面板隐藏 [新增]：说明数据全空则面板无信息量，留着是噪声；两者任一非空即显示（views.rs 的 purposes 缺项时 purpose 为 ""，fields 缺项时为空 vec，均有可能）。

## 6. 元素 id 约定（走查锚点）

沿用 `mcp_page` / `entry_card` 的 `{域}-{对象}-{序}` 口径：

| id | 对象 |
|---|---|
| `hooks-entry-list` | 左栏列表容器（滚动容器） |
| `hooks-entry-{ix}` | 第 ix 张入口卡（entry_card 已用 `entry-card-{index}`，传入前约定外部包一层带本 id 的容器 [新增-理由]：entry_card 的 id 是组件内固定格式，走查锚用外层容器，不改组件） |
| `hooks-agent-block-{ix}` | 中栏第 ix 个 Agent 块 |
| `hooks-agent-pill-{ix}` | 该块头状态 pill |
| `hooks-file-{ix}` | 该块 hooks 文件落点行 |
| `hooks-cmd-{ix}` | 该块执行命令行（含复制按钮，按钮 id `hooks-copy-cmd-{ix}`） |
| `hooks-preview` | 片段预览块 |
| `hooks-preview-agent` | 预览块目标 Agent 下拉 |
| `hooks-copy-preview` | 预览整块复制按钮 |
| `hooks-exe-note` | exe 未定位说明行（仅在占位态渲染） |
| `hooks-note-panel` | 浮动说明面板（floating_note_panel 无 id 入参，外层容器包一层 [新增-理由] 同上） |

## 7. 状态词汇 · installed / ViewStatus 视觉映射表

词汇边界：本页只读，「已安装 / 未安装」是安装事实，「不可用」专指读盘失败——三词互斥，不与集成页的「待卸载」等管理态混用（本页无管理态）[新增]。

| 数据态 | 左栏徽标（mini_badge） | 中栏块头 pill | 中栏条目行 | 预览块 | 说明面板 |
|---|---|---|---|---|---|
| `installed: Ok(true)` | Synced（agent 名） | Green「已安装」 | 正常 | 正常渲染 preview | 正常 |
| `installed: Ok(false)` | Default（agent 名） | Default「未安装」 | 正常 | 正常（预览即「将写入」内容）[新增-注] | 正常 |
| `installed: Err(reason)` | Warn（agent 名） | Amber「不可用」 | 琥珀 + reason 行内文字 | 正常渲染（预览不依赖读盘） | 正常 |
| `ViewStatus::Unavailable(reason)` | Warn（agent 名，与 Err 同映射）[新增-注] | Amber「不可用」，块体琥珀 | 琥珀，reason 只在块级展示一次 | 正常；若 exe 同时未定位叠放 exe note | 正常 |
| purpose/fields 全空 | — | — | — | — | 面板整体隐藏 [裁决-映射 §5] |

注（新增）：
- `Ok(false)` 时预览仍渲染 [spec]：「JSON 配置片段预览」的语义就是未安装时展示将写入的内容，非「未安装禁用预览」。
- Unavailable 时左栏 Warn 的理由：徽标空间只容三态，Unavailable 与 Err 同为「该 Agent 侧事实读不出」， Warn 一致；详细区分留给中栏块级。

## 附：与现状/先例的逐位对照点（供实现走查）

- 页头、pill、mono 文本块、section_block/kv_row/command_row：全部与 mcp_page 既有形态逐位一致（间距 px 值直接引用先例）。
- 入口卡与 skills/experts 页 entry_card 逐位一致。
- 说明面板与 capability-views 交付的 floating_note_panel 逐位一致（折叠标题栏、拖动、offset 口径）。
- 原型差异点（已声明、非走样）：启用开关、「+ 新建自定义 Hook」、删除/保存/安装到 Agent 按钮、内置/自定义 pill 均不搬入（spec 不做条款 / 管理归 studio-hooks-manage）。
- spec 偏差点（裁决修订）：说明面板 resizable 共享宽度 → 浮动停靠，见 §5。
