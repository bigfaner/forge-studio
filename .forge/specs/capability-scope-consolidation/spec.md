# 能力作用域收口：正本页去作用范围、集成页双列直显与外部能力规整纳管

## 用户旅程

```mermaid
flowchart LR
  U(("开发者")) --> C["技能 / 专家 / MCP / Hooks: 只管正本与只读配置预览 · 零 ViewScope"]
  C --> I["Agent -> 集成总览 (默认首屏): 全宽 5 列双态表 (用户级 | 项目级)"]
  I --> X["四类外部行 (按真实落点落入用户级或项目级列)"]
  X -->|"技能 / 专家"| M["纳管: 规整复制为正本 (默认一步同步托管落盘)"]
  X -->|"Hook / MCP"| V["只读展示"]
```

**根本需求界定**：作为 `studio-v5-ui-overhaul` **Wave 4a（Wave 4 首步执行）**，彻底退役全局三段 `ViewScope` 开关与正本页内置安装面（同步清零 Wave 1 登记的 `ViewScope` 分层 lint 存量豁免，闭环 `89a586b8`），让能力域切项目留在当前页不踢回概览，在集成页建立「用户级 | 项目级」双列直显与轻量状态筛片底座，并补齐四类外部能力发现及外部技能/专家一步规整纳管。

**意图**：`enhancement`。

**Wave 4 内部串行顺序**：

1. **本 Spec（`capability-scope-consolidation`）**：先退役 `ViewScope`、建好双列快照与外部发现/纳管内核；
2. **`capability-page-shared-shell`**：收口 1 个「Agent」顶级入口与 5 分段、抽技能/专家共用壳、改 MCP/Hooks 卡片平铺；
3. **`studio-integration-item-actions`**：在 5 列双态表上补齐列即落点动作、5 秒撤销、2 键批量重试与整体多 Agent 安装。

**边界**：

- 本批聚焦既有 3 个 Agent（Claude Code / Antigravity / Codex）；外部 Hook 与外部 MCP 只展示不纳管；Claude Code 用户级 `McpFormat::Registry` 不枚举外部 MCP。

## 方案

### 1. 退役全局 `ViewScope`、清零分层豁免与能力页切项目不踢回

- 从技能、专家、Hooks、MCP 与集成页全面移除 `scope_bar`、`ScopeEvent` 与壳级 `ViewScope`；**同步移除 `lints/` 中 `catalog.rs` 与 `common/widgets/scope.rs` 对 `crate::pages::ViewScope` 的存量豁免**，彻底闭环 `89a586b8`。
- 技能与专家页移除安装徽标、安装/卸载按钮、`sha` 摘要与「启用后可安装」提示，清理 `install_pick_row`、`detail_badges` 等死代码；保留删除级联；Hooks 页不显示安装状态徽标（仅不支持项置灰标「不支持」），MCP 页平铺用户级 + 项目级只读配置卡片并显示只读状态胶囊（写操作统一收口集成总览）。
- `capabilities::list` 不吞 `read_dir` 权限错，`catalog::custom_entries` 透传错误与 `reports`；读取失败时内置条目照常展示并在列表顶显失败提示与重试。
- 在能力域切换顶栏项目时留在当前页面仅刷新项目上下文，不再调 `goto_page(Overview)`。

### 2. 集成页双列直显、轻量筛片与四类外部发现

- 每行并排直显 `用户级` 列与 `项目级` 列状态（无当前项目时项目级列置灰）；表头提供 `全部`（默认）/ `待处理`（仅含待更新、被手改、待卸载，不混入外部条目）/ `已安装` 筛片与搜索框。
- 外部技能与专家按用户级与项目级分别扫描，同时排除内置与自定义名单，过滤无 `SKILL.md` 的空目录与 `.tmp-*`/`.bak-*`。
- 外部 Hook 与文件型外部 MCP 由 `forge-agents::views` 导出只读枚举函数（**首参为 `Agent` 或 `&AgentDefinition`**，守 `forge-agent-single-source` 子规则 g、`forge-ui-no-hooks-config` 与 `forge-ui-no-install-mcp`）。

### 3. 外部技能 / 专家规整纳管（显式注入 `forge_home` + 一步同步变绿）

- 内核 `adopt_external_skill` / `adopt_external_expert` **显式接收 `forge_home: &Path`**（及目标 `Agent`/路径参数，不暗读真机 `ForgeDirsRoot`，保证 `TempDir` 隔离测试零触真机）。
- 确认框含即时名称校验与默认勾选的「同时同步托管落盘」：勾选时写入用户级正本后同步以托管形态写回原落点并记摘要，重扫直显「已安装」。
- 技能纳管同步改写正本 `SKILL.md` frontmatter `name:`；专家纳管按 `ExpertFormat` / `ExpertFileLayout` 数据驱动反向规整（兼容平铺 `.md`、Antigravity `<name>/agent.md` 与 Codex `.toml`，兼顾 `sandbox_mode = "read-only"` 映射、剥宿主专有键、反查工具名、补 `<!-- forge-studio:expert -->` 标记，解释器内零 `Agent::*` 变体匹配；若新增 `.rs` 文件同步登记 `scanned_source_files`）。

## 改动范围

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-ui/src/{shell,pages}.rs`、`lints/rules/` | 改 | 退役 `ViewScope` / `ScopeEvent`，清零 `catalog`/`common` 禁引 `pages` 的存量豁免（闭环 `89a586b8`）；能力域切项目留在当前页 |
| `crates/forge-ui/src/{skills_page,experts_page,hooks_page,mcp_page}.rs`、`common/widgets/{detail,tag,scope}.rs` | 改 | 移除 `scope_bar` 与四页写操作入口及死代码；自定义清单读失败保留内置并显重试 |
| `crates/forge-agents/src/{hooks_config.rs,install/mcp_read.rs,views.rs,capabilities/{import,mod}.rs,render.rs,lib.rs}` | 改 | `views` 导出以 `Agent` 为首参的外部 Hook/MCP 只读枚举；新增显式接收 `forge_home: &Path` 的 `adopt_external_skill` / `adopt_external_expert`；`capabilities::list` 不吞 `read_dir` 错 |
| `crates/forge-ui/src/{catalog,integration_page}.rs`、`tests/`、`.forge/specs/forge-studio/design/ui-design.md` | 改 | 双级快照与四类外部发现、轻量筛片、纳管确认框（含一步同步落盘）与测试/设计文档同步 |

## tiers 交付档位

- `ui`：正本页去作用范围与写入口、自定义清单读失败提示、能力页切项目不踢回、集成页双列直显与轻量筛片、外部行与纳管确认框。
- `internal-api`：两级外部扫描、`views` 外部 Hook/MCP 只读枚举、显式注入 `forge_home` 的技能/专家反向规整纳管与同步落盘。
- `chore`：退役 `ViewScope` / `scope_bar` 死代码并清零分层 lint 存量豁免。
- `docs`：`ui-design.md` 同步。

## Goals 与 AC

### Goal 1 退役全局 `ViewScope`、清零豁免与上下文稳定

- 技能、专家、Hooks、MCP 与集成页均无 `scope_bar`，壳层退役 `ViewScope` 与 `ScopeEvent`，并清零 `catalog.rs` 与 `common/widgets/scope.rs` 对 `crate::pages` 的 lint 豁免（闭环 `89a586b8`）。〔chore〕
- 技能页与专家页列表不显示 Agent 安装徽标，详情头无安装/卸载按钮、`sha` 摘要与「启用后可安装」提示，`install_pick_row`/`detail_badges` 等死代码清零；删除自定义条目仍级联卸载全部落点。〔ui〕
- Hooks 与 MCP 页无 `scope_bar` 与安装写入口；Hooks 仅对不支持项置灰标「不支持」；MCP 平铺用户级 + 项目级卡片并展示只读状态胶囊。〔ui〕
- 技能与专家页在自定义清单或目录读取失败时顶部显示失败原因与重试，且内置条目照常展示。〔ui〕
- 在能力域任一页面切换顶栏项目时留在当前页仅刷新项目上下文，不跳回概览页。〔ui〕

### Goal 2 集成页双列直显与轻量状态筛片

- 集成页每行并排展示「用户级」与「项目级」两列状态（无项目时项目级置灰），默认全量展示所有条目不隐藏未装行。〔ui〕
- 集成页表头提供 `全部 / 待处理 / 已安装` 轻量状态筛片与搜索框（`待处理` 仅含待更新、被手改、待卸载，不混入外部条目）。〔ui〕

### Goal 3 四类外部能力发现

- 集成页分别扫描用户级与当前项目级外部技能与专家并落入对应列，同时排除内置与自定义名单并过滤无 `SKILL.md` 空目录及 `.tmp-*`/`.bak-*`。〔internal-api〕
- `forge-agents::views` 以 `Agent` 为首参提供外部 Hook 与文件型外部 MCP 只读枚举（Claude Code 用户级注册表返回空枚举），`forge-ui` 不自行解析配置文件。〔internal-api〕
- 外部行标注「外部」来源，外部 Hook 与外部 MCP 行无纳管动作。〔ui〕

### Goal 4 规整纳管（显式注入根路径 + 一步同步落盘）

- 外部技能与外部专家行提供「纳管」动作，确认框含即时名称校验与默认勾选的「同时同步托管落盘」复选框。〔ui〕
- `adopt_external_skill` 与 `adopt_external_expert` 显式接收 `forge_home: &Path`；勾选同步落盘时规整写入正本并写回原落点记摘要、重扫显「已安装」，取消勾选时原文件不动。〔internal-api〕
- 纳管技能同步改写正本 `SKILL.md` frontmatter `name:` 并记基准摘要；纳管专家按数据定义反向规整 Markdown（含嵌套 `agent.md`）与 Codex `.toml`（兼顾 `sandbox_mode` 与工具名反查、补托管标记，零 `Agent::*` 变体分支），损坏文件报错零落盘。〔internal-api〕
- 正本同名或名称非法时按内核规则拒绝并给出明确原因；纳管成功后弹 toast 并后台重扫，绝不落成 `Unknown`。〔ui〕

### Goal 5 设计文档同步

- `ui-design.md` §4.13–§4.16、§4.21 与 §5 同步退役 `ViewScope`、双列直显、轻量筛片与外部发现纳管。〔docs〕

## 设计引用

流程与交互口径见 `docs/design/flow-and-interaction.md`；终版原型见 `.forge/specs/forge-studio/design/prototype/studio-v5.html`。
