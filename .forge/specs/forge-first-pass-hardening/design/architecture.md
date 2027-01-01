# 架构与边界设计：Forge 一次交付加固（`forge-first-pass-hardening`）

> 本文为 `.forge/specs/forge-first-pass-hardening/spec.md` 的架构与模块边界设计，覆盖 Goal 1–4 的跨 crate 依赖方向、精确类型签名、事务边界、错误码与失败计次映射。

## 总体分层与依赖方向

本 Spec **不新增任何跨 crate 依赖边**，所有改动严格收敛在既有单向分层内：

```mermaid
flowchart LR
    ui["forge-ui<br/>shell.rs 首启后台落位"] --> infra["forge-infra<br/>forge_home/placement.rs"]
    mcp["forge-mcp<br/>task_settle / triage / checkpoint tools"] --> disp["forge-dispatch<br/>triage / brief / events / progress"]
    mcp --> task["forge-task<br/>submit / review / update / checkpoints"]
    disp --> task
    disp --> infra
    task --> infra
```

- `forge-ui` → `forge-infra`：已存在（`crates/forge-ui/Cargo.toml`），`shell.rs` 同一个后台 Task 顺序落位 `forge` 与 `ast-grep`。
- `forge-dispatch` → `forge-task`：`triage.rs` 在自身 `BEGIN IMMEDIATE` 事务内调用 `forge-task` 提供的事务内原语 `expand_scope_and_restore_in_tx`，**严禁**在 `forge-dispatch` 直接写 `task_tasks` / `task_records`。
- `forge-mcp` & `forge-dispatch` → `forge-task::checkpoints`：两处飞轮指标消费者共同复用 `forge-task::checkpoints::container_metrics`，消除 N+1 查表与口径漂移。

---

## Goal 1：`ast-grep` 发版期随包预置与后台原子落位

### 1.1 6 平台打包与源位置映射

| 平台 | 构建产物内 `ast-grep` 位置 | Studio 可执行文件位置 | 校验与失败语义 |
|---|---|---|---|
| Windows (`amd64` / `arm64`) | `target/release/bundle/exe/ast-grep.exe`（`Compress-Archive` 显式纳入 zip） | 同目录 `forge-studio.exe` | 下载钉死版本压缩包 → SHA-256 校验，不匹配非零退出且清理临时文件 |
| macOS (`arm64` / `amd64`) | `Forge Studio.app/Contents/MacOS/ast-grep`（`0755`，`.app` 与 `.dmg` 同步注入） | 同目录 `forge-studio` | 同上 |
| Linux (`amd64` / `arm64`) | `/usr/lib/forge-studio/ast-grep`（`0755`，避开 `/usr/bin/ast-grep` 的 dpkg 包冲突） | `/usr/bin/forge-studio` | 同上，重算 `md5sums` 与 `Installed-Size` |

- 发版脚本改动面：`.github/workflows/release-studio.yml`、`scripts/bundle-macos.sh`、`scripts/bundle-linux.sh`、`scripts/bundle-windows.ps1`。
- 版本与 6 平台 SHA-256 摘要作为常量钉死在打包脚本（或共享 checksum 片段）中；校验失败时 `rm -rf` 临时下载目录并以非零退出码终止构建，保证不残留未校验文件。

### 1.2 `forge-infra::forge_home::placement` 精确签名

文件：`crates/forge-infra/src/forge_home/placement.rs`（经 `crates/forge-infra/src/forge_home/mod.rs` 既有的 `pub use placement::*;` 自动 re-export）。

```rust
pub fn ast_grep_path(forge_home: &Path) -> PathBuf
// 返回 forge_home.join("bin").join(format!("ast-grep{}", std::env::consts::EXE_SUFFIX))

pub fn ast_grep_bundled_source(studio_exe: &Path) -> PathBuf
// 跨平台随包源路径解析：
// - #[cfg(target_os = "linux")]：若 studio_exe 同目录存在 ast-grep 优先取同目录，否则取 PathBuf::from("/usr/lib/forge-studio/ast-grep")
// - #[cfg(not(target_os = "linux"))]：studio_exe.parent().unwrap_or(studio_exe).join(format!("ast-grep{}", std::env::consts::EXE_SUFFIX))

pub fn place_ast_grep(source: &Path, forge_home: &Path) -> Result<Option<Placement>, PlaceError>
```

内部复用与隔离约束：
- 抽取私有骨架 `place_binary(source: &Path, target: &Path, forge_home: &Path) -> Result<Option<Placement>, PlaceError>`，由 `place_forge_cli` 与 `place_ast_grep` 共同委托。
- `replace_with(source: &Path, target: &Path)` 临时文件名从 `.forge-{pid}.tmp` 改为：
  ```rust
  let file_name = target.file_name().and_then(|n| n.to_str()).unwrap_or("bin");
  let tmp = target.with_file_name(format!(".{file_name}-{}.tmp", std::process::id()));
  ```
  确保 `forge` 与 `ast-grep` 并发或连续落位无临时文件撞名。
- `source` 不存在（如开发态 `cargo run`）返回 `Ok(None)`，不建目录、不报错。

### 1.3 `forge-ui` 首启后台落位

文件：`crates/forge-ui/src/shell.rs`

- 沿用 `spawn_forge_cli_placement` 的同一 `cx.background_spawn` 后台任务（可重命名为 `spawn_bundled_bin_placement`），在任务内顺序执行：
  1. `place_forge_cli(&forge_cli_sibling(studio_dir), &forge_home)`
  2. `place_ast_grep(&ast_grep_bundled_source(&exe), &forge_home)`
- 任一失败只走 `report_placement_failure(stderr_diag_sink(), &error)` 进诊断，不改变任何 UI 状态，零界面改动。

---

## Goal 2：Triage 分流、`expand-scope` 原地扩域与环境硬刹车

### 2.1 `submit_task` 按 `blocked.kind` 分流

```mermaid
flowchart TB
    S["submit_task(result = blocked)"] --> K{"blocked.kind"}
    K -->|"scope-mismatch / env-blocked"| B1["落 blocked 态 + 写结算行<br/>跳过 create_blocked_fix_card"]
    B1 --> T["下次 claim_step 命中无活后继<br/>触发 triage_required"]
    K -->|"new-problem / same-family-recurrence / None"| B2["落 blocked 态 + 写结算行<br/>保持既有 create_blocked_fix_card"]
```

- `crates/forge-task/src/submit.rs`：
  - 新增常量判断函数（模块私有）：
    ```rust
    fn skips_auto_fix_card(kind: Option<&str>) -> bool {
        matches!(kind, Some("scope-mismatch" | "env-blocked"))
    }
    ```
  - 第 873 行调用 `create_blocked_fix_card` 前加条件：`if input.result == SubmitResult::Blocked && !skips_auto_fix_card(input.blocked.as_ref().and_then(|b| b.kind))`。
- `crates/forge-mcp/src/tools/task_settle_tools.rs`：
  - `BlockKindArg`（第 97 行）扩展为四值枚举：
    ```rust
    #[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
    #[serde(rename_all = "kebab-case")]
    pub enum BlockKindArg {
        NewProblem,
        SameFamilyRecurrence,
        ScopeMismatch,
        EnvBlocked,
    }
    ```
  - `BlockKindArg::as_str` 对应返回 `"new-problem"` / `"same-family-recurrence"` / `"scope-mismatch"` / `"env-blocked"`。

### 2.2 `forge-task` 事务内原语：`expand_scope_and_restore_in_tx`

文件：`crates/forge-task/src/update.rs`

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScopeDelta {
    #[serde(default)]
    pub created: Vec<String>,
    #[serde(default)]
    pub modified: Vec<String>,
    #[serde(default)]
    pub removed: Vec<String>,
}

#[derive(Debug)]
pub struct ExpandScopeInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    pub local_id: &'a str,
    pub scope_add: &'a ScopeDelta,
    pub reason: &'a str,
    pub session_id: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandScopeOutcome {
    pub task_id: String,
    pub local_id: String,
    pub merged_scope_json: String,
    pub added_count: usize,
}

/// 事务内原语（调用方已持有 BEGIN IMMEDIATE 事务）：
/// 1. 校验 scope_add（非全空、禁绝对路径与 `..` 越界段、禁 scope_add 自身跨数组重复）；
/// 2. 读取源任务并校验 task_status == Blocked；
/// 3. 校验 machines().program().assert_transition(Blocked, Pending) 与
///    machines().is_action_allowed(Blocked, Pending, TaskAction::UnblockTask)；
/// 4. 解析源任务既有 scope_json，校验与 scope_add 无跨数组冲突，同数组幂等去重合并；
/// 5. UPDATE task_tasks SET scope_json = ?1, task_status = 'pending', updated_at = ?2；
/// 6. 写入 task_records 审计行（verb = "expand-scope", from = blocked, to = pending, actor = Core）。
pub fn expand_scope_and_restore_in_tx(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ExpandScopeInput<'_>,
) -> Result<ExpandScopeOutcome, TaskError>
```

校验与状态机细节：
- **状态机双键守卫**：直接复用 `crates/forge-task/src/machines.rs:248-252` 既有条目 `(TaskStatus::Blocked, TaskStatus::Pending, &[TaskAction::UnblockTask, TaskAction::AutoRestore])`，使用 `TaskAction::UnblockTask`，**不破坏既有 dsh 动作表契约测试**（`machines.rs:483`）。
- **路径校验统一收口**：在 `crates/forge-task/src/update.rs` 新增共享路径校验函数 `validate_scope_path(path: &str) -> Result<(), String>`，同时供 `scope_issue` 与 `expand_scope_and_restore_in_tx` 复用：
  - 拒绝空串与纯空白；
  - 拒绝绝对路径（`/`、`\`、`C:` 等盘符前缀）；
  - 拒绝含 `..` 路径段（按 `/` 与 `\` 切分后任一段等于 `".."` 即拒绝，防止 `../a`、`a/../b`、`a/..` 越界）。
- **合并与冲突语义**：
  - `scope_add` 三数组合计为空 → `TaskError::UpdateFieldInvalid { code: "ERR_SCOPE_INVALID", ... }`；
  - `scope_add` 自身跨数组重复（如同一路径同时在 `created` 与 `modified`）→ `TaskError::UpdateFieldInvalid { code: "ERR_SCOPE_INVALID", ... }`；
  - `scope_add` 与源任务既有 `scope` 跨数组冲突（如源任务在 `modified`，`scope_add` 放入 `created` 或 `removed`）→ `TaskError::UpdateFieldInvalid { code: "ERR_SCOPE_INVALID", ... }`；
  - 同数组内与源任务或 `scope_add` 自身重复的路径 → 幂等去重保留一条（保持确定性序）。
- **任务非 `blocked` 态**：返回 `TaskError::TaskLocked { task_id, status }`，零落库。

### 2.3 `forge-dispatch` Triage 接入、事件词表与失败计次映射

涉及文件：
- `crates/forge-dispatch/src/triage.rs`
- `crates/forge-dispatch/src/events.rs`
- `crates/forge-dispatch/src/errors.rs`
- `crates/forge-dispatch/src/brief.rs`

1. **枚举与数据结构扩展（`triage.rs`）**：
   - `TriageAction` 新增 `ExpandScope`（`as_str()` = `"expand-scope"`，`parse("expand-scope")` = `Some(Self::ExpandScope)`）。
   - `RawTriageDecision` 新增向后兼容字段：
     ```rust
     #[serde(default)]
     pub scope_add: Option<forge_task::update::ScopeDelta>,
     ```
   - `TriageApplied` 新增变体：
     ```rust
     ExpandScope {
         added_count: usize,
         merged_scope_json: String,
     }
     ```
2. **错误消息同步（`errors.rs`）**：
   - `DispatchError::TriageActionInvalid` 提示文案更新为五动作封闭枚举：`add-fix/expand-scope/wait-external/escalate/split-remainder`。
3. **事件词表扩展（`events.rs`）**：
   - `ProgressScenario` 新增变体 `BlockedScopeExpanded`（`as_str()` = `"blocked/scope-expanded"`，同步加入 `ProgressScenario::parse` 常量表，共 17 项）。
   - `triage.rs` 的 `append_progress` 增加 `status: &str` 参数（或由 `ProgressScenario` 推导）：`BlockedScopeExpanded` 写入 `"status": "pending"`，其余阻塞场景保持 `"status": "blocked"`。
4. **事务与失败 branches 精确映射（`triage.rs`）**：

| 失败场景 | 拦截阶段 | `task_tasks` / `task_records` | `dispatch_events`（`triage.submitted`） | `Outcome` | `Counted` | `Cached` | 返回错误码 |
|---|---|---|---|---|---|---|---|
| 源任务非 `blocked` 态 / 无待提交 `triage.requested` | `pending_of`（事务前） | 零写入 | **零写入** | — | — | — | `ERR_TRIAGE_NOT_PENDING` |
| 会话非活跃驱动且非 `requested_session` | `assert_session`（事务前） | 零写入 | **零写入** | — | — | — | `ERR_TRIAGE_SESSION_MISMATCH` |
| 超过 3 次处置上限 | `attempts_used >= 3` | 零写入 | 写 `escalation.opened` + `over_limit` | `OverLimit` | `No` | `No` | `ERR_TRIAGE_ATTEMPTS_EXCEEDED` |
| `scope_add` 缺席 / 三数组全空 / 非法路径 / `..` 越界 / `scope_add` 内部跨数组重复 | `validate_decision`（事务前） | 零写入 | 写入计次 | `ReportInvalid` | `Yes` | **`No`** | `ERR_TRIAGE_REPORT_INVALID` |
| `scope_add` 与源任务既有 `scope` 跨数组冲突（事务内 `expand_scope_and_restore_in_tx` 返回 `ERR_SCOPE_INVALID`） | `execute` 事务内（回滚后） | 回滚（零写入） | 写入计次 | `ReportInvalid` | `Yes` | **`No`** | `ERR_SCOPE_INVALID` |
| 事务内其它非确定性错误（如 SQLite IO） | `execute` 事务内（回滚后） | 回滚（零写入） | 写入计次并缓存 | `ExecFailed` | `Yes` | `Yes` | 对应 typed code |
| 成功执行 `expand-scope` | `execute` 同事务 `COMMIT` | 更新 `scope_json`、`pending` + 审计行 | `progress(blocked/scope-expanded)` + `triage.submitted(applied)` | `Applied` | `Yes` | `No` | — |

关键实现点：`triage.rs:905` 确定性拒绝判定扩展为：
```rust
let deterministic = matches!(
    error.code(),
    "ERR_CHAIN_DEPTH_EXCEEDED" | "ERR_SCOPE_INVALID" | "ERR_TASK_LOCKED"
);
let (outcome, cached) = if deterministic {
    (Outcome::ReportInvalid, Cached::No)
} else {
    (Outcome::ExecFailed, Cached::Yes)
};
```

5. **`brief.rs` 五动作与硬刹车改动**：
   - `compose_triage_prompt`（`crates/forge-dispatch/src/brief.rs:426-431`）：移除 `<no-progress>` 中「优先评估能否用 add-fix 修复阻塞根因」的旧措辞，改为要求结合阻塞类型判断：范围漏列选 `expand-scope`，环境/外部依赖不可达直接 `escalate`，仅确属任务自身可修复缺陷才选 `add-fix`。
   - `<last-failure>` 重申文案（`brief.rs:463`）与 `DECISION_RULES`（`brief.rs:487-513`）：更新为五动作封闭枚举（新增 `expand-scope` 及 `scope_add` JSON 示例），并明确硬刹车规则——环境阻塞或范围外模块/包测试失败严禁 `add-fix`，直接 `escalate`。

---

## Goal 3：内置技能与专家规范收敛清单（全语言通用化）

所有 8 份正本文件严格禁止出现特定语言/工具链专属词（如 `Rust`、`crate`、`cargo`），统一采用「公开数据结构/类型定义」「跨模块公开接口」「模块/包」等通用表述：

| 文件 | 改动边界与新增条目 |
|---|---|
| `assets/skills/to-tasks/SKILL.md` | 拆解与提交前自查必过项：修改公开数据结构/类型定义或跨模块公开接口签名时，先经 shell 调 `ast-grep` 扫全仓构造与调用点纳入 `scope`；补充 `ast-grep` 缺席环境的降级检索方式（如正则/全文搜索）。 |
| `assets/experts/feature-builder.md` | 编码定位与批量修改场景优先用 `ast-grep` 做语法树级检索与替换提效。 |
| `assets/experts/refactor-surgeon.md` | 结构重构、符号改名与调用面收齐优先用 `ast-grep` 做结构化检索与替换。 |
| `assets/experts/bug-hunter.md` | 排查调用链、定位同类缺陷模式时优先用 `ast-grep` 检索结构模式。 |
| `assets/experts/triage-analyst.md` | 同步五动作封闭枚举（新增 `expand-scope` 与 `scope_add`）；明确 `scope-mismatch` 优先 `expand-scope`、环境阻塞或范围外模块/包测试失败严禁 `add-fix` 而转 `escalate`。 |
| `assets/experts/ui-craftsman.md` | 在「走查取证」职责内固化读取真机走查截图逐项自审 7 项显性体验指标：对齐、裁切、可点击态辨识度、空态与溢出、异步 loading 态、冗余文案、明暗对比度。 |
| `assets/experts/design-reviewer.md` | 在「边界周密性」职责内增补性能红线（防 N+1 查库、重 IO/解码不阻塞主线程）与 UI 状态边界（溢出/滚动上限、异步 loading 与防重入）核查条目。 |
| `assets/experts/test-master.md` | 在「专项选型」职责内明确高频读面聚合、大列表或异步加载方案须纳入性能守卫断言清单（仅定方案与断言清单，不越界写测试代码）。 |

---

## Goal 4：飞轮 `fixDensity` 写径修复、历史回退推导与单次查询收口

### 4.1 写入侧：`submit.rs` 与 `review.rs` 写入 `fix_root_id`

在 `crates/forge-task/src/repos.rs`（`TaskRepo`）新增只读辅助方法（复用既有 `fix_of_ancestry`）：

```rust
impl TaskRepo<'_> {
    /// 沿 fix_of_task_id 上溯修复链根任务 id；非修复链任务（fix_of_task_id IS NULL）返回 None。
    pub fn fix_root_id_of(&self, task_id: &str) -> Result<Option<String>, TaskError>
    // 实现：let ancestors = self.fix_of_ancestry(task_id)?;
    // 若 ancestors.len() <= 1 返回 Ok(None)，否则返回 Ok(ancestors.last().map(|row| row.id.clone()))。
}
```

- `crates/forge-task/src/submit.rs:869`：在事务内通过 `TaskRepo::new(&tx).fix_root_id_of(&task_id)?` 计算 `fix_root_id`，传入 `SettlementInsert { fix_root_id: fix_root_id.as_deref(), .. }`。
- `crates/forge-task/src/review.rs:147`：同理在事务内通过 `TaskRepo::new(&tx).fix_root_id_of(&task_id)?` 传入 `SettlementInsert`。

### 4.2 读面统一入口：`forge-task::checkpoints::container_metrics`

文件：`crates/forge-task/src/checkpoints.rs`

```rust
/// 按容器单次 SQL 查询结算流水（含历史 fix_root_id IS NULL 行沿 fix_of_task_id 回退推导）
/// 并计算四项飞轮指标；供 forge-mcp 与 forge-dispatch 共同复用，消除 N+1 与口径漂移。
pub fn container_metrics(
    conn: &Connection,
    project_key: &str,
    slug: &str,
    review_waves: u64,
) -> Result<ContainerMetrics, TaskError>
```

单次查询 SQL（免 DB 迁移，排序锚遵守 `read-sql-no-uuid-id-tiebreak` 禁 UUID `id` tiebreak）：

```sql
WITH RECURSIVE chain(task_id, root_id, parent_id, depth) AS (
    SELECT id, id, fix_of_task_id, 0
    FROM task_tasks
    WHERE project_key = ?1 AND slug = ?2
    UNION ALL
    SELECT c.task_id, t.id, t.fix_of_task_id, c.depth + 1
    FROM chain c
    JOIN task_tasks t ON t.id = c.parent_id
    WHERE c.parent_id IS NOT NULL AND c.depth < 32
),
roots(task_id, derived_fix_root_id) AS (
    SELECT task_id,
           CASE WHEN depth > 0 THEN root_id ELSE NULL END
    FROM chain
    WHERE parent_id IS NULL OR depth = 32
)
SELECT s.task_id,
       s.seq,
       s.created_at,
       s.result,
       COALESCE(s.fix_root_id, r.derived_fix_root_id) AS fix_root_id,
       s.commit_hash,
       s.evidence_json
FROM task_settlements s
JOIN roots r ON r.task_id = s.task_id
ORDER BY s.created_at, s.seq, s.rowid
```

- 读取出的行转为 `MetricsSettlement` 后直接传入既有纯函数 `compute_container_metrics(&rows, review_waves)`。
- **双消费者收敛**：
  - `crates/forge-mcp/src/tools/checkpoint_tools.rs`：删除 `for card in list_tasks(...) { repo.list_by_task(&card.task_id) }` N+1 循环，当 `slug.is_some()` 时直接调用 `forge_task::checkpoints::container_metrics(&conn, &project_key, container, review_waves)`。
  - `crates/forge-dispatch/src/progress.rs`：`flywheel_metrics` 删除 N+1 循环，直接调用 `forge_task::checkpoints::container_metrics(conn, project_key, slug, review_waves)`。

---

## 取舍记录

1. **历史 `fix_root_id IS NULL` 选择 SQL CTE 回退推导而非新增迁移**：
   - 理由：不改动已发布迁移且无需新增迁移版本（保持与 dsh 共库指纹零摩擦），同时新结算全部由 `submit.rs`/`review.rs` 写入正本 `fix_root_id`，读面 `COALESCE` 兼顾正本与历史。
2. **`expand_scope_and_restore_in_tx` 复用 `TaskAction::UnblockTask` 而非新增 `TaskAction` 变体**：
   - 理由：`machines.rs` 的 `ACTION_TABLE` 由契约测试逐边钉住 dsh 动作表，`Blocked -> Pending` 已合法登记 `TaskAction::UnblockTask`，审计行则以 `verb = "expand-scope"` 清晰区分人工解阻与扩域恢复。
3. **Linux 随包 `ast-grep` 放入 `/usr/lib/forge-studio/ast-grep`**：
   - 理由：避免与宿主机通过 apt/dpkg 安装的 `/usr/bin/ast-grep` 产生包文件冲突，同时 Studio 首启原子落位到 `<forge 根>/bin/ast-grep` 保持三平台正位一致。

## 未决取舍

无未决取舍；所有边界、签名与错误码映射均已按已批准 Spec 闭环。
