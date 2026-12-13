//! 领取决词的原子领取写入点：事务内复读状态 → 程序面双键校验 → 前置终态守卫（未满足清单回报）→
//! 按状态条件更新 + claim 记录（actor `plugin-tool`、循环来源 0、会话号由调度域给），单事务全成全败；
//! 认领退回 `release_claim` 只对仍处于进行中的行生效，条件更新回待领取。并发领取经 IMMEDIATE 事务
//! 在 BEGIN 上串行化，输者复读到 in_progress 即被双键校验拒掉。

use chrono::SecondsFormat;
use forge_infra::ports::Clock;
use rusqlite::{Connection, TransactionBehavior, params};

use crate::audit::{AuditActor, AuditAppend, TaskRecordRepo};
use crate::errors::{PrerequisiteUnmet, TaskError};
use crate::machines::{TaskAction, TaskStatus, machines};
use crate::repos::TaskRepo;

pub struct ClaimInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    /// 显式自然键领取；缺席 = 盲选：容器内按 2.6 选取序定卡（已中断最早 → 最近终态的就绪
    /// 直接后继 → 就绪池按修复卡优先、优先级、创建序）。
    pub local_id: Option<&'a str>,
    /// 调度域给的派发会话号：领取记录落 session_id。
    pub session_id: &'a str,
    /// 调度域交来的前置谓词（工人槽由它表达）：领取事务内、条件更新之前执行，只读不改库。
    pub predicate: Option<&'a (dyn Fn() -> bool + Send + Sync)>,
}

impl std::fmt::Debug for ClaimInput<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClaimInput")
            .field("project_key", &self.project_key)
            .field("slug", &self.slug)
            .field("local_id", &self.local_id)
            .field("session_id", &self.session_id)
            .field("predicate", &self.predicate.is_some())
            .finish()
    }
}

#[derive(Debug)]
pub struct ClaimOutcome {
    pub task_id: String,
    pub slug: String,
    pub local_id: String,
    pub from_status: TaskStatus,
}

pub fn claim(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &ClaimInput<'_>,
) -> Result<ClaimOutcome, TaskError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let repo = TaskRepo::new(&tx);
    let task_id = match input.local_id {
        Some(local_id) => repo
            .container_task_id(input.project_key, input.slug, local_id)?
            .ok_or_else(|| TaskError::TaskNotFound {
                project_key: input.project_key.to_owned(),
                task_id: local_id.to_owned(),
            })?,
        None => select_claimable(&repo, input.project_key, input.slug)?.ok_or_else(|| {
            TaskError::NoClaimableTask {
                project_key: input.project_key.to_owned(),
                slug: input.slug.to_owned(),
            }
        })?,
    };

    let stored = repo
        .status_of(input.project_key, &task_id)?
        .ok_or_else(|| TaskError::TaskNotFound {
            project_key: input.project_key.to_owned(),
            task_id: task_id.clone(),
        })?;
    let from = parse_status(&stored)?;

    machines()
        .program()
        .assert_transition(from, TaskStatus::InProgress)
        .map_err(|_| TaskError::InvalidTransition {
            from: from.as_str().to_owned(),
            to: TaskStatus::InProgress.as_str().to_owned(),
            face: "program",
        })?;
    if !machines().is_action_allowed(from, TaskStatus::InProgress, TaskAction::ClaimTask) {
        return Err(TaskError::ActionNotAllowed {
            action: TaskAction::ClaimTask.as_str().to_owned(),
            from: from.as_str().to_owned(),
            to: TaskStatus::InProgress.as_str().to_owned(),
        });
    }

    let unmet = unmet_prerequisites(&tx, &task_id)?;
    if !unmet.is_empty() {
        return Err(TaskError::DependenciesUnmet { task_id, unmet });
    }

    if let Some(predicate) = input.predicate
        && !predicate()
    {
        return Err(TaskError::InvalidTransition {
            from: from.as_str().to_owned(),
            to: TaskStatus::InProgress.as_str().to_owned(),
            face: "program",
        });
    }

    let now = clock.now().to_rfc3339_opts(SecondsFormat::Millis, true);
    let changed = tx.execute(
        "UPDATE task_tasks SET task_status = ?1, updated_at = ?2 \
         WHERE id = ?3 AND project_key = ?4 AND task_status = ?5",
        params![
            TaskStatus::InProgress.as_str(),
            now,
            task_id,
            input.project_key,
            from.as_str()
        ],
    )?;
    if changed == 0 {
        return Err(TaskError::InvalidTransition {
            from: from.as_str().to_owned(),
            to: TaskStatus::InProgress.as_str().to_owned(),
            face: "program",
        });
    }
    let local_id = repo
        .local_id_of(&task_id)?
        .ok_or_else(|| TaskError::TaskNotFound {
            project_key: input.project_key.to_owned(),
            task_id: task_id.clone(),
        })?;
    TaskRecordRepo::new(&tx, clock).append(&AuditAppend {
        task_id: &task_id,
        verb: "claim",
        from_status: Some(from.as_str()),
        to_status: Some(TaskStatus::InProgress.as_str()),
        note: None,
        payload_json: None,
        dispatch_digest: None,
        loop_sourced: false,
        actor: AuditActor::PluginTool,
        session_id: Some(input.session_id),
    })?;
    tx.execute(
        "INSERT OR IGNORE INTO task_session_links (id, task_id, session_id, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?4)",
        params![crate::new_id(), task_id, input.session_id, now],
    )?;
    tx.commit()?;

    Ok(ClaimOutcome {
        task_id,
        slug: input.slug.to_owned(),
        local_id,
        from_status: from,
    })
}

#[derive(Debug)]
pub struct ReleaseClaimInput<'a> {
    pub project_key: &'a str,
    pub task_id: &'a str,
    pub reason: &'a str,
    pub session_id: &'a str,
}

/// 认领退回（spawn 未启动释放）：只对仍处于进行中的行生效，回排待领取；
/// 已离开进行中的行 = 幂等 no-op（false，零写入）。转移与 transition 记录同事务。
pub fn release_claim(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &ReleaseClaimInput<'_>,
) -> Result<bool, TaskError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let repo = TaskRepo::new(&tx);
    let stored = repo
        .status_of(input.project_key, input.task_id)?
        .ok_or_else(|| TaskError::TaskNotFound {
            project_key: input.project_key.to_owned(),
            task_id: input.task_id.to_owned(),
        })?;
    if stored != TaskStatus::InProgress.as_str() {
        return Ok(false);
    }
    if !machines().is_action_allowed(
        TaskStatus::InProgress,
        TaskStatus::Pending,
        TaskAction::ReleaseClaimedTask,
    ) {
        return Err(TaskError::ActionNotAllowed {
            action: TaskAction::ReleaseClaimedTask.as_str().to_owned(),
            from: TaskStatus::InProgress.as_str().to_owned(),
            to: TaskStatus::Pending.as_str().to_owned(),
        });
    }
    let now = clock.now().to_rfc3339_opts(SecondsFormat::Millis, true);
    let changed = tx.execute(
        "UPDATE task_tasks SET task_status = ?1, updated_at = ?2 \
         WHERE id = ?3 AND project_key = ?4 AND task_status = ?5",
        params![
            TaskStatus::Pending.as_str(),
            now,
            input.task_id,
            input.project_key,
            TaskStatus::InProgress.as_str()
        ],
    )?;
    if changed == 0 {
        return Ok(false);
    }
    TaskRecordRepo::new(&tx, clock).append(&AuditAppend {
        task_id: input.task_id,
        verb: "transition",
        from_status: Some(TaskStatus::InProgress.as_str()),
        to_status: Some(TaskStatus::Pending.as_str()),
        note: Some(input.reason),
        payload_json: None,
        dispatch_digest: None,
        loop_sourced: false,
        actor: AuditActor::Core,
        session_id: Some(input.session_id),
    })?;
    tx.commit()?;
    Ok(true)
}

/// 2.6 选取序：已中断最早优先（裁决 11）→ 最近终态的就绪直接后继 → 就绪池按修复卡、优先级、创建序。
fn select_claimable(
    repo: &TaskRepo<'_>,
    project_key: &str,
    slug: &str,
) -> Result<Option<String>, TaskError> {
    if let Some(interrupted) = repo.earliest_interrupted(project_key, slug)? {
        return Ok(Some(interrupted));
    }
    if let Some(anchor) = repo.latest_terminal_anchor(project_key, slug)?
        && let Some(successor) = repo.ready_successor_of(project_key, slug, &anchor)?
    {
        return Ok(Some(successor));
    }
    repo.ready_pool_pick(project_key, slug)
}

/// 前置终态守卫：前置全 ∈ {completed, skipped} 才放行，否则回报未满足清单。
fn unmet_prerequisites(
    conn: &Connection,
    task_id: &str,
) -> Result<Vec<PrerequisiteUnmet>, TaskError> {
    let mut statement = conn.prepare(
        "SELECT t.slug, t.local_id, t.task_status \
         FROM task_edges e JOIN task_tasks t ON t.id = e.prerequisite_id \
         WHERE e.task_id = ?1 AND t.task_status NOT IN ('completed', 'skipped') \
         ORDER BY t.slug, t.local_id",
    )?;
    let rows = statement.query_map(params![task_id], |row| {
        Ok(PrerequisiteUnmet {
            slug: row.get(0)?,
            local_id: row.get(1)?,
            task_status: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn parse_status(value: &str) -> Result<TaskStatus, TaskError> {
    TaskStatus::all()
        .into_iter()
        .find(|status| status.as_str() == value)
        .ok_or_else(|| TaskError::InvalidStoredStatus(value.to_owned()))
}
