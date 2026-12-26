# Agent 域收口与共用壳：1 个顶级入口、技能/专家共用壳、MCP & Hooks 卡片平铺页

## 用户旅程

```mermaid
flowchart LR
  U(("开发者")) --> N["顶级导航: Agent (1个入口)"]
  N --> T["页内顶部分段: 集成总览 (默认) | 技能 | 专家 | MCP | Hooks"]
  T -->|"技能 / 专家"| S["共用壳 capability_shell + 业务层 capability_ops (无浮动面板 · 脏检查守卫)"]
  S -.保存/导入后 toast「去安装 →」.-> I["切至集成总览并定位该条目"]
  T -->|"MCP / Hooks"| H["独立 Collapsible 卡片平铺页: 共享可搜索 agent_picker"]
```

**根本需求界定**：作为 `studio-v5-ui-overhaul` **Wave 4b（紧随 `capability-scope-consolidation` 执行）**，将顶级侧栏 5 个分散能力入口收口为 1 个与「项目」对仗的 **「Agent」** 入口（页内五分段 `集成总览 | 技能 | 专家 | MCP | Hooks`，跨分段共享 `selected_agent`），把 `skills_page.rs` 与 `experts_page.rs` 收敛到严守 `forge-ui-common-no-kernel` 的共用 UI 壳 + 业务编排模块，将 **MCP 与 Hooks 改造为无 340px 左列表的可展收卡片平铺页**（一并消账回填 `dadd33b0`），并打通新建/导入后的「去安装 →」闭环。

**意图**：`refactor` + `enhancement`。聚焦既有 3 个 Agent（Claude Code / Antigravity / Codex）。

**分层与门禁关键约束**：

- **严守 `forge-ui-common-no-kernel` 与 `common/` 零业务依赖**：
  - `crates/forge-ui/src/common/widgets/{capability_shell,capability_dialogs,agent_picker}.rs` **只放纯 UI 组件、借用视图结构体（如 `AgentPickerOption`）与回调闭包**，零 `forge_agents::`、`crate::catalog`、`crate::pages` 引用；
  - 技能与专家共享的写径作业（`Save` / `SetEnabled`）、后台扫描状态与删除级联编排放在 `common/` 之外的独立业务模块 **`crates/forge-ui/src/capability_ops.rs`**（支持测试组合根显式注入 `forge_home` 与 `user_root`）。
- **严守 `forge-agent-single-source` 首参规则**：`HookEntry` 显示元数据定义为 `impl HookEntry` 的 `&self` 方法，内置 MCP 元数据定义为 `pub const` / `McpView` 字段，`views::hook_view(agent, ...)` 以 `Agent` 为首参并返回全 4 入口（带 `supported: bool`）。
- **5 秒自动隐藏带动作 Toast**：保存/导入成功后的「去安装 →」Toast 必须按 `Notification::success(...).action(...).autohide(true)` 顺序构造（覆盖 `.action(...)` 默认置 `autohide = false` 的行为）。

## 方案

### 1. 顶级导航收口（5→1）与跨分段路由

- 顶级侧栏收敛为 1 个 **「Agent」** 入口（默认落「集成总览」），顶部提供 `集成总览 | 技能 | 专家 | MCP | Hooks` 五分段，面包屑显示 `Agent › {分段}`。
- 预先冻结 `NavTarget` 深链变体（支持带高亮条目 ID 跳 `集成总览`、带选中名跳 `技能/专家`、带自动展开卡片键跳 `Hooks/MCP`），解耦与 Wave 4c `studio-integration-item-actions` 的双向跳转。

### 2. 技能/专家纯 UI 共用壳（`common/widgets/capability_shell.rs`）+ 业务编排（`capability_ops.rs`）

- 顶部分段栏右侧并排放「导入」与「＋ 新建」；左侧 340px 可拖拽列表（`size_range(240..=520)`）顶部设独立全宽搜索框，统一四元素列表项（名称、一句话描述、唯一启用开关、来源「内置/自定义」），含加载骨架、无匹配空态与清单读失败重试条。
- 详情标题头统一（名称、来源、禁用态只读胶囊、常态中性描边删除按钮，零重复开关，渲染期零整表/整条目克隆）；统一三页签 **「源文」「Markdown 预览」「Agent 渲染」**（技能多文件树保留为插槽）；下线技能、专家、Hooks 三页右下角浮动 `floating_note_panel`。
- 编辑态脏检查离开守卫（取消、列表切换、切分段/切页、切项目前有未保存修改时弹 `AlertDialog` 确认）；`capability_ops.rs` 统一承载两页写径、删除级联与导入接线（支持注入临时 `forge_home`/`user_root`），清理 `skills_page.rs` 本地 `catalog` 副本；保存/导入后弹 `.action("去安装 →").autohide(true)` Toast 跳集成总览。

### 3. MCP 与 Hooks 独立 `Collapsible` 卡片平铺页

- 顶部与技能/专家「Agent 渲染」及集成总览跨 5 分段共享 `selected_agent` 与 `common/widgets/agent_picker.rs`（基于 `SelectState::searchable(true)`，支持 `Full` 名称+目录根与 `Compact` 紧凑右对齐双形态）。
- **Hooks 页**：经 `views::hook_view` 平铺 4 个内置入口 `Collapsible` 卡片；收起显真实 **Event / Matcher / Command**（健康静默：受支持卡不贴绿胶囊，仅 `Antigravity` 下 `WorkerStop` 等不支持项置灰并附禁行图标「不支持」胶囊）；展开显说明、完整配置、真实落点路径与一键复制。
- **MCP 页**：平铺**用户级 + 项目级**两张 `Collapsible` 卡片；收起显接入形态、作用域、只读状态胶囊、服务标识、真实落点与 Command；展开显完整配置片段或手工 CLI 登记/核对命令（完整可读、正常换行不裁切，修复并回填 `dadd33b0`）与一键复制。

## 改动范围

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-agents/src/{definition,views}.rs` | 改 | `HookEntry` `&self` 元数据方法、内置 MCP 元数据字段、`hook_view(agent, ...)` 返回全 4 入口（含 `supported: bool`） |
| `crates/forge-ui/src/{pages,shell}.rs` | 改 | 侧栏 5→1 收口为「Agent」入口、5 分段子栏、共享 `selected_agent`、冻结 `NavTarget` 深链变体 |
| `crates/forge-ui/src/common/widgets/{capability_shell,capability_dialogs,agent_picker}.rs`（新）、`{header,detail,note,mod}.rs` | 新建/改 | 纯 UI 共用壳、纯视图删除/编辑组件、可搜索 `agent_picker`（`Full`/`Compact`，零 `forge_agents`/`catalog`/`pages` 依赖）、下线浮动 note 拖拽壳 |
| `crates/forge-ui/src/capability_ops.rs`（新）、`{skills_page,experts_page}.rs` | 新建/改 | 共享写径/扫描/删除级联编排（支持测试注入 `forge_home`/`user_root`）；两页接入共用壳、三页签、脏检查守卫、清理本地 `catalog` 副本与 `.action(...).autohide(true)`「去安装 →」Toast |
| `crates/forge-ui/src/{hooks_page,mcp_page}.rs`、`tests/`、`.forge/specs/forge-studio/design/ui-design.md` | 改 | 无左栏 `Collapsible` 卡片平铺（含修复 `dadd33b0`）、走查场景（折叠线以下先滚入视口再点）与 `ui-design.md` 同步 |

## tiers 交付档位

- `ui`：顶级导航 5→1 收口与五分段、技能/专家共用壳与三页签及脏检查守卫、下线浮动面板、MCP/Hooks 卡片平铺与可搜索 `agent_picker`、「去安装 →」闭环与 `dadd33b0` 修复。
- `internal-api`：全 4 入口 `hook_view`（含 `supported: bool`）与内置 Hook/MCP 元数据、`capability_ops` 可注入环境编排。
- `chore`：纯 UI 壳与 `capability_ops` 分层去重、清理 `skills_page.rs` 本地副本。
- `docs`：`ui-design.md` 同步。

## Goals 与 AC

### Goal 1 顶级导航收口与跨分段深链路由

- 顶级侧栏收敛为 1 个「Agent」入口（取代 5 个分散入口与内部词「能力」），进入默认显示「集成总览」，顶部提供 `集成总览 | 技能 | 专家 | MCP | Hooks` 五段切换，面包屑显示 `Agent › {分段}`。〔ui〕
- `NavTarget` 支持跨分段深链定位：从集成总览点「正本 ↗」直达技能/专家并选中条目；技能/专家保存或导入后弹 `.action("去安装 →").autohide(true)` Toast，点击直达集成总览并高亮该条目。〔ui〕

### Goal 2 技能与专家共用壳、业务去重与脏检查守卫

- `common/widgets/{capability_shell,capability_dialogs}.rs` 仅含纯 UI 视图与回调（零 `forge_agents::`/`catalog::`/`pages::` 依赖），两页写径、扫描与删除级联收敛至 `crates/forge-ui/src/capability_ops.rs`（支持测试注入 `forge_home`/`user_root`），清理 `skills_page.rs` 本地 `catalog` 副本。〔chore〕
- 两页左栏 340px 可拖拽（`240..=520`）置顶独立全宽搜索框，顶部分段右侧并排放「导入 / ＋ 新建」，列表项四元素统一（唯一启用开关在列表），补加载骨架与无匹配空态。〔ui〕
- 两页详情标题头统一（无重复开关、常态删除中性描边、渲染零整条目/整表克隆），统一「源文」「Markdown 预览」「Agent 渲染」三页签（技能多文件树作插槽），下线技能/专家/Hooks 右下角浮动 `floating_note_panel`。〔ui〕
- 编辑态有未保存改动时，取消、切条目、切分段/切页或切项目前弹出确认框，无改动时直接无感退出。〔ui〕

### Goal 3 MCP 与 Hooks 独立卡片平铺页

- `forge-agents` 以 `&self` 方法 / `McpView` 字段提供内置 Hook 与 MCP 中立元数据，`views::hook_view` 以 `Agent` 为首参返回全 4 入口（带 `supported: bool`）。〔internal-api〕
- 集成总览、技能/专家「Agent 渲染」、MCP 与 Hooks 跨 5 分段共享 `selected_agent` 及 `common/widgets/agent_picker.rs` 可搜索组件（`Full`/`Compact` 双形态，零内核/catalog 依赖）。〔ui〕
- Hooks 页采用 `Collapsible` 卡片平铺（受支持卡静默，仅不支持项置灰带禁行图标「不支持」胶囊）；MCP 页平铺用户级 + 项目级卡片（带只读状态胶囊，修复 `dadd33b0` 保证手工命令与落点说明完整可读换行不裁切），展开均支持一键复制。〔ui〕

### Goal 4 设计文档同步

- `ui-design.md` §2、§3.1、§4.13–§4.16 同步 1 个「Agent」入口、五分段、共用壳与 MCP/Hooks 独立卡片平铺页。〔docs〕

## 设计引用

流程与交互口径见 `docs/design/flow-and-interaction.md`；终版原型见 `.forge/specs/forge-studio/design/prototype/studio-v5.html`。
