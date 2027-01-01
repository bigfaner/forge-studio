# Studio 读面补齐 · 架构设计

> 档位：internal-api / ui / chore。聚合落 forge-dispatch、`list_projects` 落 forge-project、forge-spec 新增项目级流转读面——沿评审裁决。签名均为**建议签名，实现以本地源码为准**。

## 1. 模块与文件落位

| 文件（新增） | crate | 职责 |
|---|---|---|
| `src/pending.rs` | forge-dispatch | `pending_decisions` / `pending_decision_counts` 四行聚合（§6） |
| `src/timeline.rs` | forge-dispatch | `list_timeline`（三源 UNION）与 `list_audit`（范围限定）读面（§6） |
| `src/projects.rs` | forge-project | `list_projects` 读 `projects` 表 + 三类计数装配 |
| `src/repos.rs`（forge-spec 扩） | forge-spec | 项目级流转与待验收状态的只读查询（前置读面，§2） |

改动面：`forge-dispatch/src/lib.rs` / `forge-project/src/lib.rs` re-export；`forge-ui` 三处消费点切换（G4）；`lints/src/lib.rs` 边表登记。

### Cargo 与 `internal_allowed()` 需登记的边

- `internal_allowed()`：
  - `forge-ui` 允许清单追加 `"forge-dispatch"`（读面直调）、`"forge-project"`、`"forge-spec"`（待验收状态读）、`"forge-task"`（工人计数，若经 forge-project 注入则可免，见 §5）；
  - `forge-project` 不新增对 forge-task 的边（已裁决）：运行中工人计数经 `worker_counts` 闭包注入，forge-ui 侧接 forge-task `task_stats`。
- 沿用既有边：forge-dispatch → forge-task / forge-spec / forge-infra / forge-db 已登记。
- `external_exclusive()`：`rusqlite` 归属集合已含 forge-dispatch / forge-spec / forge-task；若 bug-ledger 已登记 forge-project 则不必重复。

```mermaid
flowchart LR
    ui[forge-ui] -.-> disp[forge-dispatch]
    ui -.-> proj[forge-project]
    ui -.-> spec[forge-spec]
    disp --> task[forge-task]
    disp --> spec
    proj --> db[forge-db]
    disp --> db
    task --> db
```

## 2. forge-spec 前置读面（最小签名）

现有只有按 spec 查询的 `spec_transitions` 尾（`repos.rs:508`，`entity_kind='spec' AND entity_id=?`）。新增两条项目级只读查询，落 `crates/forge-spec/src/repos.rs`（SQL 单源常量，供 `EXPLAIN QUERY PLAN` 断言复用）：

```rust
// 项目级流转（timeline 数据源）：JOIN 三实体表取标题与归属
pub struct ProjectTransitionRow {
    pub id: String, pub entity_kind: String,      // spec | milestone | roadmap（goal 不入流转表口径见 repos 现状）
    pub entity_id: String, pub title: String,
    pub from_status: Option<String>, pub to_status: String,
    pub actor: String, pub created_at: String,
}
pub fn list_project_transitions(conn: &Connection, project_key: &str) -> Result<Vec<ProjectTransitionRow>, rusqlite::Error>;
// 待验收现值（pending_decisions 第三行数据源）：三实体 status='awaiting_acceptance'
pub struct AwaitingItem { pub kind: &'static str /*spec|milestone|roadmap*/, pub id: String, pub title: String, pub created_at: String }
pub fn list_awaiting_acceptance(conn: &Connection, project_key: &str) -> Result<Vec<AwaitingItem>, rusqlite::Error>;
```

- 走既有 `idx_spec_trans_entity` / `idx_task…` 之外：spec 侧命中 `spec_specs(project_key)` 主归属列与三实体表的状态列；EQP 断言在集成测逐条核对（无 `SCAN TABLE`）。
- 最小必要：只加这两条查询，不动状态机与写径。

## 3. 迁移条目（本 spec 自身）

- **硬前置**：bug-ledger 的 project 域 v1–v2 迁移（`projects` 表在场是 `list_projects` 的前提）——两 spec 的实施顺序约束。
- **新增迁移**（为 `(created_at, id)` 排序锚索引）：
  - dispatch 域 v2（本仓自持域）：`CREATE INDEX idx_dispatch_events_timeline ON dispatch_events(project_key, created_at, id)`；`DISPATCH_VERSION_CEILING` 1→2，指纹常量照 forge-task 范式钉进测试。consume：`list_timeline` 的 dispatch 分支与 `pending_decision_counts`。
  - **task_records 不加版本**：`task_records` 归 dsh 正本 task-loop 域（v1–v4，真机共库只读锚钉死 1..4，不可擅自加 v5——会破坏共库指纹一致性）。audit 的 task_records 分支排序锚决策点：`ORDER BY created_at DESC, id DESC` 配 JOIN `task_tasks`（`idx_task_tasks_container`）过滤 project_key，已裁决：task_records 分支允许顺序扫描，无 SCAN 断言只覆盖 dispatch_events 来源，不加 task-loop v5（见文末「裁决结果」）。
- `list_projects` 无新表：读既有 `projects` 表。

## 4. 数据流与签名（建议签名，实现以本地源码为准）

```rust
// forge-dispatch/src/pending.rs
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PendingKind { InputUndelivered, AwaitingAnswer, AwaitingAcceptance, BlockedFailed }
pub struct PendingDecision {
    pub kind: PendingKind,
    pub key: String,               // 标识：任务键 / 实体 id
    pub title: String,
    pub phase: &'static str,       // 阶段词（如 dispatch / acceptance / blocked）
    pub ref_paths: Vec<String>,    // 参考文件路径（卷宗 / spec 文档）
    pub actions: Vec<&'static str>,// 可用动作词表
}
pub fn pending_decisions(conn: &Connection, spec_faces: &SpecReadFaces, project_key: &str)
    -> Result<Vec<PendingDecision>, DispatchError>;
pub fn pending_decision_counts(conn: &Connection, spec_faces: &SpecReadFaces, project_keys: &[&str])
    -> Result<Vec<(String, u64)>, DispatchError>;   // 聚合的计数投影：壳徽标（全项目求和）与概览 KPI
```

`SpecReadFaces` 为 forge-spec 两条前置查询的薄装配（§2）；以结构体注入而非 crate 直连调用点，保持 forge-dispatch 的依赖面不变（forge-spec 边已登记）。

```rust
// forge-dispatch/src/timeline.rs
pub struct TimelineFilter { pub streams: Vec<TimelineStream>, pub kinds: Vec<String> }  // 空集 = 全部
pub enum TimelineStream { Dispatch /*六流*/, TaskRecord, SpecTransition }
pub struct TimelineRow {
    pub created_at: String, pub id: String,
    pub source: TimelineStream, pub stream_label: String,   // run/attempt/triage/schedule/progress/escalation | task-record | spec
    pub kind: String,        // event_type / verb / from→to
    pub title: String, pub ref_path: Option<String>,
}
pub fn list_timeline(conn: &Connection, spec_faces: &SpecReadFaces, project_key: &str,
    filter: &TimelineFilter, offset: u64, limit: u64) -> Result<TimelinePage, DispatchError>;
pub struct TimelinePage { pub rows: Vec<TimelineRow>, pub total: u64 }
pub fn list_audit(conn: &Connection, project_key: &str, offset: u64, limit: u64)
    -> Result<AuditPage, DispatchError>;
```

```rust
// forge-project/src/projects.rs
pub struct ProjectCard {
    pub project_key: String,
    pub title: String,                    // projects.title → 名称
    // 无描述字段（已裁决：project 域 v1–v2 的 projects 表无描述列，不提供）
    pub work_dir: String,                 // forge_dir（主检出）
    pub pending_decisions: u64,
    pub open_bugs: u64,
    pub running_workers: u64,
    pub open_bugs_source: CountsSource,   // BugKernel | Unavailable（bug 内核未落地时计数 0 并标注）
}
pub enum CountsSource { BugKernel, Unavailable }
pub fn list_projects(conn: &SharedConn, worker_counts: &dyn Fn(&str) -> u64) -> Result<Vec<ProjectCard>, ProjectError>;
```

**dsh 语义与本仓超集的边界落点**：

- `pending_decisions(project_key)` 单项目入口与 dsh 四行集合语义一致；`pending_decision_counts` 批量投影为本仓超集（供壳徽标求和），不进工具面。
- `list_timeline` 的 `spec_faces` 注入是本仓组合形态（dsh 无对应读面）；`TimelinePage.total` 为本仓超集。

## 5. 计数装配

- **待裁决**：`pending_decision_counts` 逐项目求和；forge-ui 徽标对各项目结果求和。
- **开放 Bug**：bug 内核落地前 `open_bugs = 0` 且 `open_bugs_source = Unavailable`（AC 明示）；落地后走 `BugService::bug_stats`（同 crate，`bug_status='open'` 计数）。
- **运行中工人**：`worker_counts` 闭包注入，默认实现调 forge-task `task_stats`（`in_progress` 计数）。注入缝使 forge-project→forge-task 边成为可选项——若走闭包则该边不登记，见 §9 矛盾 5 的两个候选解。

## 6. 聚合实现

### pending_decisions 四行集合（来源表与判定条件）

| 行 | 来源表 | 判定条件 |
|---|---|---|
| 输入未送达 | `dispatch_events`（attempt 流） | 同 `entity_id`（attempt_id）折叠最新 = `attempt.claimed` 且无 `attempt.worker_started` / `worker_stopped` / `settled` / `released` 后继（复用 `attempts.rs` 折叠） |
| 等待回答（工人提问） | `dispatch_events`（escalation 流） | 同 `entity_id` 最新为 `escalation.opened` 未解除且 kind ∈ ask-user 族（对应 progress `blocked/ask-user`；复用 `escalations.rs` 折叠 + `escalation_resolved` 解除谓词） |
| 等待验收 | `spec_specs` / `spec_milestones` / `spec_roadmaps`（经 §2 `list_awaiting_acceptance`） | `status = 'awaiting_acceptance'`（规格 awaiting_acceptance、里程碑与路线图待验收） |
| 受阻 · 失败 | `task_tasks` + `dispatch_events`（escalation / triage 流） | 任务 `task_status='blocked'`（命中 `idx_task_tasks_container`）；效果失败三次重试用尽 = `escalation.opened` kind=`triage_over_limit` 未解除（真实重试路径造数，禁手工置计数） |

每项带类型 / 标识 / 标题 / 阶段词 / 参考文件路径 / 可用动作；标题与路径从各源行（task 标题、escalation detail、spec 标题）投影。

### list_timeline 三源 UNION

- SQL 形态：三段 `SELECT … UNION ALL` 外层 `ORDER BY created_at DESC, id DESC LIMIT ? OFFSET ?`：
  1. `dispatch_events`：`WHERE project_key = ?1`（命中 `idx_dispatch_events_timeline`；streams 过滤含六流词表）——stream 与 kind 标签取 `stream` / `event_type` 列；
  2. `task_records`：`JOIN task_tasks t ON t.id = r.task_id WHERE t.project_key = ?1`（命中 `idx_task_tasks_container`）——kind = `verb`（from→to 拼接）；
  3. 规格流转：§2 `list_project_transitions` 结果作为第三段（进程内 UNION——读面已返回行集，避免跨域 SQL 拼接）。
- 分页由内核承担：`total` = 全行集过滤后总数；offset / limit 同 bug-ledger `page_window` 口径（超界 = 空页）。

### list_audit 范围限定

- 只追加审计流水，范围限**任务与调度事件**：`task_records` 全量（actor 三值 `plugin-tool` / `ui` / `core` 均入面）+ `dispatch_events` 的 `stream IN ('attempt', 'schedule')`；规格域流转不入审计面（UNION 第三段直接缺席）。
- 实现点：SQL 常量单源在 `timeline.rs`，`stream` 白名单为编译期常量；排序 `(created_at DESC, id DESC)` 同 timeline。
- EXPLAIN QUERY PLAN 集成测逐条断言：对 dispatch_events 来源含 `idx_dispatch_events_timeline` 且无 `SCAN TABLE dispatch_events`；task_records 来源按排序锚倒序 + LIMIT 顺序读、允许 `SCAN TABLE task_records`，断言两来源合并排序正确（已裁决）。

## 7. 接入切换（G4）

- forge-ui 壳徽标、项目切换弹层、概览「时间线 / 审计」分段改走正式读面；`cargo check -p forge-ui` 通过。
- `internal_allowed()` 登记新增边后 lint 全绿；grep 无过渡口径残留（`project.runtime_dir` 枚举 / 分项求和 / 空态过渡代码删除）。
- 走查场景与 studio-shell-common、studio-project-list-overview 区块清单一致（ui AC）。

## 8. 开工前置与风险

- **前置**：bug-ledger project 域迁移（硬前置）；forge-spec §2 两条前置读面同 spec 内先行切片。
- **风险**：
  1. task_records 排序锚（§3 / §9 矛盾 4）——EQP 实测裁决，可能牵动 dsh 共库；
  2. `pending_decisions` 的「输入未送达 / 工人提问」判定完全依赖 dispatch 事件折叠语义，须复用既有折叠函数避免第二套口径漂移；
  3. timeline 三源 id 词表不同（uuid vs 事件 id vs 迁移 id），`id` 仅作同秒 tiebreaker，不做跨源唯一性假设；
  4. forge-ui 直调领域内核是本仓首次 UI→内核消费，边登记先行（architecture.md「新增 crate 先登记再写代码」同理适用新边）。

## 9. Goal ↔ AC 落点表

| Goal | AC 组 | 落点 | 测试 |
|---|---|---|---|
| G1 待裁决聚合 | pending_decisions / counts / 三次重试造数 | `pending.rs` 四行判定（§6） | internal-api，逐 AC 见 test-strategy §1 |
| G2 已登记项目 | list_projects + 三类计数 | `projects.rs` + `BugService::bug_stats` / `task_stats` 注入 | internal-api |
| G3 时间线与审计 | list_timeline / list_audit / EQP | `timeline.rs` 三源 UNION + 范围限定 + §3 迁移 | internal-api + 集成 |
| G3 | 前置读面 list_project_transitions / list_awaiting_acceptance | §2 最小签名（forge-spec） | internal-api，集成 |
| G3 | 前置读面 list_project_transitions / list_awaiting_acceptance | §2 最小签名（forge-spec） | internal-api，集成 |
| G4 接入切换 | forge-ui 切换 / 边登记 / 走查 | forge-ui 三处消费点 + `lints` | chore + ui |

## 10. 发现的 spec 自相矛盾（汇总见最终回复）

3. **projects 表无描述列**：`list_projects` AC 要求返回「描述」，但原样携带的 project 域 v1–v2 `projects` 表只有 `title` / `forge_dir` 等，无描述列且迁移不可改。候选：恒空串（本设计）、复用 title、或经 forge_dirs 补充——须裁决。
4. **audit 无 SCAN TABLE 与 task-loop 域冻结冲突**：`task_records` 无 `project_key` 列且归 dsh 正本 task-loop 域（真机指纹钉死 v1–v4）；加排序索引须 task-loop v5 并同步 dsh，与「原样携带 / 不动 dsh 域」的既有裁决相抵。
5. **forge-project 依赖清单不一致**：read-faces 落位表要求「运行中工人计数调 forge-task `task_stats`」，将引入 forge-project→forge-task 边；bug-ledger spec 落位节写「依赖 forge-db / forge-infra」。候选：登记新边，或以 `worker_counts` 闭包注入规避（本设计取注入缝，边为可选项）。


**裁决结果（主会话，用户已定）**：③ `list_projects` 不提供描述（spec 已改）。④ `list_audit` 的无 SCAN 断言限缩到 dispatch_events 来源；task_records 按排序锚倒序 + LIMIT、允许顺序扫描，不加 task-loop v5（spec 已改）。⑤ 运行中工人计数经 `worker_counts` 闭包注入，forge-project 不新增对 forge-task 的边（spec 已改）。另：forge-spec 项目级流转读面已作为本 spec G3 的 AC 立项（`list_project_transitions` / `list_awaiting_acceptance`）。

## 11. G5 页面聚合读模型（按 ADR 2026-12-19 裁决补写）

落位：`crates/forge-dispatch/src/studio_read/`（模块目录：`mod.rs` + 每读模型一文件）。签名均为建议签名，实现以本地源码为准。

### 11.1 门面 trait `StudioReader`

与 api-usage §1–§5 一一对应，一个方法一个读模型：

```rust
pub trait StudioReader {
    fn shell_status(&self, input: &ShellStatusInput) -> Result<ShellStatus, ReadError>;             // §1.1
    fn overview_summary(&self, input: &OverviewInput) -> Result<OverviewSummary, ReadError>;        // §2.1
    fn spec_cards(&self, input: &SpecCardsInput) -> Result<SpecCardPage, ReadError>;                // §2.7
    fn project_tree(&self, input: &ProjectTreeInput) -> Result<ProjectTree, ReadError>;             // §3.1
    fn roadmap_xray(&self, input: &RoadmapXrayInput) -> Result<RoadmapXray, ReadError>;             // §4.1
    fn milestone_view(&self, input: &MilestoneViewInput) -> Result<MilestoneView, ReadError>;       // §4.2
    fn spec_detail_card(&self, input: &SpecDetailInput) -> Result<SpecDetailCard, ReadError>;       // §5.1
    fn active_workers(&self, input: &ProjectInput) -> Result<Vec<WorkerCard>, ReadError>;               // §2.3
    fn worker_detail(&self, input: &WorkerDetailInput) -> Result<WorkerDetail, ReadError>;          // §2.4
    fn list_attempts(&self, input: &AttemptPageInput) -> Result<AttemptPage, ReadError>;              // §2.5
}
// Input 均为 typed 结构体：project_key / roadmap_slug / milestone_id / slug / (milestone 过滤, offset, limit)；
// 未知字段（serde deny_unknown_fields）与非合法枚举值 → typed 错误码，不回退全量。
// Output 结构体逐字段 = api-usage §1–§5 各表/代码块的返回字段，不再重复罗列。
```

- 不进本 trait 的面：`list_projects`（forge-project 内核，§1.2）、`pending_decisions / list_timeline / list_audit`（§4 已有函数，独立签名）与 bug 面（`bug_stats / list_bugs / get_bug`，按 ADR 直接用 forge-project 内核 API，见 11.4）；spec G5 列出的十个读模型全部在本 trait 内（含 11.5 折叠投影的三个，折叠口径复用 attempts.rs / linkage，禁第二套口径）。
- **注入**：forge-ui 各页面持有 `Arc<dyn StudioReader>`，经构造参数传入；生产组合根为 `SqliteStudioReader::new(ReadPool::open(db_path, 4))`。**连接模型为只读连接池而非单连接加锁**：池是热连接空闲表 `Mutex<Vec<Connection>>`（`Connection: Send + !Sync`，以移动所有权交接，任一时刻只被一个阻塞线程持有）；每次读模型调用在 `spawn_blocking` 线程上 pop 一条热连接 → 读 → push 回，空闲表为空且未达上限才 `forge_db::open_readonly` 新开（WAL 下读写不互斥），已达上限（4）则等待归还、不新开。复用保留预处理语句缓存，免去每次打开文件与 PRAGMA 往返。**归还前提**：读以单语句 autocommit 或显式事务收口，绝不把连接留在读事务中途归还（WAL 读锁随事务结束释放，持锁归还会拖住 checkpoint）。连接不跨 `.await`（AGENTS.md 锁边界）。禁止 `Arc<Mutex<Connection>>` 单连接形态——概览 6+ 区块并发读会在同一把锁上排队，与拆分前无本质区别；写径不经该池。池上限 4 为初始值，按 scale 夹具实测调整。
- **测试组合根**：`CountingReader<Arc<dyn StudioReader>>` 装饰器——透传调用、按方法名计数，测试断言 `reader.calls("spec_detail_card") == 1`；只存在于测试 crate，不进正式路径、无任何运行时开关（ADR 决策 4 的机械化手段）。

### 11.2 一次调用实现（常量条数查询 + 内存组装，条数与行数无关，禁止逐行子查询）

| 读模型 | SQL 形态 | 要点 |
|---|---|---|
| `shell_status` | pending 列**复用 `pending_decision_counts`**（§4，四行集合口径，保证与徽标 / 待裁决区同值）；workers 列：`dispatch_events` attempt 流折叠（同 `active_workers`）按 project_key 分组；`open_bugs` 走 `bug_stats`（内核）；`max_slots` 走配置常量；总查询数常量（≤ 4），与项目数无关 | 徽标求和与每行计数来自同一行集，请求数 1 |
| `overview_summary` | `pending_decisions` 列复用 `pending_decision_counts`（与待裁决区同值）；`awaiting_acceptance_specs`：`spec_specs` 状态计数 `GROUP BY spec_status`；`running_workers` 同 `active_workers` 折叠；`ac_met/ac_total` 见下 AC 投影查询；`open_bugs` 走 `bug_stats`（内核）；总查询数常量（≤ 5） | KPI 五格一次装配 |
| `spec_cards` | 1 条：`spec_specs s LEFT JOIN task_tasks t ON t.slug = s.slug AND t.project_key = s.project_key`（命中 `idx_task_tasks_container`），`GROUP BY s.id` 聚合 `tasks_total / tasks_done`；`milestone_id` 过滤可选；`roadmap_slug / milestone_title` 经 JOIN `spec_milestones m / spec_roadmaps r`；debt 与 AC 计数并入同一 GROUP BY（见下） | 分页外层 `LIMIT ? OFFSET ?`，`total` 单独一条 `COUNT`（仍与行数无关） |
| `project_tree` | 一次拉全树：① `spec_roadmaps + spec_milestones`（按 project_key）② `spec_specs (id, slug, title, status, milestone_id)` ③ 任务/AC 聚合行（同 spec_cards 的 JOIN·GROUP BY，不带分页）——共 ≤3 条，内存按 `roadmap → milestones → specs` 组树；`standalone_specs` = `milestone_id IS NULL` | 折叠与「每批 5 个」归 UI state，读模型只出全量树与固定排序 |
| `roadmap_xray` | ① roadmap 行 + product AC（`spec_goals/spec_acs` 按 roadmap 归属的 Spec 聚合，roadmap 直挂 Goal 读 `roadmaps` 自身 Goal 源）② 里程碑行 + 模块 AC ③ 该 roadmap 下全部 spec 行（含 AC 聚合）④ `task_tasks` 全容器行（slug 前缀归属，`GROUP BY slug` 拼接 ac_ids）⑤ `history` = `spec_transitions`（`entity_id` IN 该 roadmap 实体集，`idx_spec_trans_entity`）——≤5 条常量，与行数无关；模块 AC 字段不可得时 `module_acs` 置空走 UI 降级 | 连线边由 UI 从同一返回体组装 |
| `milestone_view` | 同 xray 收窄到单里程碑：milestone 行 + product/module AC + `spec_specs (milestone_id=?)` + 各 Spec 进度聚合 + `task_tasks` 容器行 + 首页 `BugCard`（`bug_stats`/按 spec slug 集过滤取首页）+ history——共 ≤3 条 | 弹窗字段全部来自返回体，不补读 |
| `spec_detail_card` | ① spec 头（含 `tiers_json`、milestone/roadmap 归属 JOIN）② `spec_goals → spec_acs` 一次拉齐（两个索引序查询或 JOIN）③ `task_tasks (slug=?)` 全容器行 + `task_edges`（deps）④ `task_settlements` 每任务最新一条（见下取法）⑤ 首页 `BugCard` + `spec_transitions (entity_id, entity_kind='spec')` + `task_checkpoints (slug=?)` 指标 + docs（`spec_docs`）——共 ≤5 条常量级查询，内存装配 goals/AC 证据/DAG | `query_task` 只在点开时（内核 API），装配期零调用 |
| `active_workers` | attempt 流最新事件折叠：`dispatch_events WHERE project_key = ? AND stream = 'attempt'` 按 `entity_id` 取最新事件（`ORDER BY created_at DESC, id DESC`，走 `idx_dispatch_events_timeline`），内存折叠为 `WorkerCard`（谓词复用 attempts.rs） | 1–2 条常量；折叠口径单源 |
| `worker_detail` | 单 session 的 attempt 事件全量（`WHERE session_id = ?`）+ 任务卡 JOIN，内存折叠为 kv + 事件流 | 仅选中工人时调用；1–2 条 |
| `list_attempts` | attempt 流按 `entity_id` 折叠为 `AttemptRow`（attempt_id = entity_id，status / result 由最新事件类型映射），外层 `LIMIT ? OFFSET ?` + `COUNT` | 不加表不加迁移（11.5.2）；2 条 |

**AC 投影聚合**：`spec_acs.criterion` 与任务侧 `ac_json`（任务定义侧 AC 承担面）按原文精确对齐（`normalize_criterion` 同口径）；达标 = 该 AC 命中的全部任务中，每任务最新 settlement 的 `ac_results_json` 对应项 met 且任务非 blocked。`overview_summary` / `spec_cards` 的 `ac_met/ac_total` 与 `spec_detail_card` 用同一套聚合函数（`studio_read/ac_projection.rs` 单源），避免三处口径漂移。

**每任务最新 settlement 取法**（`task_settlements` 按 `task_id` 取 `seq` 最大，`uq_task_settle_seq` 保证唯一）：

```sql
SELECT s.* FROM task_settlements s
JOIN task_tasks t ON t.id = s.task_id AND t.slug = ?1
JOIN (SELECT task_id, MAX(seq) AS seq FROM task_settlements GROUP BY task_id) m
  ON m.task_id = s.task_id AND m.seq = s.seq
```

（MAX 子查询走 `uq_task_settle_seq(task_id, seq)` 索引；禁逐行相关子查询循环。commit / gate / artifacts 从 `commit_hash / evidence_json` 投影进 `AcTaskRef`。）

### 11.3 缓存与失效

- **页面实体缓存**：`HashMap<ReadKey, Cached<T>>`，`ReadKey = (ReadKind, key)`（如 `(SpecDetailCard, slug)`、`(RoadmapXray, roadmap_slug)`、`(ProjectTree, project_key)`、`(BugCard, bug_id)`）；`Cached` 存读模型返回体与失效代际号。归 forge-ui 页面实体，不进读模型层。
- **写径回调 → `invalidate(kind, key)` 接线点**：

| 写径（成功后） | 失效 key |
|---|---|
| `transition_spec / update_spec / replace_spec_goals` / 规格验收类流转 | `(SpecDetailCard, slug)`、`(SpecCards, project_key)`、`(ProjectTree, project_key)`、`(ShellStatus,)`（全局） |
| `submit`（结算）/ `review_task_ac` / 任务流转 / add·batch | 同上 + `(RoadmapXray, roadmap_slug)`、`(MilestoneView, milestone_id)`、`(OverviewSummary, project_key)` |
| spec / milestone / roadmap 流转（transition_*） | `(ProjectTree, project_key)`、`(RoadmapXray, slug)`、`(MilestoneView, id)`、`(ShellStatus,)` |
| bug 登记 / 状态变更（bug 内核写径） | `(BugStats, project_key)`、`(BugCard, bug_id)`、`(OverviewSummary, project_key)` |
| task-loop / 工人会话推进（dispatch 事件落库） | `(ActiveWorkers, project_key)`、`(OverviewSummary, project_key)`、`(ShellStatus,)` |

- 失效回调由各领域写门面在成功后发出（页面对已打开区块注册回调；跨页区块由 forge-ui 的 store 层统一登记），收到即删缓存项并 `cx.notify()` 触发后台 Task 重读该区块；失效粒度到 key，不整页、不每帧。
- **明确不做轮询**；无定时器、无每帧读盘（ADR 决策 3）。
- **去抖与渲染合并是两件事**：GPUI 只在 `cx.notify()` 或用户输入时画帧，同帧多次 notify 由 GPUI 自行合并为一次重绘，页面不做帧内合并；下条 300 ms 去抖针对的是跨帧的**重读风暴**（数据库成本），与渲染无关。一次 notify 重建整页视图树，无局部重绘——重绘范围靠 notify 稀（未变不 notify）与每帧便宜（列窗口、虚拟列表）控制，见 shell-common ui-usage §0.D「重绘粒度」。
- **失效携带来源**：`invalidate(kind, key, source)`，`source ∈ {User, Loop}`——用户在本应用发起的写径（流转 / 验收 / 登记等）为 `User`，task-loop 与工人会话推进的写径为 `Loop`。**`User` 源跳过去抖立即重读**：循环运行期每秒 5–20 次 `Loop` 写径若把用户刚点的「流转」卷进同一去抖窗口，感知为「点了没反应」。
- **失效合并**：store 层对同一 key 的 `Loop` 源失效在 300 ms 窗口内或重读在途时合并为一次重读（去抖）；`ShellStatus` 按项目粒度拆 key（`ShellStatus(project_key)`），不全量失效；一帧内多写径触发的 notify 合并为一次重读。
- **缓存上限**：页面实体缓存按 kind 设容量 LRU——`SpecDetailCard` ≤ 16、`BugCard` ≤ 64、文档内容与已解码图片 ≤ 32（按路径），超出逐出；项目切换整体清空。

### 11.4 依赖与 lint

- 新增边：`forge-ui → forge-dispatch`（studio_read）已登记（§1）；`forge-ui → forge-project` 已登记（bug 面直调）。**无需新边**——`studio_read` 落 forge-dispatch，复用既有 forge-dispatch → forge-task / forge-spec 边。
- **bug 面判断（与 ADR 一致）**：`bug_stats / list_bugs / get_bug` 作为 forge-project 内核全能力 API 被 UI 面直接用（分布图 `bug_stats` 一次聚合、全表 `list_bugs` 分页、详情 `get_bug` 点开才调、结果缓存同 bug 不重拉），**不另包读模型**——ADR 决策 1 明文「bug 内核 API 不变」，且 api-usage §6 已按此成文；为它们再包一层 trait 反而与「内核不做裁剪」重复。计数装饰器如需覆盖 bug 面断言，用同一 `CountingReader` 的 bug 分区扩展（测试 crate 内），不动正式路径。
- **计数分区（供 test §8.1 断言）**：`CountingReader` 分四个分区各自计数——① trait 面（十个读模型方法名）② 聚合面（`pending_decisions / list_timeline / list_audit`，包装同 trait 风格的独立装饰器）③ bug 面（`bug_stats / list_bugs / get_bug`，forge-project 内核调用计数）④ 右栏内核面（`forge_dirs::resolve` + 四个 `views`，构造注入的目录/视图读取器计数）。api-usage §8 的「≤ 11」拆为 trait 面 ≤ 5、聚合面 1、bug 面 1、右栏面 ≤ 4，分别断言；全部只在测试 crate。

### 11.5 未决与风险

1. **`active_workers` 来源表**：worker 运行态在 `dispatch_events` 是流式折叠（attempt 流 `worker_started/worker_stopped` + session 链接），无现成「工人快照表」。签名定为 `active_workers(project_key) -> Vec<WorkerCard>`；实现 = attempt 流最新事件折叠（复用 `linkage/attempts` 折叠语义，禁第二套口径），常量级查询 1–2 条。折叠谓词须在实现切片中与 `attempts.rs` 单源核对。
2. **`list_attempts` 来源**：**`dispatch_attempts` 表不存在**（dispatch 域 v1 仅 `dispatch_events` 单表，见 `migrations.rs`）。`AttemptRow` 各字段从 attempt 流折叠投影（attempt_id = `entity_id`、status/result 由最新事件类型映射），不加新表、不加迁移；若折叠投影证明字段不足，升主会话裁决（属新表/新迁移决策，不在本节自行扩）。
3. **真实规模夹具造数成本**：≥1000 任务 / ≥400 缺陷 / ≥50 Spec / ≥7 Roadmap 需程序化造数器（`batch_add_tasks` + 循环 settlement/transition），禁手工置数；夹具构建进测试 crate，预估为一次性投入，属 G5 验收前置。
4. `spec_detail_card` / `roadmap_xray` 的查询数为常量级 5 条（超出本节标题的 1–3 条口径）：换页全树模型的必要代价，仍满足「与行数无关」；EQP 断言按各源表逐条核对（无 `SCAN TABLE` 于 spec_specs / task_tasks / task_settlements）。

### 11.6 Goal ↔ AC 落点

| G5 AC | 落点 |
|---|---|
| 门面 trait 与注入缝（计数装饰器可替换） | §11.1 |
| 各读模型一次调用装配（请求数与行数无关） | §11.2 |
| 缓存 + 写径精确失效 + notify 重读、无轮询 | §11.3 |
| 依赖边与 bug 面内核直用一致性 | §11.4 |
| 真实规模夹具与调用次数断言 | §11.2（EQP）+ §11.5.3 + api-usage §8 |
