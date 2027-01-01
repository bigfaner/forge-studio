# studio-hooks-agent-layout 测试策略

Spec：`studio-hooks-agent-layout`（档位 ui / function）。本文件只定方案：分层选型、覆盖声明、预算配比、单元用例清单、走查场景拆分与覆盖真空；不落测试代码。

现状依据（已实读）：

- `crates/forge-ui/src/hooks_page.rs`：旧结构 `HooksState(selected_entry, preview_agent_ix, entries, panel)`，左栏 hook 入口 + 三张 Agent 卡；`#[cfg(test)]` 内实际有 **16 个单测**（简报口径 15，以逐条核对为准）。
- `crates/forge-ui/tests/visual/scenarios/hooks.rs`：四场景 `hooks-default / hooks-switch-entry / hooks-switch-agent / hooks-panel-collapse`，全部锚定旧状态字段（`preview_agent_ix`、`active_entry()`、入口列表）与浮动说明面板，随新布局整体失效。
- `crates/forge-agents/src/views.rs`：`HookView { hooks_file, entries: Vec<HookEntryView>, status }`，`HookEntryView { entry, event_name, matcher: Option<&str>, command, preview, installed: Result<bool, String>, purpose, fields }`——单测夹具照此形状合成。
- 真实 Agent 入口（`forge-agents/src/definition.rs`）：Codex / Claude Code = PreToolUse + SubagentStart + SubagentStop + Stop；Antigravity = PreToolUse + SessionStart + Stop（event_name 序列不同，matcher 目前全 None）。
- `crates/forge-ui/src/mcp_page.rs`：MCP 页左栏为**固定宽度** `w(px(285.))`（`mcp-agent-list`），非 resizable；Hooks 页现为 `h_resizable("hooks-split")` 240 / 860。「分栏尺寸一致」的断言以 285 为基准（见走查节）。

## 一、分层选型表

判据恒从装配位置出发；function 档归单元层（纯函数白盒），ui 档归走查层（真实装配链黑盒）。层间不降级不越级。

| 验证对象 | 层 | 理由 |
|---|---|---|
| `(agents, selected_agent, selected_hook)` 派生函数：select 选项、徽标三态、详情/选中保持规则 | 单元（function） | 纯数据结构 + 纯函数，测试进程内直接引用，无装配 |
| `hook_note_fields` / `hook_status_pill` / `mini_badge_state` / `matcher_text` 等既有纯映射 | 单元（function） | 同上，保留夹具改输入形状即可 |
| 左栏 Agent 行显示名 + 徽标颜色、右栏 select 在场、详情/片段/说明面板随切换刷新 | 走查（ui） | 渲染装配（GPUI 元素树、theme、listener 接线）只在真实窗口可观察 |
| 分栏尺寸与 MCP 页一致 | 走查（ui） | 布局约束是装配属性，`ExpectWidth` 读真实 bounds |
| 键盘/点击驱动 select 下拉、复制按钮进入已复制态 | 走查（ui） | 事件接线与组件行为，黑盒驱动 |

被单元覆盖的派生规则（选项生成、选中保持、回落）**不进走查重复断言**；走查只断言「接线在场且随交互刷新」（即派生结果被渲染消费），不逐分支重验规则。

### 预算配比

- 单元层：新派生函数全分支 + 保留的既有纯映射，约 20–25 个用例，表驱动为主——高频回归面，进提交门禁（快层）。
- 走查层：收敛为 4–5 个场景（下节），只收口真实装配链；进走查轮（慢层，`--profile walkthrough`）。
- 精确执行原则：本 spec 改动面 = hooks_page.rs + hooks.rs 走查，执行面即两者，不为安全感给 MCP 页补场景（其分栏常量被 Hooks 页复用即等价覆盖）。

## 二、单元层用例清单（function 档）

派生函数集（由 code-master 接口清单对接；示意签名，以实现为准）：

- `select_options(agents, selected_agent) -> Vec<OptionLabel>`：选项 = 该 Agent `hook_view.entries`，文案 = event_name + 匹配器简写，选项 key 含 matcher。
- `badge_state(agent_entry_states) -> 徽标三态 + 读失败态`（全装 / 部分 / 未装 / 读失败→琥珀）。
- `detail_selection(agents, selected_agent, selected_hook) -> Option<(agent_ix, entry_ix)>`：越界回落。
- 事件侧：`SelectAgent(ix)` / `SelectHook(ix)` 的 apply 保持规则。

三家 Agent 的入口夹具按真实形态合成（示意）：

```text
// 示意——非代码
codex_view   = HookView { entries: [SubagentStart(None), SubagentStop(None), Stop(None)], status: Ready, installed 逐项可配 }
claude_view  = HookView { entries: [SubagentStart(None), SubagentStop(None), Stop(None)], ... }
antigravity_view = HookView { entries: [SessionStart(None), Stop(None)], ... }
```

（PreToolUse 三家都有、不构成区分度，夹具可含可省；**区分度来自 Codex/Claude 的 SubagentStart vs Antigravity 的 SessionStart**，以及入口数 3 vs 3 vs 2——不对齐时 len 级断言必红。）

### 2.1 徽标三态 + 读失败态

- [ ] **U1 全部已安装 → 绿**：`badge_state` 输入该 Agent 三条入口 `installed = Ok(true)` → 绿「已安装」。可红反例：实现漏判任一 `Ok(false)`（部分装被判全装）时此断言与 U2 分支覆盖必有一红。
- [ ] **U2 部分安装 → 琥珀**：SubagentStart `Ok(true)`、SubagentStop `Ok(false)`、Stop `Ok(true)` → 琥珀「部分」。反例：实现只看第一条或全称量词化（全 true/false 才判）时必红。
- [ ] **U3 全部未安装 → 灰**：三条全 `Ok(false)` → 灰「未安装」。反例：默认态误写成绿或琥珀时红。
- [ ] **U4 读失败态 → 琥珀 + 原因**：`hook_view.status = Unavailable("读盘失败")` 时全部入口 `installed = Err(reason)` → 琥珀，且徽标悬停提示携带该 reason（悬停文案派生也应是纯函数输出）。反例：实现把 `Err` 吞成 `Ok(false)`（灰）时红；reason 丢失时红。

### 2.2 select 选项生成

- [ ] **U5 选项随 Agent**：`select_options(agents, ix=Antigravity)` → `[SessionStart, Stop]`（len=2）；ix=Codex → len=3 且含 SubagentStart。反例：实现仍读全局入口清单（旧 entry_cards 语义）时 Antigravity 会多出 SubagentStart，len/名称断言红。
- [ ] **U6 事件名相同但匹配器不同能区分**：夹具注入同一 `event_name = "Stop"`、matcher 分别 `Some("Bash")` / `None` 的两条入口 → 选项 label 不同（`Stop(Bash)` vs `Stop`），且选项 key/index 双双在场。反例：选项 key 只用 event_name 时两条退化为一条（去重或覆盖），断言 len=2 且 label 互异必红。matcher 全 None 是现状常态，此分支是唯一守卫，必须合成非空 matcher 夹具。
- [ ] **U7 无匹配器 → 简写占位**：matcher `None` 的选项文案不带括号尾（不出现 `Stop(—)` 之类），沿用 `matcher_text` 的占位约定。反例：实现无条件 format matcher 时红。

### 2.3 Agent 切换的选中规则

- [ ] **U8 切换 Agent 默认选中第一项**：Codex（选中 Stop, ix=2）→ 切 Antigravity → `selected_hook = Some(0)`（或语义等价的「指向 SessionStart」）。反例：实现保留旧 `selected_hook = Some(2)` 不重置时——该索引在新 Agent 上越界，U8 与 U11（详情回落）至少一条红。
- [ ] **U9 同一入口切换前后都存在 → 保持选中**：Codex 选中 SubagentStop（ix=1）→ 切 Claude Code（SubagentStop 也在 ix=1）→ `selected_hook` 不变，详情仍指向 (Claude Code, SubagentStop)。反例：实现无条件重置为 0 时此断言红（这正是 AC 明文的「保持选中」，与 U8 互补成对，不可合并——保持逻辑与重置逻辑是两条独立代码路径）。
- [ ] **U10 保持按入口身份匹配，不按索引巧合**：夹具构造顺序差——Codex 选中 ix=1，Claude Code 同名入口在 ix=2 → 保持的是「SubagentStop」而非「索引 1」。反例：实现 `selected_hook` 原样搬运索引时红。（若实现采用索引语义则此用例改为钉住索引语义并降级 U10 为文档声明——由 code-master 接口定夺，方案上二选一，不做无声豁免。）

### 2.4 详情选择与回落

- [ ] **U11 详情选择回落**：`selected_hook = Some(9)`（越界）→ `detail_selection` 返回回落项（第一项或 None，按实现约定）且不 panic。反例：实现直接 `entries[selected_hook]` 索引时 panic 红或返回错位详情红。
- [ ] **U12 事件名相同时详情与选项 key 一致**：U6 的双 Stop 夹具下选中第二个 Stop → 详情的 matcher 显示 `—`（另一条显示 Bash）。反例：详情选择按 event_name 查找取第一条时红——这是「选项区分」在详情侧的镜像守卫。

## 三、既有 16 个单测的去留

| 既有单测 | 处置 | 理由 |
|---|---|---|
| `initial_has_no_selected_entry_and_docked_panel` | **改夹具保留** | 新状态 `(agents, selected_agent, selected_hook)` 初值断言（`selected_hook = None` / 第一项，按实现），panel docked 不变 |
| `select_entry_records_index` | **删除** | 旧「入口列表选中」概念消失，由 U8/U9 取代 |
| `active_entry_falls_back_to_first_entry` | **删除**（语义并入 U11） | `active_entry` 的 unwrap_or(0) 回落由新的 `detail_selection` 回落覆盖 |
| `set_preview_agent_records_index` | **删除** | `preview_agent_ix` 被 `selected_agent` 取代，由 U8 覆盖 |
| `set_preview_agent_beyond_agents_falls_back_to_zero` | **改夹具保留** | 越界 Agent ix 回落仍是必须守的不变量（见五节 V3），改到新 apply 语义 |
| `toggle_panel_flips_collapsed_roundtrip` / `collapse_panel_collapses_without_resurrection` / `move_panel_shifts_corner_offsets` / `move_panel_clamps_at_zero` | **原样保留** | 浮动说明面板状态机不受布局重做影响 |
| `status_pill_maps_install_facts_and_unavailability` | **原样保留** | 纯映射不变 |
| `mini_badge_maps_three_install_states` | **原样保留**；U1–U4 是其上层派生的新用例，不合并 | 层级不同：三态映射 vs Agent 级聚合 |
| `matcher_text_placeholders_missing_matcher` | **原样保留** | 被 U7 复用为约定正本 |
| `entry_cards_fallback_takes_first_non_empty_event_name` / `entry_cards_fall_back_to_placeholder_when_every_event_name_is_empty` | **视实现去留**：新结构不再有跨 Agent 拼合 entry_cards，若 `entry_cards_from` 删除则**连带删除**；若派生 select 选项仍复用非空事件名回退逻辑，改夹具保留 | 旧「三家拼一张卡」机制的直接产物 |
| `note_fields_lead_with_purpose_then_field_rows` / `empty_purpose_and_fields_hide_panel` | **原样保留** | `hook_note_fields` 读面不变（spec 明文） |

合计：保留 10（其中改夹具 2）、删除 3、视实现 3；新增 U1–U12。

## 四、走查层（ui 档）场景拆分

`hooks.rs` 四场景整体重写（旧状态字段全部失效）。锚定 id 约定沿用既有风格：新元素在实现时带 `test_support()` 并注册语义 id，走查只锚 id 不写像素坐标（`tests/AGENTS.md` 硬规）。约定 id（示意，实现时与 code-master 对齐）：

- 左栏 Agent 清单容器 `hooks-agent-list`，每行 `hooks-agent-row-{ix}`，行内徽标 `hooks-agent-badge-{ix}`
- 右栏 hook select `hooks-hook-select`；详情区 `hooks-detail`，事件/匹配器/命令/落点 kv 行沿用 `kv-key-*` 形态
- 片段预览区 `hooks-preview`；说明面板 `hooks-note-panel` / `hooks-note-header`（沿用）

### 场景清单（每场景 ≥ 一条会失败的断言）

- [ ] **hooks-agent-default**（对应 G1 AC①）：到页后断言左栏渲染三条 Agent 行（`try_find("hooks-agent-row-2")` 在场、`-3` 不在场——len 锚定，防夹具漂移假绿）；徽标状态经页面状态读出断言（走查读派生结果在场，不重验三态规则——归单元）；`Step::Snapshot`。
- [ ] **hooks-switch-agent-options**（对应 G1 AC② + 走查 AC「三 Agent 间切换 select 选项随 Agent 变化」）：经 select 交互切到 Antigravity（`select_agent("hooks-agent-…", ix)` 式键盘驱动），断言：页面状态 `selected_agent == Antigravity` 且 `selected_hook` 回落第一项（状态断言，接线级）；`Snapshot` 取证选项文案。选项**生成规则本身**不再走查重验（U5 已守）。可红反例：Agent select 事件没接 `SelectAgent`（接线断）时状态断言红。
- [ ] **hooks-switch-select-sync**（对应 G2 三 AC + 走查 AC「切换 select 时详情/片段预览/说明面板同步刷新」）：切 hook 后依次断言 `hooks-detail` 的 kv 行在场、`hooks-preview` 在场、`hooks-note-header` 在场且说明面板未因刷新消失；若 gpui-kit 不公开渲染文本查询则按既有先例（`hooks-switch-agent` 的 eprintln 推导级留痕模式）显式降级留痕，不允许无声降级。可红反例：select 事件没接 `SelectHook` 时详情区不刷新——用前后两次状态读取 + 元素在场差异钉住。
- [ ] **hooks-amber-partial-agent**（对应走查 AC「部分安装 Agent 的琥珀徽标」）：临时 FORGE_HOME 走查根内预置该 Agent 半装 hooks 文件（走查数据经域 service/预置脚本写盘，遵守 `coding.md` 测试夹具依赖边界），断言该行徽标元素的琥珀（`ProbePixel` 于徽标 bounds 取色，或 theme 类名等价断言）。可红反例：徽标映射接错（把聚合态接成单入口态）时颜色必红。
- [ ] **hooks-split-width**（对应走查 AC「与 MCP 页分栏尺寸一致」）：见下。

### 「分栏尺寸与 MCP 页一致」如何断言

MCP 页左栏是固定 `w(px(285.))`（`mcp-agent-list`）。判据两种实现形态，验收前与 code-master 确认落哪一种，不做无声豁免：

1. **Hooks 页也改固定宽度（推荐，同构最彻底）**：在 hooks-split-width 场景对 Hooks 页左栏容器 `hooks-agent-list` 与 MCP 页 `mcp-agent-list` 各下一条 `Step::ExpectWidth { min: px(284.), max: px(286.) }`（±1 容差，先例 `mcp.rs` 对 `kv-key-形态` 用 ±1）。可红反例：实现回归 240 时左栏断言红；右栏再对 `hooks-detail` 断一条 `ExpectWidth`（viewport 1280 下 ≈ 1280 − 285 − 侧栏，与 MCP detail 同算式），两条一起钉住「左右分栏尺寸一致」。
2. **保留 resizable、默认尺寸对齐**：除初始 `ExpectWidth` 外，加一条拖拽后仍受 `size_range` 约束的断言；此形态下「一致」只能指默认值，AC 判定口径须在结算时写明。

## 五、覆盖真空（spec AC 未写、派生逻辑必须守的不变量）

- [ ] **V1 `selected_hook` 越界**：Agent 切换或选项收缩后 `selected_hook` 可能指向不存在索引——`detail_selection` 必须回落且不 panic（U11）。AC 只写了「默认选第一项」与「保持选中」，没写非法态回落。
- [ ] **V2 `agents` 为空 / 某 Agent entries 为空**：`select_options` 返回空时右栏 select 必须有空态（或隐藏），`selected_hook = None`，详情区空态——不得 `unwrap_or(0)` 式硬取第一项。AC 假设三家都有入口，但读面定义允许空。
- [ ] **V3 `selected_agent` 越界**：既有 `SetPreviewAgent` 越界回落 0 的守卫在新 `selected_agent` 上必须延续（保留单测改夹具）。AC 未提。
- [ ] **V4 读失败 ≠ 入口消失**：`status = Unavailable` 时 `entries` 仍由 definition 生成——徽标琥珀（U4）但 **select 选项必须照常在**（数量与 Ready 态一致）。AC 写了「读不出标琥珀」，没写「选项不随读盘失败收缩」。
- [ ] **V5 入口身份匹配的 key 不变量**：U6/U12 的 (event_name, matcher) 复合 key——AC 的「选项文案 = 事件名 + 匹配器简写」暗示了它，但未写成判据；本策略把它钉为不变量。
- [ ] **V6 保持选中语义二选一显式化**：U10 指出「按入口身份保持」与「按索引保持」在入口顺序差异下行为不同；实现选哪种必须在接口清单里声明，测试跟着钉——否则「同一入口保持选中」在顺序差夹具下是假绿。

## 六、替身位置

本被测面无进程外依赖：`HookView`/`HookEntryView` 是纯数据，单测夹具直接合成（测试进程内），不需要 trait 注入缝；走查的磁盘态经隔离子进程的临时 FORGE_HOME 预置（应用进程外的既有机制，非测试配置切换进正式装配）。`catalog::hook_view` 读真实文件只在走查层发生，符合替身位置铁律。核心守卫断言清单即第二节 U1–U12（评审波抽样以其为母体）。
