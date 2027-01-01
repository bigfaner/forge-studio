# Bug 台账内核 · 架构设计

> 档位：internal-api / function / chore。落位与迁移方案沿评审裁决：新 crate `forge-project`，原样携带 dsh project 域 v1–v2 迁移。签名均为**建议签名，实现以本地源码为准**。

## 1. 模块与文件落位

新 crate `crates/forge-project/`：

| 文件 | 职责 |
|---|---|
| `src/lib.rs` | crate 门面：re-export `BugService`、错误、读面类型 |
| `src/errors.rs` | `ProjectError` + typed 错误码（`ERR_BUG_*` / `ERR_DB_OPEN_*` / `ERR_DB_BUSY`），风格照 `forge-task/errors.rs` |
| `src/migrations.rs` | project 域迁移语句正本（v1–v2 逐字承袭 dsh）与域锚常量，见 §2 |
| `src/repos.rs` | `BugRow` / `BugRevisionRow` / `ProjectRow` 行结构；`BugRepo`（insert / get / update_if_open / list_by_project / list_revisions / insert_revision）；projects 表只读仓储 |
| `src/recurrence.rs` | 复发链纯函数（§4），零 IO、零 rusqlite |
| `src/filter.rs` | 列表过滤 / 排序 / 分页窗口纯函数（§4） |
| `src/suggestions.rs` | error_type 词表建议纯函数（§4） |
| `src/revision.rs` | 修订 patch 构建（整段替换 / 带时间戳追加 / 清空 / 摘链三态）与 `BUG_SUMMARY_MAX_CHARS = 50` |
| `src/git.rs` | git 身份解析与 commit → worktree / 分支反查（经 `ports::CommandRunner` 注入，fail-soft） |
| `src/service.rs` | `BugService` 门面（风格照 `SpecService`）：私有 `SharedConn`，事务编排与守卫 |
| `tests/` | `migration_guards.rs`（指纹）、`real_db_readonly.rs`（真机只读锚）、`busy.rs`、`tx_atomicity.rs`、夹具（§7） |

### Cargo 与 workspace 登记

- `crates/forge-project/Cargo.toml` 依赖：`forge-db`、`forge-infra`、`rusqlite`、`chrono`、`serde`、`serde_json`、`thiserror`、`uuid`（bug_id 生成，v4 小写）；`[dev-dependencies]`：`tempfile`。`[lints] workspace = true`。
- 根 `Cargo.toml` `[workspace] members` 登记 `crates/forge-project`。

### `lints/src/lib.rs` 需登记的边

- `internal_allowed()`：新增 `("forge-project", &["forge-infra", "forge-db"][..])`；`forge-mcp` 与 `forge-ui` 的允许清单各追加 `"forge-project"`（这两条消费边本 spec 开工即登记，消费在节点 6 / ledger 页）。
- `external_exclusive()`：`rusqlite` 归属集合追加 `"forge-project"`。

依赖图（新增边加粗）：

```mermaid
flowchart LR
    subgraph 消费方
        mcp[forge-mcp]
        ui[forge-ui]
    end
    subgraph 领域内核
        proj["forge-project（新）"]
        task[forge-task]
        spec[forge-spec]
    end
    infra[forge-infra] --> db[forge-db]
    mcp -.-> proj
    ui -.-> proj
    proj --> infra
    proj --> db
```

## 2. 迁移：project 域 v1–v2 原样携带

- **语句来源**：逐字承袭钉住提交 `91a4736d` 的 `plugins/project/host/db/migrations-ddl.ts:16-143`（`makeProjectMigrationsV1` / `makeProjectMigrationsV2`），放入 `src/migrations.rs` 的 `V1_STATEMENTS` / `V2_STATEMENTS` 数组，文本漂移即指纹漂移。v1 建 `projects` / `workspaces`（含两索引）+ `bugs`（22 列）+ `idx_bugs_status`；v2 建 `bug_revisions` 留痕表 + bugs 表重建（`close_kind` / `close_reason` / `duplicate_of` 三列 + CHECK 扩 `closed`——SQLite 不支持 ALTER CHECK，走「建新表—拷—改名」）+ `idx_bugs_status` 随表重建。
- **域标识与表名**：域锚 `pub const PROJECT_DOMAIN: &str = "project"`，`pub const PROJECT_VERSION_CEILING: u32 = 2`；版本行与指纹行落 `(domain='project', version)` 的 `schema_meta` / `migration_digests`（forge-db 开库机制承担，PRAGMA 不入语句）。表名取 dsh 正名 `projects` / `workspaces` / `bugs` / `bug_revisions`（`t.*` 模板取无前缀实例），索引名 `idx_workspaces_main` / `idx_workspaces_ws` / `idx_bugs_status`。与 spec G4「比对 projects / workspaces / bugs / bug_revisions 表名与列快照」一致。
- **指纹常量落点**：`crates/forge-project/tests/support/mod.rs` 的 `DIGEST_V1` / `DIGEST_V2`（沿 `forge-task/tests/migration_guards.rs` 范式：SHA-256(语句数组) 逐项相等 + digest 篡改拒开 typed `ERR_DB_OPEN_DIGEST_MISMATCH` + version 超限 `ERR_DB_OPEN_VERSION_AHEAD`）。
- **挂接方式**：`BugService::open(forge_root, …)` → `forge_db::open_database(&forge_root.join("db/forge/forge.db"), PROJECT_DOMAIN, &project_migrations(), &backup_date)`，与 `SpecService::open` 同一共享库文件、按域分版本线。
- **真机锚**：`tests/real_db_readonly.rs` 以 `forge_db::open_readonly` 只读打开真实 dsh 共库，比对 project 域版本行 `[1, 2]`、指纹行与列快照；绝不写入（`#[ignore]` 手工点名）。
- **复发链不建物理索引**：链上下文为读时推导纯函数（§4）；热路径索引复用 dsh 既有 `idx_bugs_status(bug_status, created_at)`（v2 重建后同名在场），`list_bugs` EQP 断言含该索引且无 `SCAN TABLE bugs`。

## 3. 数据流与签名（建议签名，实现以本地源码为准）

```rust
pub struct BugService {
    conn: SharedConn,                    // Arc<Mutex<Connection>>，风格照 SpecService
    runner: Arc<dyn CommandRunner>,      // git 解析缝（ports::CommandRunner——见 §8 矛盾 2）
    clock: Arc<dyn Clock>,
    on_git_soft_fail: Option<Box<dyn Fn(&str) + Send + Sync>>,  // fail-soft 留痕出口
}

impl BugService {
    pub fn open(forge_root: &Path, runner: Arc<dyn CommandRunner>, clock: Arc<dyn Clock>) -> Result<Self, ProjectError>;
    pub fn record_bug(&self, input: &RecordBugInput, session: &SessionContext) -> Result<RecordBugResult, ProjectError>;
    pub fn update_bug(&self, input: &UpdateBugInput, session: &SessionContext) -> Result<BugCard, ProjectError>;
    pub fn resolve_bug(&self, input: &ResolveBugInput, session: &SessionContext) -> Result<BugCard, ProjectError>;
    pub fn list_bugs(&self, input: &ListBugsInput) -> Result<BugListPage, ProjectError>;
    pub fn bug_stats(&self, input: &BugStatsInput) -> Result<BugStats, ProjectError>;
    pub fn get_bug(&self, bug_id: &str) -> Result<GetBugResponse, ProjectError>;
}
```

输入 / 输出结构体（风格照 `ListTasksInput` / `SpecRow`）：

```rust
pub struct RecordBugInput {
    pub summary: String,               // ≤ 50 字（chars 计）
    pub bug_desc: String, pub trigger_desc: String,
    pub expected: String, pub actual: String,
    pub suspected: Option<String>, pub error_type: Option<String>,
    pub recurrence_of: Option<String>, // 弱引用：格式非法 / 悬空 / 自指 typed 拒
    // dsh 语义边界：reporter 与 report session 由服务端从会话上下文解析；
    // 集成测经 SessionContext 直传（reporter: Option<String> 覆盖 git 身份）。
}
pub struct SessionContext { pub reporter_override: Option<String>, pub session_id: Option<String> }
pub struct RecordBugResult { pub card: BugCard, pub error_type_suggestions: Vec<String> }  // 词表为纯函数派生
pub struct UpdateBugInput {   // 仅 open 态；summary/bug_desc/trigger_desc/expected 整体替换（None=不变）；
    pub bug_id: String, pub note: String,   // actual/suspected 带时间戳段落追加、空串清空；
    pub summary: Option<String>, pub bug_desc: Option<String>,
    pub trigger_desc: Option<String>, pub expected: Option<String>,
    pub actual: Option<String>, pub suspected: Option<String>,  // error_type 整体替换或空串清空；
    pub error_type: Option<String>,                             // recurrence_of 重指 / 空串摘链。
    pub recurrence_of: Option<String>,   // None=不变；Some("")=摘链；Some(id)=重指
}
pub struct ResolveBugInput {  // 终态一次性不可逆；dsh 三径合一
    pub bug_id: String,
    pub outcome: BugOutcome,            // Fixed / Unresolved / Closed
    pub commit_hash: Option<String>, pub fix_approach: Option<String>,       // fixed 必填
    pub unresolved_reason: Option<String>,                                    // unresolved 必填
    pub close_kind: Option<CloseKind>, pub close_reason: Option<String>,      // closed 必填
    pub duplicate_of: Option<String>,   // close_kind=duplicate 另须指向存在、未关闭、非自身
}
pub struct ListBugsInput<'a> {
    pub status: &'a [BugStatus],        // 空集 = 全部
    pub search: Option<&'a str>,        // 七文本 + close_reason/duplicate_of + 状态标签，大小写不敏感
    pub error_types: &'a [String],      // 本仓超集：error_type 集过滤（不进节点 6 工具签名）
    pub recurrence_only: Option<bool>,  // 本仓超集：Some(true)=链长>1，Some(false)=仅首次
    pub sort: ListSort,                 // Active | Created
    pub offset: u64, pub limit: Option<u64>,  // offset 超界 = 空页
}
pub struct BugListPage { pub cards: Vec<BugCard>, pub total: u64 }  // total 为过滤后总数，不随 offset/limit 变化
pub struct BugStatsInput<'a> { pub status: &'a [BugStatus], pub error_types: &'a [String], pub search: Option<&'a str>, pub recurrence_only: Option<bool> }
pub struct BugStats { pub by_status: BTreeMap<BugStatus, u64>, pub by_error_type: Vec<BugErrorTypeAggregate>, pub recurrence: RecurrenceSplit }
pub struct BugErrorTypeAggregate { pub error_type: String, pub total: u64, pub open: u64, pub fixed: u64, pub last_seen_at: String }
pub struct GetBugResponse { pub card: BugCard, pub chain: Option<BugChainContext>, pub revisions: Vec<BugRevision>, pub duplicate_target_closed: Option<String> }
```

**dsh 语义与本仓超集的边界落点**：

- dsh 以 `projectId` 寻址、服务内 `keyOf` 派生 `project_key`；本仓共库多项目以 `project_key` 为行级归属——`BugService` 各方法显式携带 `project_key`（上为省略示意，实际各 Input 含 `project_key: &str`，归属守卫照 dsh `locate` 单库多项目不穿透口径）。
- 超集只落在 `ListBugsInput.error_types` / `recurrence_only`、`BugListPage.total`、`RecordBugResult.error_type_suggestions`——节点 6 工具签名按 dsh 参数投影时这四处不进工具面。

**`ports` 注入点与 fail-soft 留痕**：

- git 两处消费均在**事务外**：① `record_bug` 前解析 reporter（`git config user.name` / `user.email`，双缺席落占位并留痕）；② `resolve_bug(Fixed)` 前以 `commit_hash` 反查 worktree / 分支（`git worktree list --porcelain` / `git branch --contains`，实现取 dsh `git-lookup` 口径）。
- fail-soft：runner 报错或缺 git → 对应列留 `NULL` 不拒收；留痕经 `on_git_soft_fail` 回调（装配层接 tracing），回执 `BugCard.worktree` / `branch` 为缺席。集成测用 `StubRunner` 注入失败态断言留空 + 留痕触发。

## 4. 纯函数（零 gpui、零 rusqlite，输入均为值切片）

| 落位 | 签名 | 对齐 AC |
|---|---|---|
| `recurrence.rs` | `pub fn parse_bug_ref(s: &str) -> Option<String>`（UUID 形制大小写不敏感，trim 后原值；非法 → None 不抛——弱引用） | G1 fail-closed / commit_hash 形态 |
| `recurrence.rs` | `pub fn detect_recurrence_cycle(rows: &[BugRow], self_id: &str, new_recurrence_of: &str) -> bool`（visited 集 + `RECURRENCE_CYCLE_MAX_DEPTH = 256` 兜底；写径守卫，登记与重指共用） | G2 环检测 |
| `recurrence.rs` | `pub fn build_bug_chain_context(rows: &[BugRow], bug_id: &str) -> Option<ChainProjection>`（前驱回溯至根 + 后继正向收齐；entries 按 `(created_at, id)` 时间序、根在前；`current_index` / `length` / `root_bug_id`；前驱已关闭仍入链；孤条 → None） | G2 链上下文 |
| `recurrence.rs` | `pub fn full_edge_count(rows: &[BugRow], id: &str) -> usize`（最长祖先径全边数，终态段也计） | 复发判定（链长 > 1） |
| `suggestions.rs` | `pub fn error_type_suggestions(rows: &[BugRow], limit: usize /* = 20 */) -> Vec<String>`（既有标签按频次降序、同频词面升序；变体归并：去分隔符 `-_/空格` 与大小写归一后同键取高频原词面；空表 → 空集） | G2 词表建议 |
| `filter.rs` | `pub fn bug_search_keys(card: &BugCard) -> Vec<String>`、`pub fn matches_search(search: Option<&str>, keys: &[String]) -> bool`（trim + lowercase 子串；空 = 全放行） | G3 关键词过滤 |
| `filter.rs` | `pub fn sort_bugs(cards: Vec<BugCard>, sort: ListSort) -> Vec<BugCard>`（active = 非终态在前、两组内 `created_at` 降序 + `id` 决胜；created 同款） | G3 排序 |
| `filter.rs` | `pub fn page_window(offset: u64, limit: Option<u64>, total: u64) -> (usize, usize)` 与 `pub fn total_of(filtered_len: usize) -> u64`（offset 超界 = 空页；total 口径单源，bug_stats 与 list_bugs 共用判据） | G3 分页 / total 一致 |

以上全部带单元测试（G2/G3 的 function AC）。归并变体示例：`rust-borrow` 与 `RustBorrow` 归一同频、保留高频原词面。

## 5. 事务与索引

**同事务写法**（一律 `BEGIN IMMEDIATE` 短事务，失败 `ROLLBACK`，风格照 `triage.rs::request_triage`）：

- **登记**（已裁决按 dsh，见文末「裁决结果」）：只 INSERT `bugs`，复发链校验与落行同事务，**不写 bug_revisions**；零落库判据：拒收路径 bugs 与 bug_revisions 计数前后相等。修订 / 终态才 INSERT `bug_revisions`（fields_changed + note + session_id）。
- **修订**：`UPDATE bugs SET … WHERE id = ? AND bug_status = 'open'`（零行更新 = 并发窗口他方已终态 → 按库内现值 typed 拒，dsh `updateIfOpen` 口径）+ INSERT `bug_revisions`（fields_changed 记 before → after；追加字段记段落数、替换字段记全文差），环检测在**同事务内**沿前驱回溯后写。
- **终态**：`UPDATE bugs SET bug_status = ?, 终态列 = ? WHERE id = ? AND bug_status = 'open'`（一次终态后不可再走本径；二次终态同款零行更新 typed 拒）+ INSERT `bug_revisions`。fixed 之外列回填互斥：fixed 须 `commit_hash` + `fix_approach`，unresolved 须 `unresolved_reason`，closed 须 `close_kind ∈ {not-a-bug, duplicate, wont-fix}` + `close_reason`，duplicate 另须 `duplicate_of` 校验（存在、未关闭、非自身）。终态后 `recurrence_of` 冻结（update 径的 open 态门天然承担）。
- git 反查一律在事务外（§3），事务内只落行。

**热路径索引清单**：

| 索引 | 来源 | 消费 |
|---|---|---|
| `idx_bugs_status(bug_status, created_at)` | dsh v1 建、v2 随表重建 | `list_bugs` / `bug_stats` 状态过滤与排序；EQP 断言含此索引、无 `SCAN TABLE bugs` |
| `bug_revisions` 主键 `(bug_id, revision_seq)` | dsh v2 | `get_bug` 轨迹升序读 |
| `idx_workspaces_main` / `idx_workspaces_ws` | dsh v1 | 共库结构一致，本内核暂无热消费 |

不新增本域索引（复发链无物理索引是裁决项）。

## 6. 读面实现

- `list_bugs`：SQL `SELECT … FROM bugs WHERE project_key = ?1`（命中行级归属）→ 内存过滤（状态集交集、error_type 集、关键词、recurrence_only 经 `full_edge_count`）→ `sort_bugs` → `page_window`。分页窗口与 total 纯函数承担（§4）；`recurrence_only` 需整表行集，不引入链物理索引。
- `bug_stats`：同过滤行集上三组聚合（按状态、按 error_type `{total, open, fixed, last_seen_at}`、复发 vs 首次）；集成判据：任一过滤组合下 `bug_stats` 计数 == `list_bugs` 同过滤 `total`。
- `get_bug`：`BugRepo::get` → `build_bug_chain_context`（链上下文）→ `list_revisions`（revision_seq 升序）→ duplicate 标注：`close_kind = 'duplicate'` 且 `duplicate_of` 在场时现查目标态，`closed` → `duplicate_target_closed = Some(target_id)`；目标读失败 fail-soft 不标注（close 写径已闸约束）。

## 7. 开工前置与风险

- **前置**：无外部 spec 前置；本 spec 是 studio-read-faces 的**硬前置**（`projects` 表随本域迁移落地）。
- **风险**：
  1. dsh 语句漂移——迁移语句逐字承袭，指纹测试 + 真机只读锚双闸；若真机库 project 域指纹与钉住提交不符，先裁决再动。
  2. 「登记是否写 bug_revisions」口径差（§8 矛盾 1）——实现前须裁决，影响夹具 `fx_bug_revisions` 的行数断言。
  3. git 身份环境差异——集成测直传 `SessionContext.reporter_override`，生产径 fail-soft 占位不拒收。
  4. SQLite busy——临时文件库双连接（A `BEGIN IMMEDIATE` 持锁、B 写），typed `ERR_DB_BUSY` 且 B 库状态不变。
- **夹具**（全走写径，禁手工种行）：`fx_bug_types_20`（20+ error_type）、`fx_recurrence_chain`（≥2 条链含链根）、`fx_bug_states`（三终态 + 修订段）、`fx_bug_revisions`（fields_changed + note）。供 shell-common G8 与 ledger 页复用。

## 8. Goal ↔ AC 落点表

| Goal | AC 组 | 落点 | 测试 |
|---|---|---|---|
| G1 登记与修订 | 登记成功 / 修订语义 | `service.rs::record_bug / update_bug`、`revision.rs`、`suggestions.rs` | internal-api，逐 AC 见 test-strategy §1 |
| G1 | fail-closed 零落库 | `errors.rs` typed 码 + 各守卫拒收路径 | 集成（计数前后相等） |
| G1 | commit_hash 形态 | `git.rs` `COMMIT_HASH_RE`（40 位小写十六进制，short 拒收） | 单元 |
| G2 终态与复发链 | 终态回填 | `service.rs::resolve_bug` 三径合一 | 集成 |
| G2 | git fail-soft | `git.rs` + `ports::CommandRunner` 注入 | 集成（StubRunner） |
| G2 | 环检测 / 链上下文 / 词表 | `recurrence.rs` / `suggestions.rs` 纯函数 | function（单元） |
| G3 筛选与读面 | list_bugs / bug_stats / get_bug | `filter.rs` + `service.rs` 读面 | internal-api + function |
| G3 | 热路径索引 | `idx_bugs_status` EQP 断言 | 集成 |
| G4 存储与迁移 | 指纹 / 共库一致 / 同事务 / busy | `migrations.rs` / `tests/*` | internal-api |

## 9. 发现的 spec 自相矛盾（汇总见最终回复）

1. **登记留痕口径差**：G4 AC「登记 / 修订 / 终态写径成功时 bug 行与对应 bug_revisions 行同时在场」字面要求登记也落 revision 行；dsh 参照 `service-verbs.ts::registerBugStep` 只 INSERT bugs、不写 bug_revisions。二选一须在实现前裁决（本设计按 AC 字面取「登记落 revision_seq=1」）。
2. **注入缝名字差**：spec 落位节写 `ports::CommandExecutor`，本仓 `crates/forge-infra/src/ports.rs` 实际 trait 为 `CommandRunner`。按「实现以本地源码为准」取 `CommandRunner`；spec 文本待主会话勘误。


**裁决结果（主会话，用户已定）**：① 登记按 dsh——只写 bugs 行、不写 bug_revisions；修订 / 终态才同事务写 revisions（spec G4 AC 已改，本设计中「登记落 revision_seq=1」的取法作废）。② 注入缝名取 `ports::CommandRunner`，spec 已勘误。
