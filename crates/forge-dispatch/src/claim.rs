//! `claim_step` 领取主路径（design §3.1 第 3、4 段）：内核原子领取（事务内装配并发上限
//! 谓词），成功后短事务记 `attempt.claimed` 与 `progress`；达到并发上限回执给出占用者
//! 与 worker 启停事实。处置 / 编排门 / 待裁决判定由后续切片接入，其回执形状在本文件
//! 定义为单源渲染 `render_claim_receipt` 的数据载体。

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
    pub title: String,
    /// 任务卡指定的专家（缺席 = 改派通用 worker）。
    pub expert: Option<String>,
}

/// 执行中占用者：任务键、已进行时长与 worker 启停事实（达并发上限回执的构成）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusyTask {
    pub task_id: String,
    pub slug: String,
    pub local_id: Option<String>,
    pub busy_secs: i64,
    pub worker_started: bool,
    pub exited_without_submit: bool,
}

#[derive(Debug, Clone)]
pub struct TriageRequiredReceipt {
    pub task_id: String,
    pub slug: String,
    pub local_id: String,
    pub blocked_reason: String,
    pub attempts_used: u32,
    pub attempts_limit: u32,
    pub fix_chain_remaining: u64,
}

#[derive(Debug, Clone)]
pub struct ScheduleBlockedReceipt {
    pub slug: String,
    pub reason_code: String,
    pub reason: String,
    pub current_head: String,
    pub chain: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct EscalationItem {
    pub kind: String,
    pub task_key: String,
    pub detail: String,
    pub opened_at: String,
}

#[derive(Debug, Clone)]
pub enum ClaimReceipt {
    Claimed(ClaimedReceipt),
    TriageRequired(TriageRequiredReceipt),
    TriageInProgress {
        slug: String,
        local_id: String,
        analyst_dispatched: bool,
    },
    ConcurrencyLimitReached {
        busy: Vec<BusyTask>,
    },
    ScheduleBlocked(ScheduleBlockedReceipt),
    AwaitingHuman {
        items: Vec<EscalationItem>,
    },
    NoClaimableTasks {
        slug: String,
        review_pending: Vec<String>,
    },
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

#[derive(Deserialize)]
struct WorkerStoppedPayload {
    exited_without_submit: bool,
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
    // 判定序第 4 步：名额预检先于领取判定（池空而名额被占也回执达到并发上限）；
    // 事务内的并发上限谓词仍是原子防线。
    if in_progress_count(conn, project_key, slug)? >= CONCURRENCY_LIMIT {
        return Ok(ClaimReceipt::ConcurrencyLimitReached {
            busy: busy_tasks(conn, clock, input)?,
        });
    }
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
        Err(TaskError::NoClaimableTask { .. }) => Ok(ClaimReceipt::NoClaimableTasks {
            slug: input.slug.to_owned(),
            review_pending: review_pending(conn, input.project_key, input.slug)?,
        }),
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
    let (title, expert) = task_identity(conn, input.project_key, &outcome.task_id)?;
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
            expert: expert.clone(),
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
        title,
        expert,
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

/// 并发名额占用数：容器内 `task_status = 'in_progress'` 的行数（计数是行数不是计数器）。
fn in_progress_count(
    conn: &Connection,
    project_key: &str,
    slug: &str,
) -> Result<u32, DispatchError> {
    let count = conn.query_row(
        "SELECT COUNT(*) FROM task_tasks \
         WHERE project_key = ?1 AND slug = ?2 AND task_status = 'in_progress'",
        params![project_key, slug],
        |row| row.get::<_, i64>(0),
    )?;
    Ok(u32::try_from(count).unwrap_or(u32::MAX))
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

/// 收尾待复核清单：容器内已完成且带判据的任务 local_id
/// （复核波次折叠接入前以任务现态为准，落账后由 review_task_ac 面收敛）。
fn review_pending(
    conn: &Connection,
    project_key: &str,
    slug: &str,
) -> Result<Vec<String>, DispatchError> {
    let mut statement = conn.prepare(
        "SELECT local_id FROM task_tasks \
         WHERE project_key = ?1 AND slug = ?2 AND task_status = 'completed' \
           AND ac_json IS NOT NULL AND ac_json != '' AND ac_json != '[]' \
         ORDER BY local_id",
    )?;
    let rows = statement
        .query_map(params![project_key, slug], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// 达到并发上限的占用者清单：折叠容器 `attempt` 流取当前执行尝试并交叉核对内核现态；
/// 已进行时长按领取时间与当前时钟的差值计，worker 启停事实取同尝试的事件流。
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
            worker_started: events.iter().any(|event| {
                event.entity_id.as_deref() == Some(record.attempt_id.as_str())
                    && event.event_type == EventType::AttemptWorkerStarted
            }),
            exited_without_submit: events
                .iter()
                .filter(|event| {
                    event.entity_id.as_deref() == Some(record.attempt_id.as_str())
                        && event.event_type == EventType::AttemptWorkerStopped
                })
                .filter_map(|event| {
                    serde_json::from_str::<WorkerStoppedPayload>(&event.payload_json).ok()
                })
                .any(|payload| payload.exited_without_submit),
        }
    })
    .collect();
    Ok(busy)
}

fn task_identity(
    conn: &Connection,
    project_key: &str,
    task_id: &str,
) -> Result<(String, Option<String>), DispatchError> {
    conn.query_row(
        "SELECT title, expert FROM task_tasks WHERE project_key = ?1 AND id = ?2",
        params![project_key, task_id],
        |row| {
            let expert: Option<String> = row.get(1)?;
            Ok((
                row.get::<_, String>(0)?,
                expert.filter(|expert| !expert.is_empty()),
            ))
        },
    )
    .map_err(DispatchError::from)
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
