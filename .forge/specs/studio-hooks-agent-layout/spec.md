# Studio Hooks 页信息架构：Agent 清单 + hook select，与 MCP 页同构

档位：ui / function（任务档位须为其子集）

## 背景

Hooks 页现有布局（`studio-hooks-page` 交付）是「左栏 hook 入口清单 → 右栏按 Agent 纵向堆叠三张卡」，与 MCP 页「左栏 Agent 清单 → 右栏所选 Agent 详情」不同构：没有 Agent 切换控件，同一 hook 在三个 Agent 上的卡同时铺开（台账 `96235f09`）。本 spec 把 Hooks 页改成与 MCP 页同一信息架构：列表展示 Agent，详情区用 select 切换该 Agent 支持的 hook；不同 Agent 支持的 hook 与事件名不同，select 选项跟随 Agent。

## 范围与关系

- 只重做 `crates/forge-ui/src/hooks_page.rs` 的布局与页面状态；读面不变——`forge_agents::views::hook_view(definition, hooks_file, exe)` 已按 Agent 返回 `HookView { hooks_file, status, entries: Vec<HookEntryView> }`，每个 `HookEntryView` 带该 Agent 上的 `event_name`、`matcher`、`command`、`preview`、`installed`、`purpose`、`fields`，足以支撑「选 Agent → 选 hook → 看详情」。
- `studio-hooks-page` 的页面 AC 由本 spec 取代（其读面已并入 `capability-views`）；`studio-hooks-manage` 的前置关系不变。
- 与 MCP 页共用分栏尺寸与左栏行形态（`mcp_page.rs` 的左栏宽度、徽标样式），差异只在右栏多一个 hook select。
- 不做：hook 的启用、自定义、按单项安装（归 `studio-hooks-manage`）。

## Goals

1. G1 Agent 清单与 hook select
    - AC: 左栏列出 AGENTS 清单中的每个 Agent，每条显示显示名与安装状态徽标：该 Agent 全部 hook 入口已安装为绿「已安装」、部分安装为琥珀「部分」、未安装为灰「未安装」；hooks 文件读不出时该条标琥珀并在悬停提示显示原因（ui）
    - AC: 选中一条 Agent 后，右栏顶部 select 的选项为该 Agent 支持的 hook 入口（来自 `hook_view.entries`，选项文案 = 该 Agent 上的事件名 + 匹配器简写）；切换 Agent 时选项随之变化，默认选中该 Agent 的第一项；同一入口在切换前后都存在时保持选中（ui）
2. G2 hook 详情、片段预览与说明面板
    - AC: select 下方显示所选 (Agent, hook) 的详情：事件、匹配器、执行命令（可复制）、hooks 文件落点与安装状态；状态为不可用（文件读不出或命令不可达）时标琥珀并显示原因（ui）
    - AC: 「JSON 配置片段预览」显示所选 (Agent, hook) 将写入的片段，内容来自 `HookEntryView.preview`，切换 select 或 Agent 即刷新（ui）
    - AC: 最右侧说明面板显示该 Agent 对该 hook 的作用与每个输入字段的含义（`HookEntryView.purpose` 与 `fields`），随 (Agent, hook) 同步（ui）
3. G3 状态派生与走查
    - AC: 页面业务状态为纯数据结构：`(agents, selected_agent, selected_hook)` 下的 select 选项、徽标状态、详情选择由纯函数派生，Agent 切换时 hook 选项变化与选中保持规则有单元测试（function）
    - AC: 走查场景：三个 Agent 间切换时 select 选项随 Agent 变化、切换 select 时详情 / 片段预览 / 说明面板同步刷新、部分安装 Agent 的琥珀徽标；页面布局与 MCP 页左右分栏尺寸一致（ui）

## 验收对照

| 现状 | 目标 |
|---|---|
| 左栏 hook 入口（PreToolUse / SubagentStart / SubagentStop / Stop）带各 Agent 徽标 | 左栏 Agent（显示名 + 安装状态徽标） |
| 右栏三张 Agent 卡纵向堆叠 | 右栏顶部 hook select，下方单张详情 |
| 说明面板按入口 | 说明面板随 (Agent, hook) |
