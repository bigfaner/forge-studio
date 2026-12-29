# Studio 执行队列管理：概览页可视化队列与内核重排

## 用户旅程

```mermaid
flowchart LR
    U(("开发者")) --> OV["项目概览页 → 执行队列区块"]
    OV -->|"无生效队列（紧凑单行空态）"| CR["创建队列对话框<br/>从项目 Spec 列表按序勾选"]
    OV -->|"有生效队列"| VIEW["按序查看规格<br/>已完成 / 当前执行 / 排队中 · Spec 进度"]
    VIEW -->|"点击规格项"| SD["跳转规格详情页"]
    VIEW -->|"加入队列"| AP["加入队列对话框（自动过滤已在队列中 Spec）"]
    VIEW -->|"上移 / 下移未完成规格"| RE["内核 reorder_chain（保留 done）"]
    VIEW -->|"移出规格（非末项）"| RM["内核 update_chain(remove)"]
    VIEW -->|"停止队列"| ST["停止确认框（必填停止原因）"]
    CR & AP & RE & RM & ST --> RF["落库并刷新区块"]
    OV -->|"展开折叠区"| HIS["历史队列（倒序 · 结束类型与停止原因）"]
```

- **根本需求界定**：`forge-dispatch` 已实现项目级串行执行队列（内部 `schedule` 流）与 MCP 三写工具，但桌面端缺乏可视化观察与操控入口，且内核缺少保留已完成节点（`done`）的重排写径。本 Spec 在项目概览页新增「执行队列」区块，提供生效队列展示、Spec 选择式创建/加入、未完成项重排、移出、带原因停止及历史队列折叠查看，同时补齐 `StudioReader` 只读读面与内核重排能力。
- **意图推断**：`feature` + `enhancement`。用户在多规格串行推进时，需要与「待裁决 / 进行中」同屏看清当前正在放行哪个 Spec 与后续排队顺序，并能直接增删改序、停止队列，而无需切回对话手敲 slug 调 MCP 工具。
- **界面术语口径**：遵循 Studio「去内部词」原则，界面可见文案统一使用「执行队列」「当前执行」「排队中」「创建队列」「加入队列」「移出」「停止队列」「历史队列」，不上屏「编排链 / 链头 / 开链 / 停链」等内部词；内核与数据库侧保持 `schedule` 命名不变。

## 方案

### 1. 内核重排写径与只读读面（`forge-dispatch`）

- **零 DB 迁移、向后兼容事件载荷**：`dispatch_events` 表对 `event_type` 无 CHECK 约束。在 `ScheduleUpdatedPayload` 新增可选字段 `#[serde(default, skip_serializing_if = "Option::is_none")] pub order: Option<Vec<String>>`：
  - `order == None`：沿用既有 `updated_slugs(&state.slugs, &append, &remove)` 语义，历史事件重放行为零变化。
  - `order == Some(new_slugs)`：按 `new_slugs` 更新 `state.slugs` 并保留 `state.done` 不变。
- **`ScheduleLog::reorder_chain(project_key, slugs)`**：在 `BEGIN IMMEDIATE` 短事务内 fail-closed 校验——必须存在开链（否则 `ScheduleClosed`）、新清单非空（否则 `EmptyChain`）、去重规范化后与当前 `state.slugs` 集合严格一致（否则返回新 typed 错误 `ScheduleReorderMismatch`），零落库返回错误；校验通过则追加 `schedule.updated`（`append: []`, `remove: []`, `order: Some(slugs)`）。
- **`StudioReader::project_schedule(&ProjectInput) -> Result<ProjectScheduleView, ReadError>`**：
  - 经 `SqliteStudioReader` 独立只读连接池单次读取 `dispatch_events`（`stream = 'schedule', slug IS NULL, ORDER BY seq ASC`）并关联当前项目 Spec 摘要与任务计数。
  - 折叠输出 `open: Option<OpenScheduleView>`（`chain_id`、`created_at`、`head`、有序节点清单 `ScheduleNodeView { slug, title, spec_status, task_done, task_total, done, is_head }`）与 `history: Vec<ClosedScheduleSummary>`（倒序：自动完成 / 手动停止 / 被新队列替换的过往队列，含 `slugs`、`done`、`created_at`、`stopped_at`、`reason`、`close_kind`）。

### 2. 概览页「执行队列」区块与写径注入（`forge-ui`）

- **落位与空态静默**：置于概览页中画布（待裁决与进行中区块之间）。无生效队列时折叠为紧凑单行（「未设置执行队列」+「创建队列」按钮）；有生效队列时展开展示有序规格行与顶部动作条（加入队列 / 停止队列）。
- **三态与交互**：
  - **已完成**：绿点 + 中性字形，不可重排。
  - **当前执行**（唯一允许 `claim_task` 放行规格）：琥珀徽标「当前执行」突出提示。
  - **排队中**：中性字形，支持行内「上移 / 下移」按钮（仅在未完成区间内移动，首未完成项禁上移、末项禁下移）与「移出」按钮（队列仅剩 1 项时禁用并提示改用「停止队列」）。
  - 点击规格标题/slug 发送 `OverviewEvent::OpenSpec { slug, view: SpecView::AcLink }` 跳转规格详情页。
- **对话框**：
  - **创建队列**：从当前项目 Spec 清单（复用 `project_tree` / `spec_cards` 同源数据）多选并支持调整已选顺序；未选时禁用确认。
  - **加入队列**：同上选择器，自动过滤已在当前队列中的 Spec。
  - **停止队列**：确认对话框，提供必填「停止原因」输入框（空或纯空白禁用确认），说明停止后顺序门禁立即解除。
- **历史队列**：存在历史记录时在区块底部提供默认收起的 `Collapsible` 折叠区「历史队列 (N)」，展开后倒序展示规格顺序、完成数、结束类型与停止原因。
- **架构边界**：`OverviewPage` 通过注入的 `SharedReader` 读、经新增 `SharedScheduleWrite`（与 `DecisionWrite` 同构，生产实现集中在 `crates/forge-ui/src/studio_read.rs` 调 `DispatchService::with_event_log` → `ScheduleLog`）写，渲染与测试路径零 `open_forge_db` / `SharedConn` 泄漏。

## 改动范围

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-dispatch/src/errors.rs` | 改 | 新增 `DispatchError::ScheduleReorderMismatch`（typed 错误码） |
| `crates/forge-dispatch/src/schedule.rs` | 改 | `ScheduleUpdatedPayload` 增加向后兼容 `order` 字段；`fold` 支持原位重排保 `done`；新增 `ScheduleLog::reorder_chain` 与历史队列折叠辅助 |
| `crates/forge-dispatch/src/studio_read/{mod.rs,types.rs,schedule.rs}` | 改 / 增 | 新增 `ProjectScheduleView` / `OpenScheduleView` / `ScheduleNodeView` / `ClosedScheduleSummary` 类型与 `StudioReader::project_schedule` 只读实现，并从 `forge_dispatch::studio_read` 根导出 |
| `crates/forge-ui/src/studio_read.rs` | 改 | 新增 `ScheduleWrite` trait、`SharedScheduleWrite` 及 `KernelScheduleWrite` 生产组合根 |
| `crates/forge-ui/src/pages/project/{overview_data.rs,overview.rs}` | 改 | 概览读面装配 `load_schedule`；概览页新增「执行队列」区块、空态折叠、三态展示、上移/下移/移出、创建/加入/停止对话框、历史折叠区及写后刷新 |
| `crates/forge-ui/src/shell.rs` | 改 | 构造 `OverviewPage` 时注入 `SharedScheduleWrite` |
| `crates/forge-dispatch/tests/{schedule.rs,studio_read.rs}` | 改 | 覆盖 `reorder_chain` 成功/fail-closed/旧事件兼容、`project_schedule` 生效队列与历史队列集成测试 |
| `crates/forge-ui/tests/`（概览交互测试与走查场景） | 改 / 增 | `TestAppContext` 注入假 `StudioReader` + `ScheduleWrite` 验证空态、创建、加入、重排、移出、停止、历史展开与错误态，补走查场景 |
| `.forge/specs/forge-studio/design/ui-design.md` | 改 | 同步登记概览页「执行队列」区块规范 |

### 复用核销与对齐结论

- **复用核销**：复用既有 `forge_dispatch::schedule::{ScheduleLog, fold, chain_head_of}` 事件流与顺序门禁；复用 `gpui-kit` 的 `Dialog`、`Collapsible`、`Button`、`Tag`、`Input`、`Notification` 与 `crates/forge-ui/src/common/widgets/{pill, states}`，不新造通用组件。
- **DB 对齐**：沿用 `dispatch_events` 既有表结构与 `idx_dispatch_events_scope` 索引，零 schema 迁移；遵循 `read-sql-no-uuid-id-tiebreak`（按 `seq ASC` 读取）。
- **UI 边界对齐**：守 `forge-ui-no-shared-conn-read`（读走 `SqliteStudioReader`）、`forge-ui-no-kernel-internal-path`（经 `forge_dispatch::studio_read` 导出）、`forge-ui-page-no-cross-import`。

## tiers 交付档位

- `function`：`ScheduleUpdatedPayload` 向后兼容折叠、`reorder_chain` 校验逻辑与历史队列折叠纯函数单测。
- `internal-api`：`ScheduleLog::reorder_chain` 短事务落库与 fail-closed、`StudioReader::project_schedule` 真库集成测试。
- `ui`：概览页「执行队列」区块展示、空态/错误态、创建/加入/重排/移出/停止交互与历史折叠区（`TestAppContext` + `--profile walkthrough` 走查）。
- `docs`：`ui-design.md` 规范同步。

## Goals 与 AC

### Goal 1 内核重排写径与执行队列只读读面

- `ScheduleLog::reorder_chain` 在开链状态下仅调整节点顺序并保留既有 `done` 集合，新顺序的首个未完成节点即时成为 `chain_head_of` 并被 `check_gate` 放行。〔function〕
- `ScheduleLog::reorder_chain` 对已关链、空清单或与当前链节点集合不一致的入参 fail-closed 拒绝且 `dispatch_events` 零落库。〔internal-api〕
- `ScheduleUpdatedPayload` 向后兼容不含重排字段的历史 `schedule.updated` 事件，旧事件重放结果不变。〔function〕
- `StudioReader::project_schedule` 经只读连接池单次返回当前项目的生效队列投影（含当前执行节点、已完成态及对应 Spec 标题/状态/任务进度）与倒序历史队列清单（含结束类型与停止原因）。〔internal-api〕

### Goal 2 概览页「执行队列」区块展示与空态/历史态

- 当前项目无生效执行队列时，概览页「执行队列」区块折叠为单行紧凑空态并给出「创建队列」按钮。〔ui〕
- 当前项目存在生效执行队列时，概览页「执行队列」区块按执行顺序展示全部规格，清晰区分已完成、当前执行与排队中三态，并显示对应 Spec 标题与任务进度。〔ui〕
- 点击执行队列中的 Spec 项可跳转至对应规格详情页。〔ui〕
- 存在历史队列时，区块底部提供默认收起的「历史队列」折叠区，展开后按时间倒序展示每条历史队列的规格顺序、完成数、结束类型与停止原因。〔ui〕
- 执行队列读面失败时区块显示明确错误态与重试按钮，与无队列空态可区分，且不阻塞概览页其余区块渲染。〔ui〕

### Goal 3 执行队列可视化写操作

- 点击「创建队列」弹出 Spec 选择对话框，展示当前项目 Spec 列表（含状态与任务进度），按选定顺序提交后刷新显示新队列。〔ui〕
- 队列生效时点击「加入队列」弹出 Spec 选择对话框（自动过滤已在队列中的 Spec），提交后新规格追加至队尾并即时刷新。〔ui〕
- 队列生效时可对未完成规格执行上移 / 下移重排，提交后经 `reorder_chain` 落库，已完成规格位置与完成态保持不变且「当前执行」同步更新。〔ui〕
- 队列生效时可移出规格并即时刷新列表与「当前执行」；仅剩最后一个规格时禁用移出并提示改用「停止队列」。〔ui〕
- 点击「停止队列」弹出确认对话框并要求填写非空停止原因（空白时禁用确认），提交后关闭队列、区块回到空态并将该队列归入历史区。〔ui〕
- 任一执行队列写操作失败时弹出非自动隐藏错误提示并保持页面状态一致，不静默吞错。〔ui〕

### Goal 4 设计文档同步

- `.forge/specs/forge-studio/design/ui-design.md` 同步登记概览页「执行队列」区块的布局、空态折叠、三态词表、编辑弹窗与历史区交互口径。〔docs〕
