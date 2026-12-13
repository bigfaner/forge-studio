//! 领取决词的原子领取写入点：事务内复读状态 → 程序面双键校验 → 前置终态守卫（未满足清单回报）→ 按状态条件更新，单事务全成全败。
//!
//! 事务取 IMMEDIATE 行为：并发领取在 BEGIN 上串行化，输者复读到 in_progress 即被双键校验拒掉。

use chrono::SecondsFormat;
use forge_infra::ports::Clock;
use rusqlite::{Connection, TransactionBehavior, params};

use crate::errors::{PrerequisiteUnmet, TaskError};
use crate::machines::{TaskAction, TaskStatus, machines};
use crate::repos::TaskRepo;

pub struct ClaimInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    pub local_id: &'a str,
    /// 调度域交来的前置谓词（工人槽由它表达）：领取事务内、条件更新之前执行，只读不改库。
    pub predicate: Option<&'a (dyn Fn() -> bool + Send + Sync)>,
}

impl std::fmt::Debug for ClaimInput<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClaimInput")
            .field("project_key", &self.project_key)
            .field("slug", &self.slug)
            .field("local_id", &self.local_id)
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
    let task_id = repo
        .container_task_id(input.project_key, input.slug, input.local_id)?
        .ok_or_else(|| TaskError::TaskNotFound {
            project_key: input.project_key.to_owned(),
            task_id: input.local_id.to_owned(),
        })?;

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
    tx.commit()?;

    Ok(ClaimOutcome {
        task_id,
        slug: input.slug.to_owned(),
        local_id: input.local_id.to_owned(),
        from_status: from,
    })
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
