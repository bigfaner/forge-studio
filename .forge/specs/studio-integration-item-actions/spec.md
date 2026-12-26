# Studio Agent 集成页：四类能力双列管理、列即落点操作、分级确认与批量重试

## 用户旅程

```mermaid
flowchart LR
  U(("开发者")) --> S["Agent -> 集成总览: 可搜索 agent_picker · 全宽 5 列双态表"]
  S --> T["每行并排直显: 用户级状态与动作 | 项目级状态与动作"]
  T -->|"单条可逆 (安装 / 无冲突更新 / 卸项目级托管)"| B["直接执行 + 5秒可撤销 toast"]
  T -->|"高危 (覆盖被手改 / 卸用户级 / 删外部)"| C["确认框: 对象 · 落点 · 后果"]
  T -->|"多选批量 (2键)"| M["批量确认框 (选作用域 · 跳过统计)"]
  S -->|"页头整体动作"| O["整体安装 / 卸载 (多 Agent 勾选 · 含自定义与托管块说明)"]
  B & C & M & O --> W["后台执行 -> 后台重扫双列 + toast"]
  W -->|"部分失败"| R["常驻汇总 toast + 失败行保留勾选标原因 -> 重试失败项"]
```

**根本需求界定**：作为 `studio-v5-ui-overhaul` **Wave 4c（在 `capability-scope-consolidation` 与 `capability-page-shared-shell` 之后收官执行）**，将 `integration_page.rs` 重构为面向既有 3 个 Agent（Claude Code / Antigravity / Codex）的唯一能力落点执行面——全宽 5 列双态表（一并消账回填 `76112353`、`12614537`、`aebcd18a`、`1340bb8b`、`663314bd`、`76f3bd63`）、自然指纹标识无名 Hook/MCP、列即落点行内操作（可逆直做 + 5 秒撤销 vs 高危确认）、精简 2 键批量执行与常驻失败重试、符号链接/NTFS Junction 安全的外部卸载及多 Agent 整体安装/卸载。

**意图**：`enhancement` + `fix`。

**门禁、内核契约与可测试性纪律**：

- **`forge-agents` 单源与门禁合规**：单条写径统一放在 `forge_agents::install::{install_hook_entry, uninstall_hook_entry, install_mcp, uninstall_mcp, remove_external_skill, remove_external_expert}`，**首参均为 `Agent`**，需跑子进程处显式接收 `&dyn forge_agents::CommandRunner`（守 `forge-agent-single-source`、`forge-domain-api-no-infra-leak`、`forge-ui-no-hooks-config`、`forge-ui-no-install-mcp`）；单条 Hook 卸载末项遵守 `keep_empty_hooks_on_uninstall`（Codex 保留 `{"hooks":{}}`），单条 MCP TOML 写径复用 `mcptoml` 保真。
- **测试环境显式注入**：`IntegrationPage` 构造入口支持显式注入 `(forge_home, user_root, CommandRunner)`，使 `TestAppContext` 秒级集成测试在 `TempDir` + `FakeRunner` 内完全隔离运行、零触开发者真机目录。
- **5 秒撤销 Toast 与常驻失败 Toast 机制**：
  - 5 秒撤销 Toast 严格按 `Notification::success(...).action(...).autohide(true)` 构造（复用 `gpui-component` 内置超时，零 `forge-ui` 定时器代码；`TestAppContext` 用 `advance_clock(6s)` 断言自动退场，走查只测即点撤销不真等 5 秒）；
  - 部分失败汇总 Toast 使用 `.action("重试失败项 (M)")`（默认 `autohide = false` 常驻；`TestAppContext` 用 `advance_clock(6s)` 断言仍在场）。
- **跨平台链接安全移除**：`remove_external_*` 经 `symlink_metadata` 识别重解析点——Windows 目录 symlink 与 NTFS Junction 调 `fs::remove_dir`，Unix symlink 调 `fs::remove_file`；双平台集成测试（Windows 用无需管理员权限的 NTFS Junction 夹具，禁 `cmd /c` 壳包装；Unix 用 `symlink`）均断言链接已移除且非空目标目录内哨兵文件完好在场。

## 方案

### 1. 四类条目全量 5 列双态表与后台装配（回填 `76112353` / `12614537` / `aebcd18a` / `1340bb8b` / `663314bd`）

- 撤掉旧左栏 Agent 卡片，顶部复用 `capability-page-shared-shell` 的可搜索 `agent_picker`（仅名称与目录根，无待处理胶囊）；后台 Task 同时扫描用户级根与当前项目根，写后、切页与切项目自动后台重扫（不设手动「重新扫描磁盘」按钮），渲染与事件路径零同步读盘、零 `render` 内 `table.refresh`。
- 全宽 5 列清爽表格（无空列 `1340bb8b`，名称超宽省略、格内路径中段省略保尾部可区分 `663314bd`，来源词「Forge 内置」、状态词「未安装」`12614537`/`aebcd18a`）：
  1. **勾选框**（外部行、双侧不支持、双侧已禁用、双侧被手改禁勾选且不计入全选）；
  2. **条目**（去类型/来源胶囊：技能/专家主行名称、次行 `类型 · 来源`；Hook 主行真实 `Event` + `Matcher` 区分多条同事件规则、次行 `Hook · 来源 · command 摘要` 悬停全文；MCP 主行服务键、次行 `MCP · 来源 · command/url 摘要` 悬停全文）；
  3. **用户级**（列头标根目录；首行状态胶囊 + 格内动作；次行相对路径，悬停显完整绝对路径并点击复制；Claude Code 用户级 MCP 标「`注册表（需手工核对）`」）；
  4. **项目级**（列头标项目名；结构同用户级，无项目时置灰）；
  5. **快捷位**（托管技能/专家「`正本 ↗`」；托管 Hook/MCP「`查看 ↗`」跳对应卡片页并自动展开；外部技能/专家「`纳管`」；外部 Hook/MCP 只读）。

### 2. 列即落点分级确认、精简 2 键批量重试与整体多 Agent 安装（回填 `76f3bd63`）

- **列即落点**：可逆单项（安装未装、无冲突更新 `待更新`、卸载纯项目级托管）直接后台执行并弹 `.action("撤销").autohide(true)` 5 秒撤销 Toast；高危单项（覆盖「被手改」、卸载用户级、不可恢复卸载外部技能/专家）弹 `AlertDialog` 明示对象、落点、精确路径与后果。
- **2 键批量与部分失败重试**：提供 **批量安装**（含 `未安装` + `待更新`）与 **批量卸载**（含 `已安装` + `待卸载`），切 Agent 或筛片自动清勾选；确认框选落点并列明执行数与跳过数；部分失败弹常驻汇总 Toast（`成功 N、失败 M` + `重试失败项 (M)`），失败行保留勾选并标原因。
- **整体多 Agent 安装/卸载**：提供多 Agent 勾选（标目标根与预计条数，按钮计数 = 勾选 Agent 数 `76f3bd63`）、落点单选（「`用户目录 / 项目 {当前项目}`」）、总条数与 `forge-agents` 真实托管块文件名说明，标题写「`全部托管项`」并区分安装/卸载；纳入已启用自定义技能与专家，备份提示按实际落点生成。

## 改动范围

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-agents/src/{hooks_config.rs,install/{hooks,mod}.rs,lib.rs}` | 改 | 以 `Agent` 为首参公开 `install_hook_entry` / `uninstall_hook_entry`（守 `keep_empty_hooks_on_uninstall`）、`install_mcp` / `uninstall_mcp`（含 Antigravity 权限同步与 `mcptoml` 保真）、跨平台安全的 `remove_external_skill` / `remove_external_expert` |
| `crates/forge-ui/src/{catalog,integration_page}.rs`、`common/{labels.rs,widgets/tag.rs}` | 改 | 可注入测试环境的四类能力双级后台快照、全宽 5 列双态表、Hook/MCP 自然指纹与「查看 ↗」深链、分级确认与 5 秒撤销 Toast、2 键批量与常驻失败重试、多 Agent 整体确认框与真实备份路径 |
| `crates/forge-agents/tests/install_single.rs`、`crates/forge-ui/tests/{integration_install.rs,visual/scenarios/integration.rs}`、`.forge/specs/forge-studio/design/ui-design.md` | 改 | 单条 Hook/MCP 与 Unix symlink + Windows NTFS Junction 不穿透测试；`TestAppContext` 虚拟时钟 `advance_clock` 撤销/常驻 Toast 测试与走查（折叠线以下先筛/滚入视口再点）；`ui-design.md` §4.21 同步 |

## tiers 交付档位

- `ui`：全宽 5 列双态表格、Hook/MCP 自然指纹、列即落点分级确认、5 秒撤销 Toast、2 键批量与常驻失败重试、整体多 Agent 确认框。
- `internal-api`：可注入环境的双级后台快照、以 `Agent` 为首参的单条 Hook/MCP 写径、跨平台符号链接/Junction 安全外部卸载、整体安装接入自定义能力。
- `docs`：`ui-design.md` §4.21 同步。

## Goals 与 AC

### Goal 1 四类能力全宽 5 列双态装配

- 修复 `76112353`、`12614537`、`aebcd18a`、`1340bb8b`、`663314bd`：撤掉左栏卡片改用顶部共享 `agent_picker`（`IntegrationPage` 支持注入测试环境），后台异步同时扫描用户级与当前项目级落点，写后/切页/切项目自动重扫（无手动重扫钮），渲染与事件路径零同步读盘、零 `render` 内 `table.refresh`；全宽 5 列无空列，名称超宽省略、格内路径中段省略保尾部可区分，来源用「`Forge 内置`」、状态用「`未安装`」。〔ui〕
- 四类能力入表且自定义条目不误归外部；Hook 主行显真实 `Event` + `Matcher`、次行显 `Hook · 来源 · command 摘要`（悬停全文）；MCP 主行显服务键、次行显 `MCP · 来源 · command/url 摘要`；托管 Hook/MCP 快捷位「`查看 ↗`」跳对应卡片页并自动展开；胶囊只留给状态。〔ui〕
- 双列直显「用户级 | 项目级」各自状态、格内动作与可点击复制的相对路径；已禁用未装显「`已禁用`」只读，Claude Code 用户级 MCP 显「`注册表（需手工核对）`」不伪报已装。〔ui〕

### Goal 2 列即落点分级确认、5 秒撤销与内核单条写径

- 点击「用户级」格只写用户级，点击「项目级」格只写项目级；单条可逆操作直接后台执行并弹 `.action("撤销").autohide(true)` 5 秒可撤销 Toast（`TestAppContext` 验证点击回滚与 `advance_clock` 超时自动退场）；高危操作（覆盖被手改、卸用户级、删外部）弹确认框写明对象、落点、精确路径与后果；外部 Hook/MCP 只读无卸载钮。〔ui〕
- `forge-agents::install` 以 `Agent` 为首参（并显式接收 `forge_agents::CommandRunner`）公开单条 Hook 入口增删（兼容 `HooksKey`、`TopLevelKey` 与 `keep_empty_hooks_on_uninstall`）及单条 `forge` MCP 登记/移除（含 Antigravity 权限同步与 TOML 保真），`forge-ui` 零 `hooks_config` / `install::mcp_*` 引用。〔internal-api〕
- `forge-agents::install` 以 `Agent` 为首参公开 `remove_external_skill` 与 `remove_external_expert`，校验名称合法且跨平台正确摘除重解析点（Unix `symlink` 与 Windows 免管理员 NTFS `Junction` 均只移除链接本身，非空目标目录哨兵文件完好）。〔internal-api〕

### Goal 3 精简 2 键批量操作与常驻失败重试

- 表格提供勾选列与 `批量安装`（含未安装+待更新）/ `批量卸载`（含已安装+待卸载）2 键批量栏，切 Agent 或筛片自动清勾选；外部行、双侧不支持/已禁用/被手改禁勾选且不计入全选；筛选无匹配渲染居中空态与清除筛选入口。〔ui〕
- 批量动作过确认框（选落点并列明执行数与跳过数）；全部成功弹 5 秒汇总 Toast，部分失败弹常驻汇总 Toast（`autohide(false)`，`advance_clock` 验证不自动消失）并保留失败行勾选与行内原因。〔ui〕
- 工具条与常驻 Toast 提供「`重试失败项 (M)`」仅重做失败行；执行中切项目或切页时写径仍落向发起时的落点。〔internal-api〕

### Goal 4 整体多 Agent 安装与卸载修正

- 修复 `76f3bd63`：整体安装/卸载确认框提供多 Agent 勾选清单（标目标根与预计条数，按钮计数 = 勾选 Agent 数）、落点单选（「`用户目录 / 项目 {当前项目}`」）、总条数与 `forge-agents` 真实托管块文件名摘要，标题写「`全部托管项`」并明确区分安装/卸载。〔ui〕
- 整体安装与卸载包含当前已启用的自定义技能与专家并按实际落点更新 `digests.json`，冲突备份提示按真实落点生成（不再将用户级误报为 `.forge/backup`）。〔internal-api〕

### Goal 5 设计文档同步

- `ui-design.md` §4.21 同步顶部 `agent_picker`、全宽 5 列双态表、列即落点分级确认与撤销、2 键批量重试及整体多 Agent 安装。〔docs〕

## 设计引用

流程与交互口径见 `docs/design/flow-and-interaction.md`；终版原型见 `.forge/specs/forge-studio/design/prototype/studio-v5.html`。
