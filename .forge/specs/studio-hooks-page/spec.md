# Studio Hooks 页：hook 入口清单、各 Agent 安装状态与配置片段预览

```yaml
spec: studio-hooks-page
created: 2026-12
status: 已批准；读面已并入 capability-views（用户裁决），本 spec 只做页面
前置: studio-shell-skills-experts（应用壳、页面注册表、组件与正本目录）；capability-views（hook_view 与说明面板）
后续: studio-hooks-manage（启用、自定义 hook、按单项安装——本 spec 只做查看）；studio-hooks-agent-layout（页面信息架构改为 Agent 清单 + hook select，取代本 spec 的页面 AC）
参照: .forge/specs/forge-studio/design/prototype/studio-v2.html（renderHooksPage）、.forge/specs/capability-views/design/architecture.md（HookView 字段表）
```

## 用例图

```mermaid
flowchart LR
    U["开发者"] --> H["Hooks 页：选入口 · 看各 Agent 状态与片段 · 看该 Agent 的说明"]
    H --> Shell["应用壳（按页面注册表渲染）"]
    Shell -.建页.-> H
    H --> V["hook_view → HookView<br/>（capability-views 交付）"]
    V --> D["各 Agent 用户级 hooks 文件"]
    V --> DEF["Agent 定义：事件 · 匹配器 · 入口 · 命令格式 · 说明"]
```

## 用户旅程

1. 开发者点侧栏「Hooks」：左栏是定义里的 hook 入口（PreToolUse、WorkerStart、WorkerStop、Stop），每条带各 Agent 的安装徽标。
2. 选中一条：中栏按 Agent 分组，列出事件、匹配器、执行命令、hooks 文件落点与状态；某个 Agent 的 hooks 文件读不出来时，该行标琥珀并显示错误信息。
3. 切换目标 Agent，「JSON 配置片段预览」显示该 Agent 将写入的片段。
4. 最右侧说明面板同步显示该 Agent 对这个入口的作用与每个输入字段的含义——同名入口在不同 Agent 上的事件名与字段不同，说明按 Agent 分别书写。

## 方案

- **数据只来自 HookView**：事件名、匹配器、命令、落点、片段、安装状态、入口作用与字段说明全部取自 `hook_view` 的 `HookView / HookEntryView / HookFieldDoc`（capability-views G1/G2 交付）。本页不调用 `hooks_config::*`，不读定义里的说明数据。
- **三栏 layout**：左栏入口列表 → 中栏按 Agent 的详情与片段预览 → 最右侧说明面板（所选 Agent 对当前入口的作用与字段）。说明面板复用 `widgets` 的无状态组件（capability-views 交付），只收说明数据。说明面板与中栏经 `resizable` 共享可拖宽度，且可折叠——1280 档主区约 1100px，三栏并排偏紧；走查截图在 1280 档取证。
- **异常行**：条目状态为 `ViewStatus::Unavailable` 时标琥珀并显示原因。
- **exe 口径**：片段预览里的可执行文件路径与 Agent 集成页同一口径（同目录 `forge`，再 PATH）；定位函数的搜索输入经参数注入。exe 未定位时页面向 `hook_view` 传占位路径，片段以占位路径渲染并说明原因（本页只读，没有可禁用的按钮）。
- **架构约束**：沿用应用壳 spec 的组件化、模块化、layout 分层；本页只在 `pages.rs` 加一条登记，复用 `widgets` 的页头、分段切换、徽标行、等宽文本块、说明面板。
- **不做**（留给 `studio-hooks-manage`）：启用开关——正本与存储没有启用态；自定义 hook 与新建/保存/删除——没有自定义正本的存储位置；按单项安装——hook 随 Agent 集成页按 Agent 整体安装/卸载。

## 改动范围

| 触点 | 动作 |
|---|---|
| `crates/forge-ui/src/hooks_page.rs`（新增） | 页面模块：业务状态 + 迁移函数 + 三栏页 layout；数据经 `forge_agents::views::hook_view` |
| `crates/forge-ui/src/pages.rs` | 加一条登记 |
| `crates/forge-ui/src/catalog.rs` | 复用 exe 定位；hooks 文件路径解析，调用 `hook_view` |
| `lints/src/lib.rs` 与其测试 | 新增源码扫描规则：forge-ui 内出现 `hooks_config::` 即红（改受保护文件，用户已批准） |

## tiers 交付档位

- `function`：页面注册与业务状态的纯逻辑，单元测试。
- `ui`：页面交互与呈现，release 构建截图走查。
- `chore`：依赖边界不变，质量门。

## Goals

1. G1 Hooks 页
   - AC: Hooks 页经页面注册表登记，应用壳代码零改动；页面业务状态为纯数据结构，状态迁移有单元测试（function）
   - AC: 左栏列出定义中的 hook 入口（PreToolUse、WorkerStart、WorkerStop、Stop），每条显示入口名与每个 Agent 的安装徽标（ui）
   - AC: 中栏按 Agent 分组列出事件、匹配器、执行命令、hooks 文件落点与状态；读盘状态为不可用（ViewStatus::Unavailable）时该 Agent 行标琥珀并显示原因（ui）
   - AC: 「JSON 配置片段预览」显示所选 Agent 的条目片段，可切换目标 Agent，内容来自 HookView 的片段字段；exe 未定位时片段以占位路径渲染并说明原因（ui）
   - AC: 最右侧说明面板显示所选 Agent 对当前入口的作用与输入字段逐项说明（来自 HookView 的字段说明列表，含按入口标出的必填）；切换 Agent 时同步更新（ui）
2. G2 质量门
   - AC: cargo gate 全绿；forge-ui 的内部依赖仍只有 forge-agents 与 forge-mcp，且本 spec 不新增依赖（chore）
   - AC: lints 源码扫描新增一条规则：crates/forge-ui/src 下任何文件出现 hooks_config:: 即红——Hooks 页数据只经 forge_agents::views 取得；规则有正反两例测试（chore）
   - AC: 界面走查使用 release 构建截图取证一张，在 1280 档主区宽度下（ui）
