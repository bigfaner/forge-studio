# Studio 执行队列管理：概览页多并行可视化队列、Worktree 归属与内核重排

## 用户旅程

```mermaid
flowchart LR
    U(("开发者")) --> OV["项目概览页 → 执行队列区块"]
    OV -->|"无活跃队列（紧凑单行空态）"| CR["创建队列对话框<br/>从进行中/已批准 Spec 勾选并拖拽定序<br/>（无需指定 Worktree）"]
    OV -->|"有 1..N 条并行活跃队列"| VIEW["按队列查看各自规格与 Worktree 归属<br/>已完成 / 当前执行 / 排队中 · Spec 进度"]
    VIEW -->|"新建队列"| CR
    VIEW -->|"点击规格项"| SD["跳转规格详情页"]
    VIEW -->|"复制单条队列信息"| CP["一键复制结构化 Markdown<br/>转发 Agent 在目标 Worktree 启动"]
    VIEW -->|"加入队列"| AP["加入队列对话框（进行中/已批准 · 排除已入任意活跃队列项）"]
    VIEW -->|"拖拽或上移/下移未完成规格"| RE["内核 reorder_chain(chain_id)（保留 done）"]
    VIEW -->|"移出规格（非末项）"| RM["内核 update_chain(chain_id, remove)"]
    VIEW -->|"停止队列"| ST["停止确认框（必填停止原因 · 仅停本队列）"]
    CR & AP & RE & RM & ST --> RF["落库并刷新区块"]
    AG(("Agent · 任意 Worktree")) -->|"claim_task（hook 自动注入 cwd）"| WT["attempt.claimed 记录 worktree<br/>队列读面自动投影归属 Worktree"]
    OV -->|"展开折叠区"| HIS["历史队列（倒序 · 结束类型与停止原因）"]
```

- **根本需求界定**：`forge-dispatch` 原先仅支持每项目单一串行队列（新建会覆盖旧链、链外容器一律被拒），无法满足开发者在同一项目的多个 git worktree 上并行推进多条规格队列的真实工作流；同时桌面端缺少可视化观察与操控入口，内核也缺少保留已完成节点（`done`）的重排写径。本 Spec 将内核升级为**同项目多并行执行队列（按 `chain_id` 独立管理）**，通过 `claim_task` 任务上报的 `cwd`（`workspace_root`）自动投影每条队列当前所在的 worktree，同步升级 MCP 队列工具兼容多链，并在概览页提供多队列可视化展示、创建/加入/拖拽重排/移出/停止、一键复制与历史队列折叠查看。
- **意图推断**：`feature` + `enhancement`。Forge Studio 专注管理与编排、不内置执行器；开发者在 Studio 编排好一条或多条互不重叠的规格队列（无需手选 worktree），一键复制发给在不同 worktree 运行的 Agent 各自开工，Agent 领取任务后 Studio 自动显示每条队列正在哪个 worktree 上推进。
- **界面术语口径**：遵循 Studio「去内部词」原则，界面可见文案统一使用「执行队列」「当前执行」「排队中」「创建队列」「加入队列」「移出」「停止队列」「历史队列」「Worktree」，不上屏「编排链 / 链头 / 开链 / 停链」等内部词；内核与数据库侧保持 `schedule` / `chain_id` 命名不变。

## 方案

### 1. 内核多并行队列、门禁与 Worktree 上报（`forge-dispatch`）

- **增量 v3 部分索引 + 按 `chain_id` 多链折叠**：
  - `dispatch_events` 表（`stream = 'schedule', slug IS NULL, entity_id = chain_id`）既有结构天然支持按 `entity_id` 区分多条链；另追加 v3 轻量部分索引 `idx_dispatch_events_attempt_claimed ON dispatch_events(project_key, slug, seq DESC) WHERE stream = 'attempt' AND event_type = 'attempt.claimed'`（只追加迁移，不改 v1/v2），使 Worktree 投影在长历史 `attempt` 流下保持 $O(\log N)$ 倒序早停。
  - 折叠模型升级为 `MultiScheduleState { open: Vec<ActiveSchedule>, history: Vec<ClosedSchedule> }`（保留兼容性封装）：`ScheduleCreated` **新增**一条活跃链而不再覆盖既有活跃链；`ScheduleNodeDone` / `ScheduleUpdated` / `ScheduleStopped` 严格按 `event.entity_id == chain_id` 路由到对应活跃链。
  - **跨链互斥不变量**：同一 `slug` 不可同时作为**未完成项**（`!done`）存在于两条活跃链中；`create_chain` 与 `update_chain(append)` 在 `BEGIN IMMEDIATE` 短事务内 fail-closed 校验，若任一目标 `slug` 在其他活跃链中处于未完成态（`c.slugs.contains(slug) && !c.done.contains(slug)`）则拒绝并零落库（新 typed 错误 `DispatchError::ScheduleSlugConflict` → `ERR_SCHEDULE_SLUG_CONFLICT`）。
- **门禁语义升级（链外自由 Spec 放行）**：
  - `check_gate` 按 `slug` 查找其作为**未完成项**所属的活跃链（`c.slugs.contains(slug) && !c.done.contains(slug)`）：
    - 若 `slug` 不在任何活跃链中 → **放行（`Ok(())`）**，不阻塞其他 worktree 上独立执行的自由 Spec。
    - 若 `slug` 属于某活跃链 `C` → 仅当 `slug == chain_head_of(C)` 时放行；否则返回 `PrevNotCompleted`（直接后继）或 `NotHead`（更靠后节点），并指名链 `C` 的 `chain_head` 与 `chain_id`。
- **向后兼容重排与自动关链**：
  - `ScheduleUpdatedPayload` 新增 `#[serde(default, skip_serializing_if = "Option::is_none")] pub order: Option<Vec<String>>`（`append`/`remove` 补 `#[serde(default)]`）：`order == None` 沿用既有 `updated_slugs` 语义；`order == Some(new_slugs)` 原位更新对应链 `slugs` 并保留 `done`。
  - `ScheduleLog::reorder_chain(project_key, chain_id, slugs)`：在 `BEGIN IMMEDIATE` 短事务内 fail-closed 校验——目标 `chain_id` 必须处于开链态（否则 `ScheduleClosed`）、清单非空（否则 `EmptyChain`）、去重规范化后与该链当前 `slugs` 集合严格一致（否则 `ScheduleReorderMismatch` → `ERR_SCHEDULE_REORDER_MISMATCH`），零落库返回错误；通过则追加 `schedule.updated`。
  - `ScheduleLog::update_chain(project_key, chain_id, update)`：移除节点后若该链剩余节点非空但全部已在 `done` 集合中（`chain_head_of == None`），同事务追加 `schedule.stopped`（`reason = CHAIN_COMPLETED_REASON`、`auto_completed = true`）自动关链，不留无头开链。
  - `ScheduleLog::mark_node_done(project_key, slug)`：按 `slug` 定位其所属活跃链并仅收口该链（末节点完成时自动关该链，不影响同项目其他并行活跃链）。
- **任务上报 Worktree 与只读投影（`StudioReader::project_schedule`）**：
  - `ClaimStepInput` 新增 `worktree: Option<&str>`（由 `forge-mcp` `handle_claim_task` 从 hook 注入的 `cwd` 解析出的 `address.workspace_root` 传入）；`AttemptClaimedPayload` 新增向后兼容可选字段 `#[serde(default, skip_serializing_if = "Option::is_none")] pub worktree: Option<String>`，领取落盘时同步记录。
  - `StudioReader::project_schedule(&ProjectInput) -> Result<ProjectScheduleView, ReadError>`：
    - trait 提供默认实现（返回 `Ok(ProjectScheduleView::default())`），避免波及无关测试替身。
    - `SqliteStudioReader` 经独立只读连接池单次会话读取 `schedule` 流、关联全部活跃链节点的 `spec_specs` / `task_tasks` 进度，并批量查询活跃链容器最近一次 `attempt.claimed` 的 `worktree`（优先取当前执行项 `head` 最近一次上报的 `worktree`，若 `head` 尚未领取则回退取该队列内最近一次领取上报的 `worktree`，均无则为 `None`）。
    - 输出 `open: Vec<OpenScheduleView>`（每条含 `chain_id`、`created_at`、`head`、`worktree: Option<String>`、`worktree_conflict: bool`——当多条活跃链投影到同一非空 `worktree` 时标记为 `true` 供 UI 琥珀提醒但不硬拒绝、以及有序 `nodes: Vec<ScheduleNodeView>`）与 `history: Vec<ClosedScheduleSummary>`（倒序，含结束类型与停止原因）。

### 2. MCP 队列工具兼容多并行链（`forge-mcp`）

- `create_schedule`：改为新增一条独立活跃队列（不再覆盖既有开链），回执输出新队列的 `chain_id`、顺序与当前链头；若传入 `slugs` 与既有活跃链冲突则返回 `ERR_SCHEDULE_SLUG_CONFLICT`。
- `update_schedule` / `stop_schedule`：新增可选参数 `chain_id: Option<String>`：
  - 显式传入 `chain_id` 时精确操作该链；
  - 省略 `chain_id` 时：若当前项目仅有 1 条活跃队列则自动命中（单链体验零变化）；若存在 ≥2 条活跃队列则 fail-closed 返回 typed 错误 `DispatchError::ScheduleAmbiguous`（`ERR_SCHEDULE_AMBIGUOUS`）并在错误信息中列出各活跃 `chain_id` 与链头；若无活跃队列返回 `ERR_SCHEDULE_CLOSED`。

### 3. 概览页多并行「执行队列」区块与写径注入（`forge-ui`）

- **落位与空态静默**：置于概览页中画布（待裁决与规格进度区块之间，位于 `decisions_card` 之后、`spec_card` 之前，不改变 `OverviewBlock::Decisions` 滚动锚点序号）。无活跃队列时折叠为紧凑单行（「未设置执行队列」+「创建队列」按钮）；存在 1..N 条活跃队列时展开展示区块头部（汇总计数 +「新建队列」按钮）与按队列分组的并行队列卡片/分区。
- **单条活跃队列头部与 Worktree 归属**：
  - 展示该队列进度（`done/total 已完成`）、**Worktree 归属标识**（已上报时展示 worktree 目录名/路径，尚未有任务领取时展示中性文案「待执行 · 未绑定 Worktree」；若多条活跃队列投影到同一 worktree 则额外显示琥珀提醒胶囊「同 Worktree 并行」但不阻断操作），以及单条队列动作条（一键复制 / 加入队列 / 停止队列）。
  - **一键复制队列信息（转发 Agent 执行）**：每条活跃队列头部复用 `widgets::copy_button_with_tooltip`（tooltip「复制执行队列信息」），经纯函数 `format_schedule_copy_text` 输出结构化 Markdown 写入剪贴板（含项目标识、队列 ID、当前归属 Worktree 若有、当前执行规格与 `.forge/specs/{head}/spec.md` 路径、进度、按序三态规格清单与按序推进指引），方便直接粘贴给在目标 worktree 工作的 Agent 启动执行。
- **行内三态与交互（按 `chain_id` 独立操作）**：
  - **已完成**：绿点 + 绿胶囊 + 降噪只读，不可拖拽、不可重排。
  - **当前执行**（本队列唯一放行规格）：琥珀徽标「当前执行」；同未完成项一样支持拖拽调序、上移/下移与移出。
  - **排队中**：中性灰胶囊，支持在本队列未完成区间内拖拽调序（GPUI `on_drag` / `drag_over` / `on_drop`，带 `chain_id` 作用域隔离，不跨队列拖放）与上移/下移按钮（首未完成项禁上移、末项禁下移）、移出按钮（本队列仅剩 1 项时禁用并提示改用「停止队列」；移出本队列最后一个未完成项而尚有已完成项时内核自动关链并归入历史）。
  - 点击规格内容主体发 `OverviewEvent::OpenSpec { slug, view: SpecView::AcLink }` 跳转规格详情页。
- **对话框**：
  - **创建队列**：无需选择 worktree；从当前项目全量「进行中（`in_progress`）」与「已批准（`approved`）」Spec 中**自动忽略已完成的 Spec 以及被编入其他活跃队列且尚未完成（`!done`）的 Spec**，进行中排前、已批准排后；双栏多选并支持已选清单拖拽与上移/下移定序；未选禁确认。
  - **加入队列**（针对指定 `chain_id`）：同上筛选范围（全量 `in_progress` + `approved`，自动忽略已完成 Spec、本队列已有项以及其他活跃队列中的未完成 Spec），支持拖拽定序后追加至该队列末尾。
  - **停止队列**（针对指定 `chain_id`）：确认框明示仅关闭本队列并解除本队列内规格的顺序门禁（不影响其他并行队列），必填非空停止原因（纯空白禁确认）。
- **历史队列**：存在历史记录时在区块底部提供默认收起的 `Collapsible` 折叠区「历史队列 (N)」，展开后倒序展示规格顺序、完成数、结束类型与停止原因。
- **架构边界**：`OverviewPage` 通过注入的 `SharedReader` / `OverviewReadSource` 读、经 `SharedScheduleWrite`（按 `chain_id` 路由，挂入 `crates/forge-ui/src/studio_read.rs` `StudioDecisionFaces` 组合根并在 `overview::build` 注入）写，渲染与测试路径零 `open_forge_db` / `SharedConn` 泄漏。

## 改动范围

| 文件 | 动作 | 内容 |
|---|---|---|
| `crates/forge-dispatch/src/errors.rs` | 改 | 新增 `ScheduleReorderMismatch`（`ERR_SCHEDULE_REORDER_MISMATCH`）、`ScheduleSlugConflict`（`ERR_SCHEDULE_SLUG_CONFLICT`）、`ScheduleAmbiguous`（`ERR_SCHEDULE_AMBIGUOUS`） |
| `crates/forge-dispatch/src/schedule.rs` | 改 | 多并行开链折叠模型（`fold_schedules`）、`ScheduleUpdatedPayload` 向后兼容 `order` 字段、`create_chain`（新增不覆盖 + 跨链互斥）、`update_chain(chain_id)`（含全完成自动关链）、`reorder_chain(chain_id)`、`stop_chain(chain_id)`、`mark_node_done` 按 slug 路由、以及链外放行的多链 `check_gate` |
| `crates/forge-dispatch/src/attempts.rs` | 改 | `AttemptClaimedPayload` 新增向后兼容可选 `worktree: Option<String>` 字段 |
| `crates/forge-dispatch/src/claim.rs` | 改 | `ClaimStepInput` 新增 `worktree: Option<&str>` 并落入 `attempt.claimed`；`schedule_gate` 切至多并行链门禁 |
| `crates/forge-dispatch/src/migrations.rs` | 改 | 追加 v3 迁移（`STUDIO_VERSION_CEILING = 3`）：新增部分索引 `idx_dispatch_events_attempt_claimed(project_key, slug, seq DESC) WHERE stream = 'attempt' AND event_type = 'attempt.claimed'` |
| `crates/forge-dispatch/src/studio_read/{mod.rs,types.rs,schedule.rs}` | 改 / 增 | 新增 `ProjectScheduleView`（`open: Vec<OpenScheduleView>` 含 `worktree` / `worktree_conflict` + `history`）、`SchedulableSpecRow` 与 `StudioReader::{project_schedule, schedulable_specs}`（trait 默认实现 + `SqliteStudioReader` 只读索引查询，SQL 侧过滤 `in_progress`/`approved`） |
| `crates/forge-mcp/src/tools/{claim_tools.rs,schedule_tools.rs}` | 改 | `handle_claim_task` 传入 `address.workspace_root` 作为 `worktree`；`create_schedule` 返回 `chain_id`、`update_schedule`/`stop_schedule` 支持可选 `chain_id`（单链可省、多链必填） |
| `crates/forge-ui/src/studio_read.rs` | 改 | 新增按 `chain_id` 操控的 `ScheduleWrite` / `SharedScheduleWrite` 并接入 `StudioDecisionFaces` 生产组合根 |
| `crates/forge-ui/src/pages/project/{overview_data.rs,overview.rs}` | 改 | 概览读面装配 `load_schedule` 与纯函数 `format_schedule_copy_text`；`overview::build` 注入 `SharedScheduleWrite`；概览页待裁决与规格进度之间新增多并行「执行队列」区块（Worktree 归属标签、同 Worktree 提醒、空态/错误态、一键复制、拖拽与按钮调序、创建/加入/停止弹窗、历史折叠区） |
| `crates/forge-dispatch/tests/{schedule.rs,claim.rs,studio_read.rs}` | 改 | 覆盖多并行链创建/互斥/门禁/重排/自动关链、`attempt.claimed` worktree 记录与 `project_schedule` 多链 + worktree 投影 |
| `crates/forge-mcp/tests/` | 改 | 覆盖多链 `create_schedule` 与 `update_schedule`/`stop_schedule` 的 `chain_id` 省略/指定/歧义 fail-closed |
| `crates/forge-ui/tests/`（概览交互测试与走查场景） | 改 / 增 | `TestAppContext` 验证多并行队列展示、Worktree 归属与冲突提醒、空态、创建、加入、拖拽与按钮重排、移出、停止、一键复制、历史展开与错误态，补走查场景 |
| `.forge/specs/forge-studio/design/ui-design.md` | 改 | 同步登记概览页多并行「执行队列」区块规范（含 Worktree 归属投影与一键复制） |

### 复用核销与对齐结论

- **复用核销**：复用既有 `dispatch_events`（`stream = 'schedule'`, `entity_id = chain_id`）与 `attempt.claimed` 事件流；复用 `forge-mcp` `resolver.resolve` 已解析出的 `address.workspace_root`；复用 `gpui-kit` 的 `Dialog`、`Collapsible`、`Button`、`Tag`、`Input`、`Notification` 与 `crates/forge-ui/src/common/widgets/{pill, states, copy_button_with_tooltip}`。
- **DB 对齐**：沿用 `dispatch_events` 既有表结构与 `idx_dispatch_events_scope` 索引，只追加 v3 部分索引 `idx_dispatch_events_attempt_claimed`（守数据库迁移不可变红线）；读面遵循 `read-sql-no-uuid-id-tiebreak`（按 `seq` 排序）与 `coding.md#memory-filter`（SQL 侧过滤 `spec_status IN ('in_progress', 'approved')`，禁拉全量历史 Spec 内存过滤）。
- **UI 边界对齐**：守 `forge-ui-no-shared-conn-read`、`forge-ui-no-kernel-internal-path`、`forge-ui-page-no-cross-import`。

## tiers 交付档位

- `function`：多链事件折叠（含旧 `ScheduleUpdatedPayload` 与旧 `AttemptClaimedPayload` 向后兼容）、多链 `check_gate`、历史折叠、`format_schedule_copy_text` 与可编组 Spec 过滤/未完成区间重排纯函数单测。
- `internal-api`：`ScheduleLog` 多链 `create_chain`（互斥）/ `reorder_chain` / `update_chain`（自动关链）/ `stop_chain`、`claim_step` 记录 `worktree` 与 `StudioReader::project_schedule` 真库集成测试。
- `public-api`：MCP 工具 `create_schedule` / `update_schedule` / `stop_schedule` 的多链 `chain_id` 契约与 `claim_task` 传入 `workspace_root` 集成契约测试。
- `ui`：概览页多并行「执行队列」区块展示、Worktree 归属与冲突提醒、空态/错误态、一键复制、创建/加入/拖拽与按钮重排/移出/停止交互与历史折叠区（`TestAppContext` + `--profile walkthrough` 走查）。
- `docs`：`ui-design.md` 规范同步。

## Goals 与 AC

### Goal 1 内核多并行队列、门禁与 Worktree 上报投影

- 同项目允许同时存在多条独立活跃队列（按 `chain_id` 区分），`create_chain` 新增活跃队列而不覆盖既有活跃队列，且禁止将已在其他活跃队列中处于未完成态（`!done`）的 `slug` 重复编入另一条活跃队列（fail-closed 返回 `ERR_SCHEDULE_SLUG_CONFLICT` 且零落库）。〔internal-api〕
- 多并行队列门禁仅约束已入队规格（每条活跃队列仅放行本队列首个未完成节点，其余节点返回对应链头拒绝），不在任何活跃队列中的自由规格允许直接 `claim_task` 放行。〔function〕
- `ScheduleLog::reorder_chain` 在指定活跃 `chain_id` 上仅调整节点顺序并保留既有 `done` 集合，新顺序的首个未完成节点即时成为该队列链头并被 `check_gate` 放行。〔function〕
- `ScheduleLog::reorder_chain` 对已关链、空清单或与目标链节点集合不一致的入参 fail-closed 拒绝（含 `ERR_SCHEDULE_REORDER_MISMATCH`）且 `dispatch_events` 零落库。〔internal-api〕
- `ScheduleLog::update_chain` 移出节点后若该队列剩余节点均已在 `done` 集合中，同事务追加 `schedule.stopped`（`auto_completed = true`）自动关链，不影响同项目其他并行队列。〔internal-api〕
- `ScheduleUpdatedPayload` 与 `AttemptClaimedPayload` 向后兼容不含新增可选字段（`order` / `worktree`）的历史事件，旧事件重放结果不变。〔function〕
- `claim_task` 领取任务时将 hook 注入 `cwd` 解析出的 `workspace_root` 写入 `attempt.claimed` 的 `worktree` 字段；`StudioReader::project_schedule` 经只读连接池单次返回全部活跃队列投影（含每条队列当前执行项/最近任务上报的 `worktree` 归属、多队列同 `worktree` 冲突标记及对应 Spec 标题/状态/任务进度）。〔internal-api〕
- `StudioReader::project_schedule` 经只读连接池返回当前项目的倒序历史队列清单（含规格顺序、完成数、结束类型与停止原因）。〔internal-api〕

### Goal 2 MCP 队列工具多链兼容

- MCP `create_schedule` 新增一条独立活跃队列并在回执中返回 `chain_id`，跨链重复 slug 时返回 `ERR_SCHEDULE_SLUG_CONFLICT`。〔public-api〕
- MCP `update_schedule` 与 `stop_schedule` 支持可选 `chain_id`：仅存在 1 条活跃队列时省略 `chain_id` 自动命中，存在多条活跃队列时省略则 fail-closed 返回 `ERR_SCHEDULE_AMBIGUOUS` 并列出活跃 `chain_id`。〔public-api〕

### Goal 3 概览页多并行「执行队列」区块展示、Worktree 归属与一键复制

- 当前项目无活跃执行队列时，概览页「执行队列」区块折叠为单行紧凑空态并给出「创建队列」按钮。〔ui〕
- 当前项目存在一条或多条并行活跃执行队列时，概览页「执行队列」区块按队列分别展示全部规格、已完成/当前执行/排队中三态、对应 Spec 标题与任务进度，并提供「新建队列」入口。〔ui〕
- 每条活跃队列头部根据任务上报投影展示当前所在 Worktree（尚无任务领取时显示未绑定提示）；当多条活跃队列落在同一 Worktree 时展示琥珀冲突提醒而不阻断操作。〔ui〕
- 点击执行队列中的 Spec 项可跳转至对应规格详情页。〔ui〕
- `format_schedule_copy_text` 将指定活跃执行队列格式化为包含队列标识、当前 Worktree（若有）、当前执行规格、按序规格三态与任务进度及对应 Spec 文档路径的结构化 Markdown。〔function〕
- 每条活跃队列头部提供一键复制按钮，点击后将该队列的结构化信息写入剪贴板以便直接转发给目标 Worktree 的 Agent 执行。〔ui〕
- 存在历史队列时，区块底部提供默认收起的「历史队列」折叠区，展开后按时间倒序展示每条历史队列的规格顺序、完成数、结束类型与停止原因。〔ui〕
- 执行队列读面失败时区块显示明确错误态与重试按钮，与无队列空态可区分，且不阻塞概览页其余区块渲染。〔ui〕

### Goal 4 多并行执行队列可视化写操作

- 点击「创建队列 / 新建队列」弹出无需指定 Worktree 的 Spec 选择对话框，展示当前项目「进行中（`in_progress`）」与「已批准（`approved`）」Spec（含状态徽标与任务进度），自动忽略已完成（`completed`）等不可编组状态及被编入其他活跃队列的未完成（`!done`）Spec，支持勾选及拖拽/按钮调整顺序，提交后新增一条活跃队列并刷新。〔ui〕
- 点击指定队列的「加入队列」弹出 Spec 选择对话框，列出当前项目「进行中（`in_progress`）」与「已批准（`approved`）」Spec（自动忽略已完成 Spec、本队列已有项及被编入其他活跃队列的未完成 Spec），支持调整新增顺序，提交后追加至该队列队尾并即时刷新。〔ui〕
- 可通过拖拽本队列未完成规格（或点击上移 / 下移按钮）在本队列未完成区间内重排顺序，松手/提交后经 `reorder_chain(chain_id)` 落库，已完成规格位置与完成态保持不变且该队列「当前执行」同步更新。〔ui〕
- 可移出指定队列的非末项规格并即时刷新该队列与「当前执行」（若移出该队列最后未完成项则随内核自动关链并归入历史区，不影响其他并行队列）。〔ui〕
- 指定队列仅剩最后一个规格时禁用其移出按钮并提示改用「停止队列」。〔ui〕
- 点击指定队列的「停止队列」弹出确认对话框并要求填写非空停止原因（空白时禁用确认），提交后仅关闭该队列并将其归入历史区（无剩余活跃队列时区块回到空态）。〔ui〕
- 任一执行队列写操作失败时弹出非自动隐藏错误提示并保持页面状态一致，不静默吞错。〔ui〕

### Goal 5 设计文档同步

- `.forge/specs/forge-studio/design/ui-design.md` 同步登记概览页多并行「执行队列」区块的布局、Worktree 归属投影与冲突提醒、空态折叠、三态词表、一键复制、编辑弹窗与历史区交互口径。〔docs〕
