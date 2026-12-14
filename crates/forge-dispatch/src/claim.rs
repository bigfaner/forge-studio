//! `claim_step` 领取主路径（design §3.1 第 3、4 段）：内核原子领取（事务内装配并发上限
//! 谓词），成功后短事务在 `dispatch_events` 记 `attempt.claimed` 与 `progress`；
//! 达到并发上限回执给出执行中任务键与已进行时长。

use chrono::DateTime;
use forge_infra::ports::Clock;
use forge_task::claim::{ClaimInput, ClaimPredicate, claim};
use forge_task::errors::TaskError;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::attempts::{AttemptClaimedPayload, attempt_seq, executing, fold};
use crate::concurrency::{CONCURRENCY_LIMIT, concurrency_predicate};
use crate::errors::DispatchError;
use crate::events::{DispatchAppend, EventLog, EventType, ProgressScenario, Stream};

#[derive(Debug, Clone)]
pub struct ClaimStepInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    /// 带 agent 前缀的会话号（`claude-code:` / `agy:`），由 hook 注入。
    pub session_id: &'a str,
}

#[derive(Debug, Clone)]
pub struct ClaimedReceipt {
    pub task_id: String,
    pub slug: String,
    pub local_id: String,
    pub attempt_id: String,
    pub attempt_seq: u32,
    /// 续接标记：容器内该任务此前已有尝试（最早的已中断任务优先续接）。
    pub resumed: bool,
}

/// 执行中占用者：任务键与已进行时长（达并发上限回执的构成）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusyTask {
    pub task_id: String,
    pub slug: String,
    pub local_id: Option<String>,
    pub busy_secs: i64,
}

#[derive(Debug, Clone)]
pub enum ClaimReceipt {
    Claimed(ClaimedReceipt),
    ConcurrencyLimitReached { busy: Vec<BusyTask> },
    NoClaimableTasks,
}

#[derive(Serialize, Deserialize)]
struct ProgressCounts {
    pending: u32,
    in_progress: u32,
    completed: u32,
    blocked: u32,
}

#[derive(Serialize, Deserialize)]
struct ProgressPayload {
    verb: String,
    status: String,
    local_id: Option<String>,
    counts: ProgressCounts,
}

/// 盲选领取一步：六步判定序中「领取 + 状态记录」两段；前置判定（待裁决、编排门、处置、
/// 超时回收）由调用方在进入本函数前完成。
pub fn claim_step(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
) -> Result<ClaimReceipt, DispatchError> {
    let ClaimStepInput {
        project_key,
        slug,
        session_id,
    } = *input;
    let predicate =
        concurrency_predicate(project_key.to_owned(), slug.to_owned(), CONCURRENCY_LIMIT);
    let kernel_input = ClaimInput {
        project_key,
        slug,
        local_id: None,
        session_id,
        predicate: Some(&predicate as &ClaimPredicate),
    };
    match claim(conn, clock, &kernel_input) {
        Ok(outcome) => {
            let claimed = record_attempt(conn, clock, input, &outcome)?;
            Ok(ClaimReceipt::Claimed(claimed))
        }
        Err(TaskError::NoClaimableTask { .. }) => Ok(ClaimReceipt::NoClaimableTasks),
        Err(TaskError::ClaimPredicateRejected { .. }) => {
            Ok(ClaimReceipt::ConcurrencyLimitReached {
                busy: busy_tasks(conn, clock, input)?,
            })
        }
        Err(error) => Err(DispatchError::from(error)),
    }
}

/// 状态记录短事务：`attempt.claimed` + `progress`，同事务原子落盘。
fn record_attempt(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
    outcome: &forge_task::claim::ClaimOutcome,
) -> Result<ClaimedReceipt, DispatchError> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let result = record_attempt_in_open_transaction(conn, clock, input, outcome);
    match result {
        Ok(receipt) => {
            conn.execute_batch("COMMIT")?;
            Ok(receipt)
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

fn record_attempt_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
    outcome: &forge_task::claim::ClaimOutcome,
) -> Result<ClaimedReceipt, DispatchError> {
    let log = EventLog::new(conn, clock);
    let attempt_events = log.list_by_scope(input.project_key, Stream::Attempt, Some(input.slug))?;
    let seq = attempt_seq(&attempt_events, &outcome.task_id);
    let resumed = seq > 1;
    let attempt_id = uuid::Uuid::new_v4().to_string();
    log.append_in_open_transaction(&DispatchAppend {
        project_key: input.project_key.to_owned(),
        slug: Some(input.slug.to_owned()),
        event_type: EventType::AttemptClaimed,
        entity_id: Some(attempt_id.clone()),
        session_id: Some(input.session_id.to_owned()),
        payload: serde_json::to_value(AttemptClaimedPayload {
            run_id: open_run_id(conn, clock, input)?,
            task_id: outcome.task_id.clone(),
            local_id: outcome.local_id.clone(),
            attempt_seq: seq,
            expert: None,
        })?,
    })?;
    let scenario = if resumed {
        ProgressScenario::ClaimInterrupted
    } else {
        ProgressScenario::ClaimNew
    };
    log.append_in_open_transaction(&DispatchAppend {
        project_key: input.project_key.to_owned(),
        slug: Some(input.slug.to_owned()),
        event_type: EventType::Progress(scenario),
        entity_id: Some(outcome.task_id.clone()),
        session_id: Some(input.session_id.to_owned()),
        payload: serde_json::to_value(ProgressPayload {
            verb: scenario.as_str().to_owned(),
            status: "in_progress".to_owned(),
            local_id: Some(outcome.local_id.clone()),
            counts: container_counts(conn, input.project_key, input.slug)?,
        })?,
    })?;
    Ok(ClaimedReceipt {
        task_id: outcome.task_id.clone(),
        slug: outcome.slug.clone(),
        local_id: outcome.local_id.clone(),
        attempt_id,
        attempt_seq: seq,
        resumed,
    })
}

/// 当前开启的运行：`run.opened` 起、未逢 `run.ended` 止；从未开启过运行时缺席。
fn open_run_id(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
) -> Result<Option<String>, DispatchError> {
    let log = EventLog::new(conn, clock);
    let run_events = log.list_by_scope(input.project_key, Stream::Run, Some(input.slug))?;
    let mut run_id = None;
    for event in &run_events {
        match event.event_type {
            EventType::RunOpened => run_id.clone_from(&event.entity_id),
            EventType::RunEnded => run_id = None,
            _ => {}
        }
    }
    Ok(run_id)
}

fn container_counts(
    conn: &Connection,
    project_key: &str,
    slug: &str,
) -> Result<ProgressCounts, DispatchError> {
    let counts = conn.query_row(
        "SELECT \
           COALESCE(SUM(task_status = 'pending'), 0), \
           COALESCE(SUM(task_status = 'in_progress'), 0), \
           COALESCE(SUM(task_status = 'completed'), 0), \
           COALESCE(SUM(task_status = 'blocked'), 0) \
         FROM task_tasks WHERE project_key = ?1 AND slug = ?2",
        params![project_key, slug],
        |row| {
            Ok(ProgressCounts {
                pending: u32_col(row, 0)?,
                in_progress: u32_col(row, 1)?,
                completed: u32_col(row, 2)?,
                blocked: u32_col(row, 3)?,
            })
        },
    )?;
    Ok(counts)
}

/// 达到并发上限的占用者清单：折叠容器 `attempt` 流取当前执行尝试，交叉核对内核现态，
/// 已进行时长按领取时间与当前时钟的差值计。
fn busy_tasks(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
) -> Result<Vec<BusyTask>, DispatchError> {
    let log = EventLog::new(conn, clock);
    let events = log.list_by_scope(input.project_key, Stream::Attempt, Some(input.slug))?;
    let now = clock.now();
    let busy = executing(&fold(&events), |task_id| {
        task_status(conn, input.project_key, task_id).ok().flatten()
    })
    .into_iter()
    .map(|record| {
        let busy_secs = DateTime::parse_from_rfc3339(&record.claimed_at).map_or(0, |claimed| {
            (now - claimed.with_timezone(&chrono::Utc)).num_seconds()
        });
        BusyTask {
            task_id: record.claim.task_id.clone(),
            slug: input.slug.to_owned(),
            local_id: Some(record.claim.local_id.clone()),
            busy_secs,
        }
    })
    .collect();
    Ok(busy)
}

fn u32_col(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<u32> {
    Ok(u32::try_from(row.get::<_, i64>(index)?).unwrap_or(u32::MAX))
}

fn task_status(
    conn: &Connection,
    project_key: &str,
    task_id: &str,
) -> Result<Option<String>, rusqlite::Error> {
    conn.query_row(
        "SELECT task_status FROM task_tasks WHERE project_key = ?1 AND id = ?2",
        params![project_key, task_id],
        |row| row.get::<_, String>(0),
    )
    .map(Some)
    .or_else(|error| {
        if error == rusqlite::Error::QueryReturnedNoRows {
            Ok(None)
        } else {
            Err(error)
        }
    })
}
