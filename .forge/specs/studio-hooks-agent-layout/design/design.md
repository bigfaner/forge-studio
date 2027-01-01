# 设计：Studio Hooks 页信息架构（Agent 清单 + hook select，与 MCP 页同构）

档位：ui / function。本文汇总四份专家产出，细节以各产出为正本：

| 产出 | 文件 | 面向 |
|---|---|---|
| 架构与边界 | [architecture.md](architecture.md) | 状态形状、派生函数、共用边界、现状去留、读失败兜底 |
| 界面方案 | [ui.md](ui.md) | 布局尺寸、左栏行、select、详情卡、预览、说明面板、状态词汇表 |
| 使用方式 | [ui-usage.md](ui-usage.md) | 使用者操作说明（ui 档位交付物） |
| 测试策略 | [test-strategy.md](test-strategy.md) | 分层、单元用例 U1–U12、旧单测去留、走查场景、覆盖真空 V1–V6 |

## 已定裁决

| 裁决点 | 结论 |
|---|---|
| 「同一入口保持选中」的身份 | 按 `HookEntry` 枚举，不按事件名 + 匹配器 |
| 左栏 Agent 行副标题 | 「N 个 hook 入口」 |

## 数据流

```mermaid
flowchart LR
    HV["catalog::hook_view × 每个 Agent"] --> RED["hooks_agents(views) 归约（build 时一次）"]
    RED --> ST["HooksState { agents, selected_agent, selected_hook, panel }"]
    ST --> OPT["hook_options → select 选项"]
    ST --> BADGE["agent_badge → 左栏徽标"]
    ST --> SEL["resolve_hook → 所选 HookEntryView"]
    OPT & BADGE & SEL --> R["渲染：左栏 entry_card 行 / 右栏 select → 详情 → 预览 / 说明面板"]
```

读面不变：`forge_agents::hook_view` 与 `HookEntryView` 零改动；改动闭包只有 `crates/forge-ui/src/hooks_page.rs` 与走查 `tests/visual/scenarios/hooks.rs`。

## 状态与派生（function）

- `HooksState { agents: Vec<AgentHooksCard>, selected_agent, selected_hook: Option<HookEntry>, panel }`，全部为纯数据；归约与派生函数都留在 `hooks_page.rs`，不进 `common/`、不进 `catalog.rs`。
- `agents` 在 build 时一次归约，此后只读；`apply` 只改选中量与面板状态。
- 切换 Agent 只改 `selected_agent`，`resolve_hook` 在新 Agent 的 entries 中按 `HookEntry` 变体找同身份入口，找不到回落第一项，无入口为 `None`。
- 徽标四态：全部 `Ok(true)` → 绿「已安装」；部分 → 琥珀「部分」；全部 `Ok(false)` → 灰「未安装」；`ViewStatus::Unavailable` 覆盖前三者 → 琥珀「不可用」，悬停显示原因原文。
- select 选项文案 `{event_name} · {matcher}`，无匹配器只显事件名。
- 读失败是数据内标记而非异常路径：entries 仍完整，选项不收缩，详情琥珀「不可用」+ 原因行。详见 architecture.md §4、test-strategy.md V4。

## 界面（ui）

- 分栏改用 MCP 页骨架：左栏固定 285px、右栏 `flex_1` + `border_l_1`、内容列 `max_w(660)` p16 gap_3；移除 `h_resizable`。不向 `common/` 新增 item。
- 左栏行 = `entry_card`：显示名、副标题「N 个 hook 入口」、单枚状态 pill。
- 右栏：头行（hook select 固定 300px + 状态 pill）→ 详情卡（事件 / 匹配器 / 可复制执行命令 / 落点 / 状态行）→「JSON 配置片段预览」；说明面板沿用浮动 `floating_note_panel`，数据源换为 `resolve_hook`。
- 空态：「未选择 Agent」；Agent 无入口时 select 显「—（无 hook 入口）」、详情区「该 Agent 未定义 hook 入口」。
- 1280×820 下无横向滚动。

## 现状代码去留

- 删：`HookEntryCard`、`entry_cards` / `entry_cards_from`、`agent_hook_block`、`mini_badge_state`、`AgentSelectState` / `on_agent_confirmed`、`h_resizable` 分栏。
- 改：`HooksEvent` → `SelectAgent` / `SelectHook`（面板事件不变）。
- 留：`hook_status_pill`、`matcher_text`、`hook_note_fields`、面板拖拽 / 折叠接线、exe 未定位提示与文案。

## 逐 Goal 对齐

| Goal / AC | 设计落点 | 验证 |
|---|---|---|
| G1 左栏 Agent 清单 + 徽标三态 + 读失败琥珀 | ui.md §2、architecture.md §1.3 | 单元 U1–U4；走查 hooks-agent-default、hooks-amber-partial-agent |
| G1 select 选项随 Agent、默认第一项、同身份保持 | ui.md §3、architecture.md §1.2 | 单元 U5–U10；走查 hooks-switch-agent-options |
| G2 详情卡（事件 / 匹配器 / 命令 / 落点 / 状态，不可用琥珀） | ui.md §4 | 单元 U11–U12；走查 hooks-switch-select-sync |
| G2 片段预览随 (Agent, hook) 刷新 | ui.md §5 | 走查 hooks-switch-select-sync |
| G2 说明面板随 (Agent, hook) 同步 | ui.md §6、architecture.md §3 | 既有 `hook_note_fields` 单测保留；走查 hooks-switch-select-sync |
| G3 纯函数派生 + 单元测试 | architecture.md §1、test-strategy.md §二 | U1–U12 |
| G3 走查场景 + 分栏尺寸与 MCP 一致 | ui.md §1、test-strategy.md §四 | 走查 hooks-split-width：左右栏各一条 `ExpectWidth`（285 ±1） |

走查五场景重写 `hooks.rs` 旧四场景；新元素须 `test_support()` 并注册语义 id（`hooks-agent-list`、`hooks-hook-select`、`hooks-detail`、`hooks-preview`）。旧 16 个单测：保留 10（改夹具 2）、删除 3、随 `entry_cards_from` 删除 3。
