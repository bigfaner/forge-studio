# 架构设计：Hooks 页 Agent 清单 + hook select（与 MCP 页同构）

```yaml
spec: studio-hooks-agent-layout
layer: 架构与设计（结构与边界）
date: 2026-12
```

现状基线：`crates/forge-ui/src/hooks_page.rs` 是「左栏 hook 入口卡 + 右栏三张 Agent 卡堆叠」（`render_entry_list` :357、`render_agent_blocks` :410）；同构参照是 `crates/forge-ui/src/mcp_page.rs` 的「左栏 Agent 清单 + 右栏所选 Agent 详情」（`render_agent_list` :218、`render_detail` :261）。读面不变：`forge_agents::hook_view`（`crates/forge-agents/src/views.rs` :208）对每个 Agent 返回 `HookView { hooks_file, status, entries }`，`HookEntryView`（views.rs :64）带 `entry`（`HookEntry` 枚举）、`event_name`、`matcher`、`command`、`preview`、`installed`、`purpose`、`fields`。

```mermaid
flowchart LR
    subgraph build["build 时一次装配（hooks_page.rs）"]
        HV["catalog::hook_view × 3 个 Agent"] --> RED["hooks_agents(views) 纯函数归约"]
        RED --> ST["HooksState { agents, selected_agent, selected_hook, panel }"]
    end
    subgraph derive["纯函数派生（单元测试面）"]
        ST --> OPT["hook_options(state) → 该 Agent 的 select 选项"]
        ST --> BADGE["agent_badge(card) → 左栏徽标 (PillVariant, 文案, reason)"]
        ST --> SEL["resolve_hook(state) → 所选 HookEntryView"]
        ST --> PILL["hook_status_pill(installed, unavailable) → 详情状态胶囊"]
    end
    OPT & SEL --> RENDER["render：左栏 entry_card 行 + 右栏 select → 详情 / 片段预览 / floating note panel"]
```

---

## 1. 纯数据状态与派生的形状

### 1.1 `agents` 装什么

每 Agent 一张纯数据卡（MCP 页 `McpAgentCard` 的对应物），示意：

```rust
// 示意
pub struct AgentHooksCard {
    pub display_name: &'static str,
    pub hooks_file: String,          // 来自 HookView.hooks_file
    pub unavailable_reason: Option<String>, // ViewStatus::Unavailable(reason)
    pub entries: Vec<forge_agents::HookEntryView>, // 原样携带，详情与 select 共用
}

pub struct HooksState {
    pub agents: Vec<AgentHooksCard>,
    pub selected_agent: Option<&'static str>, // display_name，与 McpState.selected 同形
    pub selected_hook: Option<forge_agents::HookEntry>, // 见 1.2
    pub panel: widgets::FloatingPanelState,
}
```

- **归约函数放 `hooks_page.rs`**，不放 `common/`：这是 Hooks 页专属投影（把「同一逻辑入口在各 Agent 上的不同事件名/匹配器」摊平成 per-Agent 清单），MCP 页把 `agent_card` 留在 `mcp_page.rs` :115 是同一归属惯例；`common/` 只收两个以上页面共用的形态。也不放 `catalog.rs`：catalog 是跨页共享读面（skill/expert/mcp 各页都在用），页面私有状态形状进去会污染共享层。
- **签名**（示意）：`fn hooks_agents(views: &[forge_agents::HookView]) -> Vec<AgentHooksCard>`——`agent_display_names()` 与 `HookView` 序列按序 zip（与 `McpState::initial` mcp_page.rs :125 同构）。归约零 IO，纯内存。
- **何时计算**：`build` 时一次（hooks_page.rs :234 现有 `entry_cards(&catalog::user_root())` 的位置），与 `McpState::load`（mcp_page.rs :136）一致。页面无写径（启用/自定义归 `studio-hooks-manage`），状态在整个页面生命周期内不变——`apply` 只改 `selected_agent` / `selected_hook` / `panel` 三个选中量，`agents` 只读。与 MCP 页同构的「选中量变更 + cx.notify 重渲染」模型天然成立。

### 1.2 `selected_hook` 用什么标识

**用 `HookEntry` 枚举**（`HookEntryView.entry`，views.rs :65；定义见 `crates/forge-agents/src/definition.rs` 的 `WorkerStart`/`WorkerStop`/`Stop`/`PreToolUse`）。三个候选里只有它能表达「同一入口」：

| 候选 | 评估 |
|---|---|
| `HookEntry` 枚举 | ✅ 逻辑入口的跨 Agent 稳定身份：Codex/Claude Code 的 `SubagentStart` 与 Antigravity 的 `SessionStart` 是**同一逻辑入口**（worker-start，见 `hooks_config.rs` :483 入口映射），枚举变体在三个 Agent 上同值，切换 Agent 后按变体匹配即可保持选中 |
| 索引 | ❌ 不同 Agent 入口数不同（Antigravity 无 SubagentStop，hooks_config.rs :495 测试佐证），索引在切换后指向错误入口，安全 |
| 事件名 + 匹配器 | ⚠️ 事件名是 per-Agent 映射（`hooks_config.rs::event_name` :40），同一入口跨 Agent 事件名不同，用它匹配恰恰守不住「同一入口保持选中」；匹配器做键冗余且脆弱 |

**派生规则**（示意，全部是 `hooks_page.rs` 内纯函数）：

```rust
// 示意
fn hook_options(state: &HooksState) -> &[HookEntryView]; // 选中 Agent 的 entries；选项文案 = event_name + 匹配器简写
fn resolve_hook(state: &HooksState) -> Option<&HookEntryView>;
// resolve_hook：selected_agent 的 entries 中先找 entry == selected_hook 的项；
// 找不到（切换后该入口不存在）回退第一项；Agent 无入口时 None。
```

- 切 Agent 的事件处理（`apply(SelectAgent)`）**只改 `selected_agent`，不动 `selected_hook`**——「同一入口切换前后都存在时保持选中」的保持逻辑放在 `resolve_hook` 派生侧而非 apply 侧：状态里存的意愿（逻辑入口）不变，解析结果随可选项派生，入口数不同时天然安全（Option + 第一项兜底），且规则集中在单测可覆盖的一个函数里。
- 初始态：`selected_agent = 第一个 Agent`，`selected_hook = 第一个 Agent 的第一个 entry` 的变体（`initial` 时归约完直接定，省去 None 分支；`agents` 为空才落 None）。

### 1.3 派生函数归属

全部留在 `hooks_page.rs`，不抽 `common/`：

- `hook_options` / `resolve_hook` / 徽标派生只服务本页状态形状，`common/` 是跨页共享形态层，单页派生进去违反最小必要（lint `forge-ui-page-no-cross-import` 的反向约束是「共用才下沉」，不是「宁可下沉」）。
- `agent_display_names()` 已在 `catalog.rs` :266，继续复用；`hook_view` 的 catalog 包装 `catalog::hook_view`（catalog.rs :183）不变，仍是唯一读盘缝（lint `forge-ui-no-hooks-config` 保证页面不直触 `hooks_config`）。

---

## 2. 与 MCP 页共用分栏尺寸与左栏行形态的边界

**走既有 common/widgets item，不新增机械：**

- **左栏行形态** = `widgets::entry_card`（common/widgets/entry.rs :36）+ `widgets::pill`。MCP 页已是这个组合（mcp_page.rs :244-256：name=显示名、description=format_label、badges=状态胶囊）。Hooks 页左栏行同构填充：`name = display_name`、`description = hooks 文件名（或落点形态一行）`、`badges = agent_badge 派生的单枚状态胶囊`。`EntryCard.badges` 槽位已承接任意徽标形态，无需新 item。
- **分栏尺寸**：MCP 页左栏是固定 `w(px(285.))` 的 h_flex（mcp_page.rs :226-227），未走 h_resizable；Hooks 页现状是 `h_resizable` 240/860（hooks_page.rs :589-603）。**对齐 MCP 页 = 改用固定 285 左栏 + `flex_1` 右栏的 `h_flex` 容器**（mcp_page.rs :462 的骨架），删掉 h_resizable。AC 要求「布局与 MCP 页左右分栏尺寸一致」，最省的做法就是照抄容器形态，而不是把「分栏容器」抽成共用 item 让两页各自传尺寸——两页一份实现，抄一次比抽象一次便宜（最小必要）。
- **右栏内容块**沿用既有 item：`section_block` / `kv_row` / `command_row` / `mono_text_lines` / `copy_button`（common/widgets/mod.rs :43、:20、:49）——详情（事件/匹配器/执行命令/落点/状态）与「JSON 配置片段预览」两块都是 MCP 页 description_block/preview_block 的同形物。
- **`page_header`**（header.rs）不变，两页已共用。
- 结论：**本 spec 不向 `common/` 新增任何 item**。若后续第三页再出现「Agent 清单左栏」，届时再把「entry_card + pill 的 Agent 行」装配提成共用——现在只有两处且装配差一行，抽提收益为负。

---

## 3. 现状代码的去留

| 现状符号（hooks_page.rs） | 处置 | 理由 |
|---|---|---|
| `HookEntryCard` :23 | **删** | 跨 Agent 摊平的卡形状与新信息架构相反；由 `AgentHooksCard`（per-Agent，含原始 `HookEntryView`）替代 |
| `entry_cards` :82 / `entry_cards_from` :90 | **删** | 「按入口序号对齐多 Agent」的归约（含 "—" 占位、"该 Agent 未定义此入口" 兜底 :107-119）整个失效；替代函数 `hooks_agents` 按 Agent 归约，不存在入口对齐问题 |
| `agent_hook_block` :169 | **删** | 每次渲染重新 `catalog::hook_view` 读盘（:170）且产出右栏三卡数据；新详情直接从 `state.agents` 取卡 + `resolve_hook` 取 entry，读盘只在 build 时一次，渲染零 IO |
| `hook_status_pill` :126 | **保留**（服务对象从「三卡头」变为「详情区状态行」） | 签名 `(installed, unavailable) → (PillVariant, 文案)` 对单条 hook 详情仍精确成立（读盘失败/命令不可达 → 琥珀「不可用」），测试 :700 直接平移 |
| `mini_badge_state` :138 | **删**（连同左栏的逐 Agent mini 徽标渲染 :377-384） | 它只服务旧左栏「每行挂三枚 Agent 徽标」的形态；新左栏每行一枚状态胶囊（与 MCP 同构）。`widgets::mini_badge` 本体（common/widgets/tag.rs :77）保留不动，其它页面在用 |
| `matcher_text` :147 | **保留** | 详情「匹配器」行的占位渲染仍需要 |
| `hook_note_fields` :194 | **保留，原样** | 输入就是 `HookEntryView`，与选中对象解耦；只是调用点的取数来源从「preview_agent_ix + active_entry 读盘」换成 `resolve_hook(state)` |
| `HooksEvent::SelectEntry/SetPreviewAgent` | **改为 `SelectAgent(Option<String>)` / `SelectHook(HookEntry)`** | 与 `McpEvent::SelectAgent`（mcp_page.rs :43）同形；`SelectAgent` 沿用 MCP 的「未知名拒收」（mcp_page.rs :148-155） |
| `AgentSelectState` / `on_agent_confirmed` :20,322 | **删** | 旧的预览 Agent select 被左栏清单点击替代；新增的 hook select 是右栏内的 `SelectState`，按当前 Agent 的 entries 构建，Confirm 事件映射 `SelectHook(entry)` |
| 测试 :610-847 | panel 与 hook_status_pill/matcher_text/hook_note_fields 的用例保留；`entry_cards_*`、`mini_badge` 用例删除，换成 `hooks_agents` 归约与 `resolve_hook` 保持/兜底规则的用例 | G3 AC 要求「Agent 切换时选项变化与选中保持有单元测试」 |

**floating note panel 如何接 (Agent, hook)**：面板机制（`FloatingPanelState/Ctl/Handlers`，common/widgets/note.rs）整体不动——它是与选中对象无关的纯视件。接线只改数据源：

- 标题：`format!("说明 · {selected_agent 显示名}")`（现 :286 的 `preview_agent_ix` 换成派生的当前 Agent）。
- 字段：`resolve_hook(state).map(hook_note_fields)`——随 (Agent, hook) 自动同步，因为 resolve_hook 本身就是 (selected_agent, selected_hook) 的函数。
- 显隐：沿用现规则「fields 为空则不渲染面板」（:578）；读失败/无入口时 resolve 为 None 或 fields 为空 → 面板不出现，不出现空壳面板。

---

## 4. 读失败的可区分兜底态

约定来源：`crates/forge-ui/AGENTS.md` 「读与写的线程」——读失败渲染兜底态，**不得 `.ok()` 后落空态，空数据与读失败必须可区分**。本页的读缝是 `catalog::hook_view`（views.rs :208），该视图层保证零 `Result`：读盘失败折叠为 `HookView.status = Unavailable(reason)`，entries 仍按定义完整产出（`installed = Err(reason)`，views.rs :252-255）。因此**页面状态层永远拿得到完整结构，「读失败」是数据里的一个标记，不是异常路径**——不需要单独的失败状态分支，只需要派生函数消费 `ViewStatus` / `installed::Err`。

- **左栏 Agent 行**：读失败的 Agent 行照常渲染（行存在本身就是「读过了」的证据），徽标走琥珀「不可用」，原因放悬停提示（spec G1 AC；`agent_badge` 派生：`unavailable_reason.is_some()` → 琥珀，其余按 entries 的 installed 全真/部分/全假 → 绿「已安装」/琥珀「部分」/灰「未安装」）。
- **右栏详情**：select 选项照常来自 entries（定义侧事实不受读失败影响），详情区顶部状态胶囊 = 琥珀「不可用」，原因行显示 `unavailable_reason`——即现状 `agent_hook_block` 的 reason_line（:451-458）形态平移到单卡详情。
- **片断预览**：`HookEntryView.preview` 来自定义侧，读失败时仍可渲染（占位 exe 路径的既有提示 :526-546 保留）；不因读失败隐藏预览。
- **真正的空态**只留给「Agent 未定义任何 hook 入口」（`entries.is_empty()` 且非读失败）——右栏给 `widgets::empty_state` 一句中性说明。它与读失败的可区分性由「有无 `unavailable_reason`」承担，恰好满足 AGENTS.md 的可区分要求。
- 说明面板在读失败下不渲染（fields 来自定义侧其实仍有值——若希望读失败时也可见可保留渲染；默认跟随详情「不可用」行，不另设面板失败态，避免一处失败两处兜底文案）。

## 影响面与约定

- 改动闭包：仅 `crates/forge-ui/src/hooks_page.rs` + 其测试；`catalog.rs`、`common/`、`forge-agents` 读面零改动。
- import 边界不变：hooks_page 只经 `crate::catalog` 与 `crate::common::widgets` 取物，页面互不 import（lint `forge-ui-page-no-cross-import`）；hooks 数据只经 `forge_agents::views`（lint `forge-ui-no-hooks-config`）。
- 单测落点：`hooks_page.rs` 内 `#[cfg(test)] mod tests`，覆盖 `hooks_agents` 归约、`resolve_hook` 的保持/兜底/空入口三规则、`agent_badge` 四态——纯函数无 IO，全部可测（G3 AC）。
