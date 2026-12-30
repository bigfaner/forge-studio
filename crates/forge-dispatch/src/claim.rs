//! `claim_step` 六步判定序（spec 2.2）：0 超时未启动退回、1 待裁决、2 编排门、3 处置分支
//! （由后续切片接入同一次序）、4 并发上限、5 领取（run 绑定 + `attempt.claimed` + `progress`
//! 短事务）、6 无任务收尾。
//!
//! 回执形状在本文件定义为单源渲染 `render_claim_receipt` 的数据载体。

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
use crate::escalations::fold_open;
use crate::events::{DispatchAppend, DispatchEvent, EventLog, EventType, ProgressScenario, Stream};
use crate::runs::RunLog;
use crate::schedule::{MultiGateRejection, check_gate_multi, fold_schedules};
use crate::triage::triage_branch;

/// 领取后无匹配 worker 启动信号的退回阈值（秒）：超过即在下一次步进经内核认领退回。
const START_TIMEOUT_SECS: i64 = 7200;
const RELEASE_REASON: &str = "dispatch_timeout";
const LEFT_IN_PROGRESS_REASON: &str = "task_left_in_progress";
const NO_TASK_CLOSE_REASON: &str = "no_claimable_tasks";

#[derive(Debug, Clone)]
pub struct ClaimStepInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    /// 规范会话号：带 agent 前缀（`claude-code:` / `agy:`），由调用方经 `session_identity::qualify` 换号后传入。
    pub session_id: &'a str,
    pub worktree: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq)]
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
    /// 联动等后置处理的 fail-soft 诊断（不影响已生效的领取）。
    pub diagnostics: Vec<String>,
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

#[derive(Debug, Clone, PartialEq)]
pub struct TriageRequiredReceipt {
    pub task_id: String,
    pub slug: String,
    pub local_id: String,
    pub blocked_reason: String,
    pub attempts_used: u32,
    pub attempts_limit: u32,
    pub fix_chain_remaining: u64,
    pub direct_triage: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScheduleBlockedReceipt {
    pub chain_id: String,
    pub slug: String,
    pub reason_code: String,
    pub reason: String,
    pub current_head: String,
    pub chain: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EscalationItem {
    pub kind: String,
    pub task_key: String,
    pub detail: String,
    pub opened_at: String,
}

#[derive(Debug, Clone, PartialEq)]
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
pub(crate) struct ProgressCounts {
    pub pending: u32,
    pub in_progress: u32,
    pub completed: u32,
    pub blocked: u32,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct ProgressPayload {
    pub verb: String,
    pub status: String,
    pub local_id: Option<String>,
    pub counts: ProgressCounts,
}

#[derive(Deserialize)]
struct WorkerStoppedPayload {
    exited_without_submit: bool,
}

/// 判定序 0–6（处置分支见 triage.rs）。
pub fn claim_step(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
) -> Result<ClaimReceipt, DispatchError> {
    let ClaimStepInput {
        project_key,
        slug,
        session_id,
        ..
    } = *input;
    release_timed_out_attempts(conn, clock, input)?;
    if let Some(items) = open_escalations(conn, clock, input)? {
        return Ok(ClaimReceipt::AwaitingHuman { items });
    }
    if let Some(receipt) = schedule_gate(conn, clock, input)? {
        return Ok(ClaimReceipt::ScheduleBlocked(receipt));
    }
    // 判定序第 3 步：受阻且无活后继 → 缓存重放 / 处置进行中 / 发起处置；返回 None 时继续判定序。
    if let Some(receipt) = triage_branch(conn, clock, input)? {
        return Ok(receipt);
    }
    // 判定序第 4 步：名额预检先于领取判定（池空而名额被占也回执达到并发上限）；
    // 事务内的并发上限谓词仍是原子防线。
    if in_progress_count(conn, project_key, slug)? >= CONCURRENCY_LIMIT {
        reattach_detached_owner(conn, clock, input)?;
        conn.execute_batch("BEGIN")?;
        let busy = busy_tasks(conn, clock, input);
        conn.execute_batch("COMMIT")?;
        return Ok(ClaimReceipt::ConcurrencyLimitReached { busy: busy? });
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
            let mut claimed = record_attempt(conn, clock, input, &outcome)?;
            link_first_claim(conn, clock, input, &mut claimed);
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

/// 首次领取联动（裁决 28）：失败不影响已生效的领取，只进回执诊断。
fn link_first_claim(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
    claimed: &mut ClaimedReceipt,
) {
    let is_first_claim = EventLog::new(conn, clock)
        .list_by_scope(input.project_key, Stream::Attempt, Some(input.slug))
        .map_or(0, |events| {
            events
                .iter()
                .filter(|event| event.event_type == EventType::AttemptClaimed)
                .count()
        })
        == 1;
    if !is_first_claim {
        return;
    }
    match crate::linkage::ensure_spec_in_progress(conn, clock, input.project_key, input.slug) {
        Ok(Some((from, to))) => {
            claimed
                .diagnostics
                .push(format!("[spec-linkage] spec {from} → {to}（容器首次领取）"));
        }
        Ok(None) => {}
        Err(error) => claimed
            .diagnostics
            .push(format!("[{}] {error}", error.code())),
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

fn worker_started(events: &[DispatchEvent], attempt_id: &str) -> bool {
    events.iter().any(|event| {
        event.entity_id.as_deref() == Some(attempt_id)
            && event.event_type == EventType::AttemptWorkerStarted
    })
}

/// 解绑重连例外（裁决 53）：容器因 `stop_task_loop` 无活跃驱动且执行中尝试
/// 归属本会话尚未启动时，重绑活跃驱动；回执仍是达到并发上限。
fn reattach_detached_owner(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
) -> Result<(), DispatchError> {
    let events = EventLog::new(conn, clock).list_by_scope(
        input.project_key,
        Stream::Attempt,
        Some(input.slug),
    )?;
    let owned_unstarted = executing(&fold(&events), |task_id| {
        task_status(conn, input.project_key, task_id).ok().flatten()
    })
    .into_iter()
    .any(|record| {
        record.session_id.as_deref() == Some(input.session_id)
            && !worker_started(&events, &record.attempt_id)
    });
    if owned_unstarted {
        RunLog::new(conn, clock).reattach_if_detached(
            input.project_key,
            input.slug,
            input.session_id,
        )?;
    }
    Ok(())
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
    let open = fold_open(&events, &|task_id| {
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

/// 判定序 2：编排门（schedule.rs 纯函数判定），拒绝时回执指名链头或上一节点。
fn schedule_gate(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
) -> Result<Option<ScheduleBlockedReceipt>, DispatchError> {
    let events =
        EventLog::new(conn, clock).list_by_scope(input.project_key, Stream::Schedule, None)?;
    let state = fold_schedules(&events);
    match check_gate_multi(&state, input.slug) {
        Ok(()) => Ok(None),
        Err(rejection) => {
            let reason_code = rejection.code().to_owned();
            Ok(Some(match rejection {
                MultiGateRejection::PrevNotCompleted {
                    chain_id,
                    prev,
                    head,
                    chain,
                } => ScheduleBlockedReceipt {
                    chain_id,
                    slug: input.slug.to_owned(),
                    reason_code,
                    reason: format!("上一节点 {prev} 尚未收口"),
                    current_head: head,
                    chain,
                },
                MultiGateRejection::NotHead {
                    chain_id,
                    head,
                    chain,
                } => ScheduleBlockedReceipt {
                    chain_id,
                    slug: input.slug.to_owned(),
                    reason_code,
                    reason: format!("本容器尚不是链头，当前链头是 {head}"),
                    current_head: head,
                    chain,
                },
            }))
        }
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
    seal_stale_attempts(&log, input, &attempt_events, &outcome.task_id)?;
    let seq = attempt_seq(&attempt_events, &outcome.task_id);
    let resumed = seq > 1;
    let attempt_id = uuid::Uuid::new_v4().to_string();
    let worktree = input
        .worktree
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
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
            worktree,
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
        diagnostics: Vec::new(),
    })
}

/// 重领封口：任务离开进行中态后重领，同任务旧未封口尝试须在 `record_attempt` 同事务内写 `attempt.released`，避免派发对账命中多条在途尝试。
fn seal_stale_attempts(
    log: &EventLog<'_>,
    input: &ClaimStepInput<'_>,
    attempt_events: &[DispatchEvent],
    task_id: &str,
) -> Result<(), DispatchError> {
    let stale = fold(attempt_events).into_iter().filter(|record| {
        record.claim.task_id == task_id && record.terminal_status.is_none() && !record.released
    });
    for record in stale {
        log.append_in_open_transaction(&DispatchAppend {
            project_key: input.project_key.to_owned(),
            slug: Some(input.slug.to_owned()),
            event_type: EventType::AttemptReleased,
            entity_id: Some(record.attempt_id.clone()),
            session_id: Some(input.session_id.to_owned()),
            payload: serde_json::json!({
                "task_id": task_id,
                "local_id": record.claim.local_id,
                "reason": LEFT_IN_PROGRESS_REASON,
            }),
        })?;
    }
    Ok(())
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

pub(crate) fn container_counts(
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

pub(crate) fn task_status(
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
