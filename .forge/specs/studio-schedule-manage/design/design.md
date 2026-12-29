# Studio 执行队列管理：综合设计（`studio-schedule-manage`）

> 本文汇总各设计面子代理产出，逐 Goal 对齐 [spec.md](../spec.md) 全部 5 个 Goal、26 条 AC：
> - 架构与数据面：[architecture.md](architecture.md)（`architect`）
> - 对外 MCP 契约：[api-usage.md](api-usage.md)（`architect`，`public-api` 必出）
> - 界面与交互面：[ui-usage.md](ui-usage.md)（`ui-designer`，`ui` 必出）
> - 测试分层与取证：[test-plan.md](test-plan.md)（`test-master`）

---

## 1. 整体架构与数据流

```mermaid
flowchart LR
    AG["Agent（Worktree A / B）"] -->|"claim_task（hook 注入 cwd）"| MCP["forge-mcp<br/>schedule_tools / claim_tools"]
    OV["OverviewPage<br/>多并行执行队列区块 + 三弹窗"] -->|"SharedReader / OverviewReadSource"| SR["SqliteStudioReader<br/>独立只读池 · project_schedule"]
    OV -->|"SharedScheduleWrite（按 chain_id）"| ROOT["StudioDecisionFaces<br/>studio_read.rs 唯一组合根"]
    ROOT & MCP -->|"BEGIN IMMEDIATE 短事务"| DISP["forge-dispatch<br/>ScheduleLog / claim_step"]
    SR & DISP --> DB[("forge.db<br/>dispatch_events / spec_specs / task_tasks<br/>v3 追加 attempt.claimed 部分索引")]
```

- **单向依赖与边界**：`forge-ui` / `forge-mcp` → `forge-dispatch` → `forge-db`，零新增 crate；`migrations.rs` 仅追加 v3 部分索引 `idx_dispatch_events_attempt_claimed`（v1/v2 不可变）；守 `forge-ui-no-shared-conn-read`、`forge-ui-no-kernel-internal-path`、`forge-ui-page-no-cross-import`、`read-sql-no-uuid-id-tiebreak`、`coding.md#memory-filter`、`forge-ui-no-raw-status-display`。
- **读写分离**：读经 `SqliteStudioReader` 独立只读连接池，命中索引且零 N+1；写经 `ScheduleLog` / `claim_step` 走短事务，连接锁不跨 `.await`。

---

## 2. 逐 Goal 设计对齐

### Goal 1：内核多并行队列、门禁与 Worktree 上报投影（8 条 AC）

详见 [architecture.md](architecture.md) §2–§5：

1. **多并行开链模型与跨链互斥（G1-AC1）**：
   - `fold_schedules` 单遍 $O(E)$ 折叠输出 `MultiScheduleState { open: Vec<ActiveSchedule>, history: Vec<ClosedSchedule> }`；`ScheduleCreated` 新增独立活跃链而不再覆盖既有活跃链；事件严格按 `entity_id == chain_id` 路由。
   - `create_chain` 与 `update_chain(append)` 在 `BEGIN IMMEDIATE` 内校验跨链互斥：任一 `slug` 在其他活跃链中处于**未完成态（`!done`）**即 fail-closed 返回 `DispatchError::ScheduleSlugConflict`（`ERR_SCHEDULE_SLUG_CONFLICT`）且零落库。
2. **多链门禁与链外放行（G1-AC2）**：
   - `check_gate_multi` 按 `slug` 查找所属活跃链：不在任何活跃链中的自由 Spec 直接放行（`Ok(())`）；在链内时仅放行所属链的 `active_head_of`，否则返回 `PrevNotCompleted` 或 `NotHead` 并附 `chain_id`、`head`、`chain`。
   - 受影响调用面同步切至多链：`claim.rs::schedule_gate`、`stop.rs::next_chain_head`、`task_query_tools.rs`、`progress.rs::mark_node_done`（按 `slug` 自动路由所属链）。
3. **重排、fail-closed 与自动关链（G1-AC3 / G1-AC4 / G1-AC5 / G1-AC6）**：
   - `ScheduleUpdatedPayload` 新增 `#[serde(default, skip_serializing_if = "Option::is_none")] pub order: Option<Vec<String>>`（`append` / `remove` 补 `#[serde(default)]`）；`AttemptClaimedPayload` 新增 `#[serde(default, skip_serializing_if = "Option::is_none")] pub worktree: Option<String>`，历史事件重放零变化。
   - `reorder_chain(project_key, chain_id, slugs)` 先校验入参非空、解析目标链（`ScheduleClosed` / `ScheduleAmbiguous`），再校验 `same_slug_set`（不一致返 `ERR_SCHEDULE_REORDER_MISMATCH`），任一失败 `ROLLBACK` 零落库；成功则保留 `done` 并更新新链头。
   - `update_chain` 移出节点后若该链剩余节点全在 `done`（`active_head_of == None`），同事务追加 `schedule.stopped`（`reason = CHAIN_COMPLETED_REASON`、`auto_completed = true`）仅关闭本链，不影响其他并行队列。
4. **Worktree 上报与 `StudioReader::project_schedule`（G1-AC7 / G1-AC8）**：
   - `ClaimStepInput` 新增 `worktree: Option<&str>`，`handle_claim_task` 传入 `address.workspace_root` 并落入 `attempt.claimed` 的 `worktree` 字段。
   - `StudioReader::project_schedule(&ProjectInput) -> Result<ProjectScheduleView, ReadError>`（trait 提供默认实现，`SqliteStudioReader` 经只读池查询：`dispatch_events` 命中 `idx_dispatch_events_scope`、`spec_specs` 命中 `uq_spec_specs_project_slug`、`task_tasks` 命中 `idx_task_tasks_container`、`attempt.claimed` 经 v3 部分索引 `idx_dispatch_events_attempt_claimed` 按 `ORDER BY seq DESC LIMIT 1` 倒序早停取最新 worktree）。
   - 每条活跃链优先取 `head` 最近一次上报的 `worktree`，回退取本队列内最近一次领取上报的 `worktree`，均无为 `None`；多条活跃链投影到同一非空规范化 `worktree` 时标记 `worktree_conflict = true`；`history` 按 `seq` 稳定倒序返回（含 `ScheduleCloseKind::{AutoCompleted, ManualStopped}`、完成数、顺序与原因）。

### Goal 2：MCP 队列工具多链兼容（2 条 AC）

详见 [api-usage.md](api-usage.md) §1–§2：

- **`create_schedule`（G2-AC1）**：新增独立活跃队列（不覆盖旧链），回执输出 `chain_id`、顺序与当前链头；跨链重复 slug 返回 `ERR_SCHEDULE_SLUG_CONFLICT`。
- **`update_schedule` / `stop_schedule`（G2-AC2）**：新增可选参数 `chain_id`；通过内核单源 `resolve_target_chain` 路由——仅 1 条活跃队列时省略自动命中，≥2 条活跃队列时省略 fail-closed 返回 `ERR_SCHEDULE_AMBIGUOUS` 并列出各活跃 `chain_id` 与链头，无活跃队列返 `ERR_SCHEDULE_CLOSED`。

### Goal 3：概览页多并行「执行队列」区块展示、Worktree 归属与一键复制（8 条 AC）

详见 [ui-usage.md](ui-usage.md) §2–§3、§6 与 [architecture.md](architecture.md) §6：

1. **落位、四态互斥与多队列布局（G3-AC1 / G3-AC2 / G3-AC8）**：
   - 置于概览页中画布 `decisions_card` 之后、`spec_card` 之前（保 `OverviewBlock::Decisions` 锚点索引 2 不变），中性卡片外壳（`amber = false`）。
   - 四态互斥：错误态（`widgets::failure_bar` + 重试，不阻塞其余区块）→ 加载态（2 行骨架）→ 紧凑单行空态（「未设置执行队列」+「创建队列」）→ 1..N 条活跃队列态（区块总头显示 `{N} 条活跃` +「新建队列」，下方按 `ov-schedule-chain-{chain_id}` 子卡纵向分组展示）。
2. **Worktree 归属与冲突提醒（G3-AC3）**：
   - 每条队列子卡头部显示短 ID `#{short_id}`、完成进度与 Worktree 归属标识（已上报显示目录名 + tooltip 完整路径；未领取显示「待执行 · 未绑定 Worktree」；`worktree_conflict == true` 时附加琥珀提醒胶囊「同 Worktree 并行」且不阻断操作）。
3. **三态展示、跳转与一键复制（G3-AC4 / G3-AC5 / G3-AC6）**：
   - 行内严格去内部词，区分「已完成」（绿点 + 绿胶囊 + 降噪只读）、「当前执行」（琥珀胶囊）与「排队中」（中性灰胶囊）；点击内容主体发 `OverviewEvent::OpenSpec { slug, view: SpecView::AcLink }` 跳转规格详情页。
   - `format_schedule_copy_text(project_key, project_name, schedule)` 落 `overview_data.rs`，输出含项目标识、队列短 ID、当前 Worktree（若有）、当前执行规格与 `.forge/specs/{head}/spec.md` 路径、进度、按序三态清单与推进指引的结构化 Markdown；每条队列子卡头部复用 `widgets::copy_button_with_tooltip` 一键写入剪贴板。
4. **历史队列折叠区（G3-AC7）**：
   - 存在历史时底部挂接默认收起的 `Collapsible`「历史队列 (N)」（最大高 `280px` 内滚），倒序展示结束类型胶囊、完成数、规格顺序与非内部常量的停止原因。

### Goal 4：多并行执行队列可视化写操作（7 条 AC）

详见 [ui-usage.md](ui-usage.md) §4–§6 与 [architecture.md](architecture.md) §6：

1. **按 `chain_id` 写径注入与错误提示（G4-AC7）**：
   - `ScheduleWrite` / `SharedScheduleWrite` 挂入 `crates/forge-ui/src/studio_read.rs` `StudioDecisionFaces` 并在 `overview::build` 注入，全写径持 `schedule_inflight` 防重入锁；失败弹 `Notification::error(...).autohide(false)` 并保持页面原状态一致。
2. **创建 / 加入队列对话框（G4-AC1 / G4-AC2）**：
   - 无需指定 Worktree；经 `SharedReader::schedulable_specs(&ProjectInput { project_key })` 在 SQL 侧直接过滤 `in_progress`（前）与 `approved`（后）（不拉全量历史 `completed` Spec，也不受概览首页 10 条分页截断），**自动忽略已完成 Spec 以及被编入其他活跃队列的未完成（`!done`）Spec**（加入队列额外排除本队列已有项）；`640px` 双栏支持勾选与拖拽/按钮定序，空选禁确认。
3. **同队列拖拽与按钮调序（G4-AC3）**：
   - `ScheduleDragPayload` 携带 `chain_id`，仅允许在同队列未完成区间内拖放（跨队列与已完成行不显示落点指示且忽略），与上移/下移按钮共享纯区间计算函数并经 `reorder_chain(chain_id)` 落库，已完成项原位与完成态不变。
4. **移出与停止队列（G4-AC4 / G4-AC5 / G4-AC6）**：
   - 本队列仅剩 1 项时禁用移出并提示改用「停止队列」；移出本队列非末项即时刷新，移出最后未完成项随内核自动关链并归入历史，不影响其他并行队列。
   - 「停止队列」确认框（`480px`）明示仅关闭目标队列（带 `#{short_id}` 与 Worktree 摘要）、不影响其他并行队列，要求非空停止原因（纯空白禁确认）。

### Goal 5：设计文档同步（1 条 AC）

- **G5-AC1**：按 [ui-usage.md](ui-usage.md) §8 精简增量口径同步更新 `.forge/specs/forge-studio/design/ui-design.md` §4.2。

---

## 3. 测试分层与取证概要

详见 [test-plan.md](test-plan.md)（全部 26 条 AC 分层映射 + 13 组可红守卫断言 G-01 至 G-13）：

- **单元层（`function`）**：多链 `fold_schedules`、跨链门禁 `check_gate_multi`、`ScheduleUpdatedPayload.order` & `AttemptClaimedPayload.worktree` 向后兼容、历史倒序折叠、`format_schedule_copy_text`、`schedulable_specs`（跨活跃队列排除）与未完成区间重排纯函数。
- **集成层（`internal-api`）**：真实临时 SQLite 库验证 v3 迁移幂等与 `EXPLAIN QUERY PLAN` 命中 `idx_dispatch_events_scope` + `idx_dispatch_events_attempt_claimed`、`schedulable_specs` SQL 侧只返回 `in_progress`/`approved`、多链创建/互斥（`ERR_SCHEDULE_SLUG_CONFLICT` 零落库）、`reorder_chain` fail-closed（`ERR_SCHEDULE_REORDER_MISMATCH` 零落库）、单链自动关链不影响他链、`claim_step` 写 `worktree`、`SqliteStudioReader::project_schedule` 投影各链 `worktree` + `worktree_conflict`（含路径规范化）。
- **契约与真机 stdio 层（`public-api`）**：`crates/forge-mcp/tests/` 验证 `create_schedule` / `update_schedule` / `stop_schedule` 在 0/1/多链下的省略与显式 `chain_id` 四象限（`ERR_SCHEDULE_AMBIGUOUS` / `ERR_SCHEDULE_SLUG_CONFLICT`）及 `claim_task` 传入 `workspace_root`，并经 `real_stdio_evidence.rs` 补 stdio 真机取证。
- **UI 契约与走查层（`ui`）**：`TestAppContext` 注入假 `OverviewReadSource` + 假 `ScheduleWrite` 全覆盖 14 条 `ui` AC（含同 Worktree 提醒、按 `chain_id` 拖拽隔离与剪贴板校验）；`--profile walkthrough` 2 场景（`overview_schedule_parallel_lifecycle` + `overview_schedule_narrow`）真库真窗口取证。
