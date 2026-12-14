//! `claim_step` 六步判定序（spec 2.2）：0 超时未启动退回、1 待裁决、2 编排门、3 处置分支
//! （由后续切片接入同一次序）、4 并发上限、5 领取（run 绑定 + `attempt.claimed` + `progress`
//! 短事务）、6 无任务收尾。
//!
//! 回执形状在本文件定义为单源渲染 `render_claim_receipt` 的数据载体。

use std::collections::HashMap;

use chrono::DateTime;
use forge_infra::ports::Clock;
use forge_task::checkpoints::{
    AppendCheckpointInput, CheckpointMark, CheckpointSnapshots, append_checkpoint, list_checkpoints,
};
use forge_task::claim::{ClaimInput, ClaimPredicate, ReleaseClaimInput, claim, release_claim};
use forge_task::errors::TaskError;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::attempts::{AttemptClaimedPayload, attempt_seq, executing, fold};
use crate::concurrency::{CONCURRENCY_LIMIT, concurrency_predicate};
use crate::errors::DispatchError;
use crate::events::{DispatchAppend, EventLog, EventType, ProgressScenario, Stream};
use crate::runs::RunLog;
use crate::schedule::{GateRejection, check_gate, fold as fold_schedule};

/// 领取后无匹配 worker 启动信号的退回阈值（秒）：超过即在下一次步进经内核认领退回。
const START_TIMEOUT_SECS: i64 = 7200;
const RELEASE_REASON: &str = "dispatch_timeout";
const NO_TASK_CLOSE_REASON: &str = "no_claimable_tasks";

/// 受阻三类待裁决：任务离开受阻态即解除（design 2.4 第 5 条）。
const BLOCKED_KINDS: [&str; 3] = ["triage_over_limit", "escalated", "triage_replay_failed"];
/// 提交分支校验转移失败的待裁决：任务离开 `completed` 即解除。
const BRANCH_CHECK_KIND: &str = "branch_check_rollback_failed";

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

#[derive(Deserialize)]
struct EscalationOpenedPayload {
    kind: String,
    task_id: String,
    local_id: String,
    detail: String,
}

/// 判定序 0–6（处置分支由后续切片在第 3 位接入同一次序）。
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
    release_timed_out_attempts(conn, clock, input)?;
    if let Some(items) = open_escalations(conn, clock, input)? {
        return Ok(ClaimReceipt::AwaitingHuman { items });
    }
    if let Some(receipt) = schedule_gate(conn, clock, input)? {
        return Ok(ClaimReceipt::ScheduleBlocked(receipt));
    }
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
        Err(TaskError::NoClaimableTask { .. }) => close_drained_container(conn, clock, input),
        Err(TaskError::ClaimPredicateRejected { .. }) => {
            Ok(ClaimReceipt::ConcurrencyLimitReached {
                busy: busy_tasks(conn, clock, input)?,
            })
        }
        Err(error) => Err(DispatchError::from(error)),
    }
}

/// 判定序 0：领取后超过阈值仍无匹配 worker 启动信号的当前执行尝试，经内核认领退回
/// （任务回待领取、并发名额释放），同次序内随后的领取立即复用释放的名额。
fn release_timed_out_attempts(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
) -> Result<(), DispatchError> {
    let events = EventLog::new(conn, clock).list_by_scope(
        input.project_key,
        Stream::Attempt,
        Some(input.slug),
    )?;
    let records = fold(&events);
    let now = clock.now();
    let stale = executing(&records, |task_id| {
        task_status(conn, input.project_key, task_id).ok().flatten()
    })
    .into_iter()
    .filter(|record| !record.released)
    .filter(|record| !worker_started(&events, &record.attempt_id))
    .filter(|record| {
        DateTime::parse_from_rfc3339(&record.claimed_at).is_ok_and(|claimed| {
            (now - claimed.with_timezone(&chrono::Utc)).num_seconds() > START_TIMEOUT_SECS
        })
    });
    for record in stale {
        let released = release_claim(
            conn,
            clock,
            &ReleaseClaimInput {
                project_key: input.project_key,
                task_id: &record.claim.task_id,
                reason: RELEASE_REASON,
                session_id: input.session_id,
            },
        )?;
        if released {
            EventLog::new(conn, clock).append(&DispatchAppend {
                project_key: input.project_key.to_owned(),
                slug: Some(input.slug.to_owned()),
                event_type: EventType::AttemptReleased,
                entity_id: Some(record.attempt_id.clone()),
                session_id: Some(input.session_id.to_owned()),
                payload: serde_json::json!({
                    "task_id": record.claim.task_id,
                    "local_id": record.claim.local_id,
                    "reason": RELEASE_REASON,
                }),
            })?;
        }
    }
    Ok(())
}

fn worker_started(events: &[crate::events::DispatchEvent], attempt_id: &str) -> bool {
    events.iter().any(|event| {
        event.entity_id.as_deref() == Some(attempt_id)
            && event.event_type == EventType::AttemptWorkerStarted
    })
}

/// 判定序 1：容器内未解除的待裁决清单（design 2.4 第 5 条按 kind 解除谓词）。
fn open_escalations(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
) -> Result<Option<Vec<EscalationItem>>, DispatchError> {
    let events = EventLog::new(conn, clock).list_by_scope(
        input.project_key,
        Stream::Escalation,
        Some(input.slug),
    )?;
    let open = open_escalations_from(&events, |task_id| {
        task_status(conn, input.project_key, task_id).ok().flatten()
    });
    let items = open
        .into_iter()
        .map(|(event, payload)| EscalationItem {
            kind: payload.kind,
            task_key: format!("{}/{}", input.slug, payload.local_id),
            detail: payload.detail,
            opened_at: event.created_at.clone(),
        })
        .collect::<Vec<_>>();
    Ok((!items.is_empty()).then_some(items))
}

/// 纯折叠：同 `entity_id` 取最新事件，仍为 `escalation.opened` 且未满足解除谓词的即待裁决。
fn open_escalations_from(
    events: &[crate::events::DispatchEvent],
    status_of: impl Fn(&str) -> Option<String>,
) -> Vec<(&crate::events::DispatchEvent, EscalationOpenedPayload)> {
    let mut latest: HashMap<&str, &crate::events::DispatchEvent> = HashMap::new();
    for event in events {
        latest.insert(event.entity_id.as_deref().unwrap_or(""), event);
    }
    let mut open: Vec<_> = latest
        .into_values()
        .filter(|event| event.event_type == EventType::EscalationOpened)
        .filter_map(|event| {
            let payload =
                serde_json::from_str::<EscalationOpenedPayload>(&event.payload_json).ok()?;
            (!escalation_resolved(&payload.kind, status_of(&payload.task_id).as_deref()))
                .then_some((event, payload))
        })
        .collect();
    open.sort_by_key(|(event, _)| event.seq);
    open
}

fn escalation_resolved(kind: &str, status: Option<&str>) -> bool {
    if BLOCKED_KINDS.contains(&kind) {
        status != Some("blocked")
    } else if kind == BRANCH_CHECK_KIND {
        status != Some("completed")
    } else {
        true
    }
}

/// 判定序 2：编排门（schedule.rs 纯函数判定），拒绝时回执指名链头或上一节点。
fn schedule_gate(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
) -> Result<Option<ScheduleBlockedReceipt>, DispatchError> {
    let events =
        EventLog::new(conn, clock).list_by_scope(input.project_key, Stream::Schedule, None)?;
    let state = fold_schedule(&events);
    match check_gate(&state, input.slug) {
        Ok(()) => Ok(None),
        Err(rejection) => Ok(Some(ScheduleBlockedReceipt {
            slug: input.slug.to_owned(),
            reason_code: rejection.code().to_owned(),
            current_head: rejection_head(&rejection).to_owned(),
            reason: gate_rejection_reason(&rejection),
            chain: state.slugs,
        })),
    }
}

fn rejection_head(rejection: &GateRejection) -> &str {
    match rejection {
        GateRejection::NotInSchedule { head }
        | GateRejection::NotHead { head }
        | GateRejection::PrevNotCompleted { head, .. } => head,
    }
}

fn gate_rejection_reason(rejection: &GateRejection) -> String {
    match rejection {
        GateRejection::NotInSchedule { head } => format!("本容器不在编排链内，当前链头是 {head}"),
        GateRejection::PrevNotCompleted { prev, .. } => format!("上一节点 {prev} 尚未收口"),
        GateRejection::NotHead { head } => format!("本容器尚不是链头，当前链头是 {head}"),
    }
}

/// 判定序 5 的状态记录短事务：run 绑定 + `attempt.claimed` + `progress`，同事务原子落盘。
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
    let run_id = RunLog::new(conn, clock).bind_in_open_transaction(
        input.project_key,
        input.slug,
        input.session_id,
    )?;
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
            run_id: Some(run_id),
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

/// 判定序 6：不动任何任务状态——存在未结束运行才写 `run.ended` 解绑；容器内有任务才
/// 幂等记 `first-pass-complete` 检查点；回执由渲染层内联收尾指引。
fn close_drained_container(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
) -> Result<ClaimReceipt, DispatchError> {
    RunLog::new(conn, clock).end_open_run(
        input.project_key,
        input.slug,
        Some(input.session_id),
        NO_TASK_CLOSE_REASON,
    )?;
    if container_task_count(conn, input.project_key, input.slug)? > 0 {
        record_first_pass_complete(conn, clock, input.project_key, input.slug)?;
    }
    Ok(ClaimReceipt::NoClaimableTasks {
        slug: input.slug.to_owned(),
        review_pending: review_pending(conn, input.project_key, input.slug)?,
    })
}

/// 经内核公开写径幂等记 `first-pass-complete`：里程碑唯一预检 + 已存在即跳过（并发竞态下
/// 唯一索引兜底同样收敛为已记录）。
fn record_first_pass_complete(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
) -> Result<(), DispatchError> {
    let recorded = list_checkpoints(conn, project_key, slug)?
        .iter()
        .any(|checkpoint| checkpoint.mark == CheckpointMark::FirstPassComplete);
    if recorded {
        return Ok(());
    }
    let snapshots = CheckpointSnapshots {
        tasks_total: container_task_count(conn, project_key, slug)?,
        commits_total: 0,
        fixes_total: 0,
        evidence_debts_total: 0,
    };
    let outcome = append_checkpoint(
        conn,
        clock,
        &AppendCheckpointInput {
            project_key,
            slug,
            mark: CheckpointMark::FirstPassComplete,
            wave_seq: None,
            base_commit_hash: "",
            snapshots,
        },
    );
    match outcome {
        Ok(_) | Err(TaskError::CheckpointAlreadyExists { .. }) => Ok(()),
        Err(error) => Err(DispatchError::from(error)),
    }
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

fn container_task_count(
    conn: &Connection,
    project_key: &str,
    slug: &str,
) -> Result<u64, DispatchError> {
    let count = conn.query_row(
        "SELECT COUNT(*) FROM task_tasks WHERE project_key = ?1 AND slug = ?2",
        params![project_key, slug],
        |row| row.get::<_, i64>(0),
    )?;
    Ok(u64::try_from(count).unwrap_or(u64::MAX))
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
            worker_started: worker_started(&events, &record.attempt_id),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{DispatchEvent, Stream};

    fn escalation_opened(
        seq: i64,
        entity_id: &str,
        kind: &str,
        task_id: &str,
        local_id: &str,
    ) -> DispatchEvent {
        DispatchEvent {
            seq,
            id: String::new(),
            project_key: "p".to_owned(),
            slug: Some("s".to_owned()),
            stream: Stream::Escalation,
            event_type: EventType::EscalationOpened,
            entity_id: Some(entity_id.to_owned()),
            session_id: None,
            payload_json: serde_json::json!({
                "kind": kind,
                "task_id": task_id,
                "local_id": local_id,
                "detail": "明细"
            })
            .to_string(),
            created_at: "2026-06-01T08:00:00.000Z".to_owned(),
        }
    }

    fn resolved(seq: i64, entity_id: &str, kind: &str, task_id: &str) -> DispatchEvent {
        DispatchEvent {
            seq,
            id: String::new(),
            project_key: "p".to_owned(),
            slug: Some("s".to_owned()),
            stream: Stream::Escalation,
            event_type: EventType::EscalationResolved,
            entity_id: Some(entity_id.to_owned()),
            session_id: None,
            payload_json: serde_json::json!({
                "kind": kind,
                "task_id": task_id,
                "local_id": "01",
                "reason": "解除"
            })
            .to_string(),
            created_at: "2026-06-01T09:00:00.000Z".to_owned(),
        }
    }

    #[test]
    fn blocked_kinds_release_when_the_task_leaves_blocked() {
        let events = [escalation_opened(1, "k:t1", "escalated", "t1", "01")];
        assert_eq!(
            open_escalations_from(&events, |_| Some("blocked".to_owned())).len(),
            1
        );
        assert!(open_escalations_from(&events, |_| Some("pending".to_owned())).is_empty());
    }

    #[test]
    fn branch_check_kind_releases_when_the_task_leaves_completed() {
        let events = [escalation_opened(
            1,
            "k:t1",
            "branch_check_rollback_failed",
            "t1",
            "01",
        )];
        assert_eq!(
            open_escalations_from(&events, |_| Some("completed".to_owned())).len(),
            1
        );
        assert!(open_escalations_from(&events, |_| Some("pending".to_owned())).is_empty());
    }

    #[test]
    fn a_later_resolved_event_closes_the_escalation_and_missing_tasks_resolve() {
        let events = [
            escalation_opened(1, "k:t1", "escalated", "t1", "01"),
            resolved(2, "k:t1", "escalated", "t1"),
            escalation_opened(3, "k:t2", "escalated", "t2", "02"),
        ];
        let open = open_escalations_from(&events, |_| None);
        assert_eq!(open.len(), 0);
    }

    #[test]
    fn unresolved_escalations_are_sorted_by_seq() {
        let events = [
            escalation_opened(1, "k:t1", "triage_over_limit", "t1", "01"),
            escalation_opened(2, "k:t2", "escalated", "t2", "02"),
        ];
        let open = open_escalations_from(&events, |_| Some("blocked".to_owned()));
        assert_eq!(open.len(), 2);
        assert!(open[0].0.seq < open[1].0.seq);
    }
}
