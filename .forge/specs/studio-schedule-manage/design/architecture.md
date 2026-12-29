# 架构设计：Studio 多并行执行队列与 Worktree 归属（`studio-schedule-manage`）

> 所辖面：内核多并行队列与 Worktree 上报写径（`forge-dispatch`）、MCP 多链兼容适配（`forge-mcp`，对外契约见同目录 [api-usage.md](file:///Users/fanhuifeng.1/projects/github/fhf/forge-studio/.forge/specs/studio-schedule-manage/design/api-usage.md)）、执行队列只读读面投影（`StudioReader::project_schedule`）、`forge-ui` 组合根写径接线（`ScheduleWrite`）与概览页读面装配边界。

## 1. 模块边界与依赖方向

```mermaid
flowchart TB
    subgraph UI["forge-ui"]
        OV["pages/project/overview.rs<br/>多并行执行队列区块 UI + 弹窗"]
        OVD["pages/project/overview_data.rs<br/>OverviewReadSource / load_schedule<br/>format_schedule_copy_text"]
        ROOT["studio_read.rs（唯一组合根）<br/>StudioDecisionFaces<br/>impl ScheduleWrite"]
    end

    subgraph MCP["forge-mcp"]
        ST["tools/schedule_tools.rs<br/>create/update/stop_schedule<br/>可选 chain_id"]
        CT["tools/claim_tools.rs<br/>claim_task 传 workspace_root"]
    end

    subgraph DISP["forge-dispatch"]
        SR["studio_read 根导出<br/>StudioReader::project_schedule<br/>SqliteStudioReader（独立只读池）"]
        SRS["studio_read/schedule.rs<br/>批量 SQL + Worktree 投影"]
        SCH["schedule.rs<br/>MultiScheduleState / fold_schedules<br/>ScheduleLog / check_gate_multi"]
        CLM["claim.rs / attempts.rs / stop.rs<br/>ClaimStepInput.worktree<br/>AttemptClaimedPayload.worktree"]
        ERR["errors.rs<br/>ScheduleReorderMismatch<br/>ScheduleSlugConflict / ScheduleAmbiguous"]
    end

    subgraph DB["SQLite（forge.db · v3 追加部分索引）"]
        T1["dispatch_events<br/>idx_dispatch_events_scope<br/>idx_dispatch_events_attempt_claimed (v3)"]
        T2["spec_specs<br/>uq_spec_specs_project_slug"]
        T3["task_tasks<br/>idx_task_tasks_container"]
    end

    OV --> OVD
    OV -->|"SharedScheduleWrite"| ROOT
    OVD -->|"SharedReader"| SR
    ROOT -->|"DispatchService::with_event_log"| SCH
    ST --> SCH
    CT --> CLM
    CLM --> SCH
    SR --> SRS
    SRS --> SCH
    SRS -->|"只读连接池"| T1 & T2 & T3
    SCH -->|"BEGIN IMMEDIATE 短事务"| T1
    CLM -->|"BEGIN IMMEDIATE 短事务"| T1
    SCH --> ERR
```

- **单向依赖**：`forge-ui` / `forge-mcp` → `forge-dispatch` → `forge-db`，无回环、不新增 crate；`crates/forge-dispatch/src/migrations.rs` 仅追加 v3 部分索引（`STUDIO_VERSION_CEILING = 3`，v1/v2 文本一字不动）。
- **读写连接隔离**：读面经 `SqliteStudioReader` 的 `forge_db::open_readonly` 独立只读连接池；写面经组合根 `StudioDecisionFaces` 持有的 `DispatchService::with_event_log` 走 `BEGIN IMMEDIATE` 短事务，连接锁不跨 `.await`。
- **Lint 边界守卫**：
  - `forge-ui-no-shared-conn-read`：`open_forge_db` 与写连接唯一收口在 `crates/forge-ui/src/studio_read.rs`；`overview.rs` 与 `overview_data.rs` 只见 `SharedReader`、`Arc<dyn OverviewReadSource>` 与 `SharedScheduleWrite`。
  - `forge-ui-no-kernel-internal-path`：`forge-ui` 消费读面 DTO 只经 `forge_dispatch::studio_read` 根导出，不触碰 `studio_read::types` 或内核 `repos` 内部模块。
  - `forge-ui-page-no-cross-import`：`format_schedule_copy_text` 与读面装配函数落在 `overview_data.rs`（放行数据模块），页面之间零相互 import。
  - `read-sql-no-uuid-id-tiebreak`：事件流查询按 `seq ASC`，`worktree` 聚合按 `MAX(seq)`，无 UUID `id` 排序。
  - `forge-ui-no-raw-status-display`：队列节点状态展示与 Markdown 复制文本一律经 `crate::common::labels::spec_status_label` 映射，不直出 `spec_status` 原值。

---

## 2. 多并行开链折叠模型与载荷向后兼容

### 2.1 `ScheduleUpdatedPayload` 精确形态（`crates/forge-dispatch/src/schedule.rs`）

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduleUpdatedPayload {
    #[serde(default)]
    pub append: Vec<String>,
    #[serde(default)]
    pub remove: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Vec<String>>,
}
```

- 历史 `schedule.updated` 载荷仅含 `{"append":[...],"remove":[...]}`，`#[serde(default)]` 将缺席的 `order` 还原为 `None`，重放结果零变化。
- `update_chain` 写入 `order: None` 时 `skip_serializing_if = "Option::is_none"` 省略该键；`reorder_chain` 写入 `append: []`, `remove: []`, `order: Some(slugs)`。

### 2.2 多并行开链状态与单遍折叠（`fold_schedules`）

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleCloseKind {
    AutoCompleted,
    ManualStopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveSchedule {
    pub chain_id: String,
    pub slugs: Vec<String>,
    pub done: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedSchedule {
    pub chain_id: String,
    pub slugs: Vec<String>,
    pub done: Vec<String>,
    pub created_at: String,
    pub stopped_at: String,
    pub reason: Option<String>,
    pub close_kind: ScheduleCloseKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MultiScheduleState {
    pub open: Vec<ActiveSchedule>,
    pub history: Vec<ClosedSchedule>,
}
```

`pub fn fold_schedules(events: &[DispatchEvent]) -> MultiScheduleState` 按 `seq ASC` 单遍 $O(E)$ 遍历（无 `entity_id` 或载荷反序列化失败时跳过）：

1. **`EventType::ScheduleCreated`**：
   - 向 `open` **新增**一条 `ActiveSchedule { chain_id, slugs: payload.slugs, done: Vec::new(), created_at: event.created_at }`，**不再覆盖**既有活跃链（同一 `chain_id` 重复创建时原地替换该槽）。
2. **`EventType::ScheduleNodeDone`**：
   - 在 `open` 中按 `c.chain_id == chain_id` 定位对应活跃链；仅当 `slug` 在该链 `slugs` 内且尚不在 `done` 内时 `done.push(payload.slug)`。
3. **`EventType::ScheduleUpdated`**：
   - 在 `open` 中按 `c.chain_id == chain_id` 定位对应活跃链；
   - `order == Some(new_slugs)` → `chain.slugs = new_slugs;`；
   - `order == None` → `chain.slugs = updated_slugs(&chain.slugs, &payload.append, &payload.remove);`；
   - 收敛不变量：`chain.done.retain(|s| chain.slugs.contains(s));`。
4. **`EventType::ScheduleStopped`**：
   - 在 `open` 中按 `c.chain_id == chain_id` 移除对应活跃链，归档进 `history`：
     - `stopped_at`: `event.created_at.clone()`
     - `reason`: `Some(payload.reason)`
     - `close_kind`: `if payload.auto_completed { ScheduleCloseKind::AutoCompleted } else { ScheduleCloseKind::ManualStopped }`
5. 遍历结束执行 `history.reverse()`（按 `seq` 稳定倒序，最近结束的在前）；`open` 保持创建先后序。

**单链辅助与不变量**：
- `pub fn active_head_of(chain: &ActiveSchedule) -> Option<&str>`：返回 `chain.slugs` 中首个不在 `chain.done` 的节点。
- 每条活跃链恒满足 `chain.done ⊆ chain.slugs`。
- 已完成节点位置边界：内核 `reorder_chain` 只验「集合严格一致」；UI 层约束已完成节点位置固定、仅在未完成区间内重排并拼回完整 `slugs` 提交。

---

## 3. 多链门禁与受影响内核调用面

### 3.1 多链门禁 `check_gate_multi`（链外自由 Spec 放行）

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MultiGateRejection {
    PrevNotCompleted {
        chain_id: String,
        prev: String,
        head: String,
        chain: Vec<String>,
    },
    NotHead {
        chain_id: String,
        head: String,
        chain: Vec<String>,
    },
}

pub fn check_gate_multi(
    state: &MultiScheduleState,
    slug: &str,
) -> Result<(), MultiGateRejection>
```

判定规则：
1. 在 `state.open` 中查找将 `slug` 作为**未完成项**包含的活跃链 `chain`（`c.slugs.contains(slug) && !c.done.contains(slug)`，跨链未完成互斥保证至多 1 条）。
2. **未找到（链外自由 Spec）**：直接返回 `Ok(())` 放行，不阻塞其他 worktree 上独立执行的 Spec。
3. **找到所属链 `chain`**：
   - 取 `head = active_head_of(chain)`；无 `head` 或 `slug == head` → `Ok(())`；
   - 若 `slug_index == head_index + 1` 且 `!chain.done.contains(&chain.slugs[head_index])` → `Err(MultiGateRejection::PrevNotCompleted { chain_id, prev, head, chain })`（`code() == "prev_not_completed"`）；
   - 否则 → `Err(MultiGateRejection::NotHead { chain_id, head, chain })`（`code() == "not_head"`）。

### 3.2 内核受影响调用面收口

| 文件 | 变更 |
|---|---|
| `crates/forge-dispatch/src/claim.rs` | `schedule_gate` 改用 `fold_schedules` + `check_gate_multi`；`ScheduleBlockedReceipt` 新增 `pub chain_id: String` |
| `crates/forge-dispatch/src/stop.rs` | `next_chain_head` 改用 `fold_schedules`，按 `open.iter().find(|c| c.done.contains(&binding.slug))` 仅取本链下一链头，不串链 |
| `crates/forge-dispatch/src/progress.rs` | 继续调 `ScheduleLog::mark_node_done(project_key, slug)`（内核按 `slug` 自动路由到所属活跃链，调用方签名零改动） |
| `crates/forge-mcp/src/tools/task_query_tools.rs` | `include_loop_status` 编排链摘要改由 `fold_schedules` 展示全部活跃链（或命中查询 `slug` 所属链） |

---

## 4. 内核多链写径与错误码

### 4.1 新增 typed 错误码（`crates/forge-dispatch/src/errors.rs`）

```rust
#[error("重排清单与当前编排链节点集合不一致")]
ScheduleReorderMismatch,
#[error("容器 `{slug}` 已在活跃执行队列 `{chain_id}` 中，禁止跨队列重复编组")]
ScheduleSlugConflict { slug: String, chain_id: String },
#[error("当前项目存在多条活跃执行队列，请显式指定 chain_id：{active_chains}")]
ScheduleAmbiguous { active_chains: String },
```

`DispatchError::code` 映射：
- `Self::ScheduleReorderMismatch => "ERR_SCHEDULE_REORDER_MISMATCH"`
- `Self::ScheduleSlugConflict { .. } => "ERR_SCHEDULE_SLUG_CONFLICT"`
- `Self::ScheduleAmbiguous { .. } => "ERR_SCHEDULE_AMBIGUOUS"`

### 4.2 目标链解析单源 helper（`resolve_target_chain`）

```rust
fn resolve_target_chain<'a>(
    open: &'a [ActiveSchedule],
    chain_id: Option<&str>,
) -> Result<&'a ActiveSchedule, DispatchError>
```

- `Some(id)`：按 `c.chain_id == id.trim()` 精确匹配，未命中返回 `DispatchError::ScheduleClosed`。
- `None`：
  - `open.is_empty()` → `DispatchError::ScheduleClosed`；
  - `open.len() == 1` → `Ok(&open[0])`（单链省略自动命中）；
  - `open.len() >= 2` → `DispatchError::ScheduleAmbiguous { active_chains }`（列出每条活跃链的 `chain_id` 与当前 `head`）。

### 4.3 `ScheduleLog` 写径事务边界与校验顺序

所有写径均在 `BEGIN IMMEDIATE` 短事务内执行，任一校验失败触发 `ROLLBACK`，`dispatch_events` 零落库：

```mermaid
sequenceDiagram
    participant C as 调用方（UI / MCP）
    participant L as ScheduleLog
    participant DB as SQLite（dispatch_events）

    Note over C,DB: 1. create_chain(project_key, slugs)
    C->>L: create_chain(project_key, slugs)
    L->>L: normalize_chain_slugs → SlugInvalid / EmptyChain
    L->>DB: BEGIN IMMEDIATE + fold_schedules
    alt 任一 slug 已在某活跃链中
        L->>DB: ROLLBACK
        L-->>C: Err(ScheduleSlugConflict)
    else 无冲突
        L->>DB: INSERT schedule.created (entity_id = new_uuid)
        L->>DB: COMMIT
        L-->>C: Ok(ActiveSchedule)
    end

    Note over C,DB: 2. reorder_chain(project_key, chain_id, slugs)
    C->>L: reorder_chain(project_key, chain_id, slugs)
    L->>L: normalize_chain_slugs → SlugInvalid / EmptyChain
    L->>DB: BEGIN IMMEDIATE + fold_schedules
    L->>L: resolve_target_chain → ScheduleClosed / ScheduleAmbiguous
    alt !same_slug_set(&target.slugs, &slugs)
        L->>DB: ROLLBACK
        L-->>C: Err(ScheduleReorderMismatch)
    else 集合严格一致
        L->>DB: INSERT schedule.updated (entity_id = chain_id, order = Some(slugs))
        L->>DB: COMMIT
        L-->>C: Ok(ActiveSchedule)
    end
```

各方法精确签名与语义：
1. **`create_chain(&self, project_key: &str, slugs: &[String]) -> Result<ActiveSchedule, DispatchError>`**：
   - 事务外 `normalize_chain_slugs(slugs)`；事务内校验跨链互斥（任一 slug 在已有 `open` 链中处于未完成态 `c.slugs.contains(slug) && !c.done.contains(slug)` 即返 `ScheduleSlugConflict`）；追加 `ScheduleCreated`（新 `chain_id`）并返回该活跃链。
2. **`update_chain(&self, project_key: &str, chain_id: Option<&str>, update: &ScheduleUpdate) -> Result<ScheduleState, DispatchError>`**：
   - 事务外 `normalize_slug_list(&update.append)` / `normalize_slug_list(&update.remove)`；
   - 事务内 `resolve_target_chain(&multi.open, chain_id)`；
   - 跨链互斥校验：`append` 中任一 slug 若在**其他**活跃链（`c.chain_id != target.chain_id`）中处于未完成态（`!c.done.contains(slug)`），返回 `ScheduleSlugConflict`；
   - 非空校验：`updated_slugs(&target.slugs, &append, &remove).is_empty()` → `EmptyChain`；
   - 追加 `ScheduleUpdated`（`entity_id = Some(target.chain_id)`, `order: None`）；
   - 重读该链：若 `active_head_of` 为 `None`（剩余节点全在 `done` 中），同事务追加 `ScheduleStopped`（`entity_id = Some(target.chain_id)`, `reason = CHAIN_COMPLETED_REASON`, `auto_completed = true`），不影响同项目其他并行活跃链。
3. **`reorder_chain(&self, project_key: &str, chain_id: Option<&str>, slugs: &[String]) -> Result<ActiveSchedule, DispatchError>`**：
   - 事务外 `normalize_chain_slugs(slugs)`；
   - 事务内 `resolve_target_chain` → `same_slug_set(&target.slugs, &slugs)`（失败返 `ScheduleReorderMismatch`）→ 追加 `ScheduleUpdated`（`append: []`, `remove: []`, `order: Some(slugs)`）。
4. **`stop_chain(&self, project_key: &str, chain_id: Option<&str>, reason: &str, auto_completed: bool) -> Result<ClosedSchedule, DispatchError>`**：
   - 事务外校验 `reason.trim().is_empty()` → `ReasonRequired`；
   - 事务内 `resolve_target_chain` → 追加 `ScheduleStopped`（仅关闭目标链）。
5. **`mark_node_done(&self, project_key: &str, slug: &str) -> Result<NodeDoneOutcome, DispatchError>`**：
   - 事务内按 `slug` 在 `multi.open` 中定位其唯一所属活跃链；不存在或已在 `done` 时幂等返回 `applied: false, chain_closed: false`；
   - 追加 `ScheduleNodeDone`（`entity_id = Some(target.chain_id)`）；
   - 若该链 `active_head_of` 为 `None`，同事务追加 `ScheduleStopped`（`reason = CHAIN_COMPLETED_REASON`, `auto_completed = true`）仅关闭该链。

---

## 5. 任务上报 Worktree 与 `StudioReader::project_schedule` 只读投影

### 5.1 领取上报 Worktree 写径

- **`crates/forge-dispatch/src/attempts.rs`**：
  ```rust
  #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
  pub struct AttemptClaimedPayload {
      pub run_id: Option<String>,
      pub task_id: String,
      pub local_id: String,
      pub attempt_seq: u32,
      pub expert: Option<String>,
      #[serde(default, skip_serializing_if = "Option::is_none")]
      pub worktree: Option<String>,
  }
  ```
  - 历史 `attempt.claimed` 事件不含 `worktree` 字段，反序列化默认还原为 `None`，旧事件重放零影响。
- **`crates/forge-dispatch/src/claim.rs`**：
  - `ClaimStepInput<'a>` 新增 `pub worktree: Option<&'a str>`。
  - `record_attempt_in_open_transaction` 将 `input.worktree.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)` 写入 `AttemptClaimedPayload.worktree`。
- **`crates/forge-mcp/src/tools/claim_tools.rs`**：
  - `handle_claim_task` 从 `ctx.resolver.resolve(cwd.as_deref().or(args.project_path.as_deref()))?` 取得 `address.workspace_root`（`PathBuf`），转为 `worktree_str = address.workspace_root.to_string_lossy()` 作为 `ClaimStepInput.worktree: Some(&worktree_str)` 传入。

### 5.2 只读读面 DTO 与 Trait（`crates/forge-dispatch/src/studio_read/`）

在 `types.rs` 定义并从 `studio_read/mod.rs` 根导出（`ScheduleCloseKind` 从 `crate::schedule` 重导出）：

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleNodeView {
    pub slug: String,
    pub title: String,
    pub spec_status: Option<String>,
    pub task_done: u64,
    pub task_total: u64,
    pub done: bool,
    pub is_head: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenScheduleView {
    pub chain_id: String,
    pub created_at: String,
    pub head: Option<String>,
    pub worktree: Option<String>,
    pub worktree_conflict: bool,
    pub nodes: Vec<ScheduleNodeView>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedScheduleSummary {
    pub chain_id: String,
    pub slugs: Vec<String>,
    pub done: Vec<String>,
    pub created_at: String,
    pub stopped_at: String,
    pub reason: Option<String>,
    pub close_kind: ScheduleCloseKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectScheduleView {
    pub open: Vec<OpenScheduleView>,
    pub history: Vec<ClosedScheduleSummary>,
}
```

`StudioReader` trait 默认实现（`crates/forge-dispatch/src/studio_read/mod.rs`）：

```rust
fn project_schedule(&self, _input: &ProjectInput) -> Result<ProjectScheduleView, ReadError> {
    Ok(ProjectScheduleView::default())
}
```

### 5.3 `SqliteStudioReader` 单次只读会话批量查询 SQL（零 N+1）

在 `studio_read/schedule.rs` 的单次 `with_conn` 只读会话内至多执行 4 条常量级查询：

1. **查询 1（`schedule` 流事件）**：复用 `crate::events::SQL_LIST_BY_SCOPE`（`project_key`, `"schedule"`, `None`）：
   ```sql
   SELECT seq, id, project_key, slug, stream, event_type, entity_id, session_id, payload_json, created_at
   FROM dispatch_events
   WHERE project_key = ?1 AND stream = ?2 AND slug IS ?3
   ORDER BY seq ASC
   ```
   - 命中索引：`idx_dispatch_events_scope(project_key, stream, slug, seq)`。
   - 若事件为空，直接返回 `Ok(ProjectScheduleView::default())`。
2. 调用 `fold_schedules(&events)` 得到 `MultiScheduleState { open, history }`；收集全部活跃链的所有去重节点 `all_slugs`。若 `all_slugs` 为空，跳过查询 2–4。
3. **查询 2（批量 Spec 标题与状态）**：
   ```sql
   SELECT slug, title, spec_status
   FROM spec_specs
   WHERE project_key = ?1 AND slug IN (?2, ...)
   ```
   - 命中索引：`uq_spec_specs_project_slug(project_key, slug)`。
4. **查询 3（批量任务进度聚合）**：
   ```sql
   SELECT slug,
          COUNT(*) AS task_total,
          SUM(CASE WHEN task_status = 'completed' THEN 1 ELSE 0 END) AS task_done
   FROM task_tasks
   WHERE project_key = ?1 AND slug IN (?2, ...)
   GROUP BY slug
   ```
   - 命中索引：`idx_task_tasks_container(project_key, slug, task_status)`（覆盖索引）。
5. **查询 4（按活跃 `slug` 倒序早停取最新带非空 `worktree` 的 `attempt.claimed`）**：
   - 追加 v3 部分索引（`crates/forge-dispatch/src/migrations.rs`，`STUDIO_VERSION_CEILING = 3`）：
     ```sql
     CREATE INDEX idx_dispatch_events_attempt_claimed
     ON dispatch_events(project_key, slug, seq DESC)
     WHERE stream = 'attempt' AND event_type = 'attempt.claimed'
     ```
   - 预编译一条语句，在单次只读会话内对活跃队列的去重 `slug` 逐一倒序早停查询（活跃队列 `slug` 数为个位数常量，每次仅命中索引首行即停，避免扫全历史 `attempt` 流回表）：
     ```sql
     SELECT seq, json_extract(payload_json, '$.worktree') AS worktree
     FROM dispatch_events
     WHERE project_key = ?1
       AND slug = ?2
       AND stream = 'attempt'
       AND event_type = 'attempt.claimed'
       AND json_extract(payload_json, '$.worktree') IS NOT NULL
       AND length(trim(json_extract(payload_json, '$.worktree'))) > 0
     ORDER BY seq DESC
     LIMIT 1
     ```
   - 命中索引：`idx_dispatch_events_attempt_claimed`，无全流回表、无 UUID `id` 排序。
   - 存入 `HashMap<String, (i64, String)>`（`slug -> (latest_seq, worktree)`）。

### 5.4 创建/加入弹窗轻量读面：`StudioReader::schedulable_specs`（SQL 侧过滤）

为遵守 `docs/conventions/coding.md#memory-filter`（禁拉全量历史 `completed` Spec 回内存再过滤），在 `StudioReader` 新增轻量只读方法（trait 默认实现返回 `Ok(Vec::new())`）：

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchedulableSpecRow {
    pub slug: String,
    pub title: String,
    pub status: String,
    pub task_done: u64,
    pub task_total: u64,
}

fn schedulable_specs(&self, _input: &ProjectInput) -> Result<Vec<SchedulableSpecRow>, ReadError> {
    Ok(Vec::new())
}
```

- `SqliteStudioReader` 单次只读会话 2 条查询（不拉取 `completed`/`discarded`/`draft` 等历史 Spec，也不计算无关 AC 统计）：
  1. `SELECT slug, title, spec_status FROM spec_specs WHERE project_key = ?1 AND spec_status IN ('in_progress', 'approved') ORDER BY CASE spec_status WHEN 'in_progress' THEN 0 ELSE 1 END, rowid ASC`
  2. 若结果非空，按命中 `slug IN (...)` 查 `task_tasks` 覆盖索引 `idx_task_tasks_container` 聚合 `task_total` / `task_done`。
6. **内存归属与冲突判定**：
   - 对每条活跃链 `chain`：
     - 计算 `head = active_head_of(chain)`；
     - `worktree` 优先取 `head.and_then(|h| wt_map.get(h)).map(|(_, wt)| wt.clone())`；
     - 若为 `None`，回退取 `chain.slugs.iter().filter_map(|s| wt_map.get(s)).max_by_key(|(seq, _)| *seq).map(|(_, wt)| wt.clone())`；
   - 统计所有活跃链非空 `worktree` 出现频次 `counts: HashMap<&str, usize>`；
   - 每条活跃链的 `worktree_conflict = chain.worktree.as_deref().is_some_and(|wt| counts.get(wt).copied().unwrap_or(0) >= 2)`。

---

## 6. `forge-ui` 组合根写径、读面装配与纯函数契约

### 6.1 `ScheduleWrite` 与 `StudioDecisionFaces`（`crates/forge-ui/src/studio_read.rs`）

```rust
pub trait ScheduleWrite: Send + Sync {
    fn create_chain(&self, project_key: &str, slugs: &[String]) -> Result<(), WriteFailure>;
    fn update_chain(
        &self,
        project_key: &str,
        chain_id: &str,
        append: &[String],
        remove: &[String],
    ) -> Result<(), WriteFailure>;
    fn reorder_chain(
        &self,
        project_key: &str,
        chain_id: &str,
        slugs: &[String],
    ) -> Result<(), WriteFailure>;
    fn stop_chain(
        &self,
        project_key: &str,
        chain_id: &str,
        reason: &str,
    ) -> Result<(), WriteFailure>;
}

pub type SharedScheduleWrite = Arc<dyn ScheduleWrite>;
```

- `StudioDecisionFaces` 新增 1 个字段 `schedule_dispatch: Option<DispatchService>`（`decision_faces_at` 中由 `dispatch.clone()` 注入，`degraded_faces` 置 `None`）。
- `impl ScheduleWrite for StudioDecisionFaces` 经私有 `with_schedule_log` 委托 `DispatchService::with_event_log(|conn, clock| ...)` 调用 `ScheduleLog` 四写径（显式传入 `Some(chain_id)`），错误统一映射为 `WriteFailure { code: error.code().to_owned(), detail: error.to_string() }`。

### 6.2 `OverviewReadSource` 与 `overview::build` 注入

- **`crates/forge-ui/src/pages/project/overview_data.rs`**：
  - `pub fn load_schedule(reader: &SharedReader, project_key: &str) -> Result<ProjectScheduleView, LoadFailure>`
  - `OverviewReadSource` 新增默认实现方法：
    ```rust
    fn schedule(&self, _project_key: &str) -> Result<ProjectScheduleView, LoadFailure> {
        Ok(ProjectScheduleView::default())
    }
    ```
  - `KernelOverview` 覆写 `schedule` 委托 `load_schedule(&self.reader, project_key)`。
  - 重导出 `ScheduleWrite`、`SharedScheduleWrite` 及 `forge_dispatch::studio_read::{ClosedScheduleSummary, OpenScheduleView, ProjectScheduleView, ScheduleCloseKind, ScheduleNodeView}`。
- **`crates/forge-ui/src/pages/project/overview.rs`**：
  - `OverviewPage` 新增 `schedule_write: Option<SharedScheduleWrite>`（`overview::build` 注入 `Some(Arc::clone(&faces) as Arc<dyn ScheduleWrite>)`）、`schedule: ProjectScheduleView`、`schedule_failure: Option<LoadFailure>`、`schedule_history_expanded: bool`、`schedule_inflight: bool`、`loaded.schedule: bool`。
  - 挂载期并行调用 `page.reload_schedule(cx)`；画布落位在 `decisions_card` 之后、`spec_card` 之前，保持 `block_index(OverviewBlock::Decisions) == 2` 不变。
  - 创建/加入队列弹窗打开时后台经 `SharedReader::schedulable_specs(&ProjectInput { project_key })`（SQL 侧直接 `WHERE spec_status IN ('in_progress', 'approved')` 过滤，不拉历史已完成 Spec，也不受概览首页 10 条分页截断）获取候选清单，再排除在其他活跃队列中处于**未完成态（`!node.done`）**的 slug（加入队列额外排除当前目标队列已有项）。

### 6.3 `format_schedule_copy_text` 纯函数契约

落位：`crates/forge-ui/src/pages/project/overview_data.rs`。

```rust
#[must_use]
pub fn format_schedule_copy_text(
    project_key: &str,
    project_name: Option<&str>,
    schedule: &OpenScheduleView,
) -> String
```

**典型调用示例**：
- 入参：`project_key = "forge-studio"`, `project_name = Some("Forge Studio")`, `schedule = OpenScheduleView { chain_id: "ch-1", worktree: Some("/repo/wt-ui"), worktree_conflict: false, head: Some("spec-b"), nodes: [spec-a(done, 4/4), spec-b(head, in_progress, 1/3), spec-c(approved, 0/2)], ... }`
- 返回（结构化 Markdown）：
  ```markdown
  # 执行队列（Forge Studio）

  - 项目：`forge-studio`
  - 队列 ID：`ch-1`
  - Worktree：`/repo/wt-ui`
  - 进度：1/3 已完成
  - 当前执行：`spec-b`（`.forge/specs/spec-b/spec.md`）

  ## 规格顺序

  1. [已完成] `spec-a` — 队列地基 · 已完成 · 任务 4/4 · `.forge/specs/spec-a/spec.md`
  2. [当前执行] `spec-b` — 概览页队列 · 进行中 · 任务 1/3 · `.forge/specs/spec-b/spec.md`
  3. [排队中] `spec-c` — 历史区优化 · 已批准 · 任务 0/2 · `.forge/specs/spec-c/spec.md`

  ## 执行指引

  请按上述顺序在目标 Worktree 推进当前执行规格 `spec-b`（先读取 `.forge/specs/spec-b/spec.md`）；完成后队列门禁将自动放行下一项。
  ```
- 若 `schedule.worktree` 为 `None`，该行展示 `- Worktree：待执行（尚未绑定，首次领取任务后自动归属）`；若 `schedule.worktree_conflict` 为 `true`，在路径后追加 `（提示：同 Worktree 存在其他并行队列）`。

---

## 7. 跨 Spec 冲突核对与取舍记录

- **跨 Spec 冲突核对**：全项目其余 12 个 Spec 均为 `completed`，无其他进行中、待验收或已批准未开工的 Spec，无跨 Spec 规则冲突。
- **取舍记录**：
  1. **Worktree 从 `attempt.claimed` 投影 vs 创建队列时绑定 Worktree**：Studio 不内置执行器，由开发者把队列转发给任意 Worktree 的 Agent 执行，从 `claim_task` 自动上报的 `workspace_root` 投影归属既零手动维护成本，又能真实反映当前执行现场；同 Worktree 冲突做琥珀提醒而非硬拒绝，避免误伤故意复用工作区的场景。
  2. **`resolve_target_chain(open, Option<&str>)` 单源收口**：UI 始终传 `Some(chain_id)`，MCP 工具透传可选 `chain_id`（单链可省、多链报 `ERR_SCHEDULE_AMBIGUOUS`），两方共用同一解析与错误语义。
  3. **查询 4 用 `GROUP BY slug` + `MAX(seq)`**：直接命中 `idx_dispatch_events_scope`，零 N+1、零 schema 迁移，且避免拉取全量 `attempt` 历史到内存。
