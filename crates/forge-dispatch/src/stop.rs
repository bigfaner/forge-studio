//! `hook_stop` 主会话结束自动步进（spec 2.5 / design §3.3）：会话活跃绑定反查 →
//! 进程内直调 `claim_step` → 按回执种类决定拦停或放行；worker 会话（Agy
//! `rootConversationId != conversationId`）分流到 worker 结束语义。`awaiting_human` /
//! `schedule_blocked` 仅新触发拦停一次，同一运行内无新进展连续拦停达 8 次强制放行。

use forge_infra::ports::Clock;
use rusqlite::{Connection, params};

use crate::attempts::mark_dispatch_timeout_stalled;
use crate::claim::{ClaimReceipt, ClaimStepInput, claim_step};
use crate::errors::DispatchError;
use crate::events::{DispatchAppend, EventLog, EventType, Stream};
use crate::hooks::{DispatchPaths, WorkerStopInput, WorkerStopOutcome, worker_stop};
use crate::runs::{
    SessionBinding, active_binding, detach_binding, fold as fold_run, last_non_progress_stop_seq,
    non_progress_stop_count,
};
use crate::schedule::{active_head_of, fold_schedules};

const NON_PROGRESS_STOP_LIMIT: usize = 8;
const CHAIN_HEAD_SWITCHED_REASON: &str = "chain_head_switched";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NonProgressKind {
    AwaitingHuman,
    ScheduleBlocked,
}

impl NonProgressKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AwaitingHuman => "awaiting_human",
            Self::ScheduleBlocked => "schedule_blocked",
        }
    }
}

/// `hook_stop` 输入：带前缀会话号、agent 应用标识与 worker 分流标志（Agy worker 以根会话号对账）。
#[derive(Debug, Clone, Copy)]
pub struct StopSession<'a> {
    pub session_id: &'a str,
    pub agent_id: &'a str,
    pub agent: &'a str,
    pub is_worker: bool,
    pub paths: Option<&'a DispatchPaths>,
    pub transcript_path: Option<&'a str>,
}

/// 拦停正文：主会话步进拦停携带原样回执（与 `claim_task` 同一渲染）。
#[derive(Debug, Clone, PartialEq)]
pub enum StopBlock {
    Receipt(ClaimReceipt),
    Text(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum StopDecision {
    Allow,
    Block(StopBlock),
}

#[derive(Debug, Clone, PartialEq)]
pub struct StopOutcome {
    pub decision: StopDecision,
    pub diagnostics: Vec<String>,
}

/// 主会话结束自动步进：worker 会话分流到 worker 结束语义；无活跃绑定放行。
pub fn hook_stop(
    conn: &mut Connection,
    clock: &dyn Clock,
    session: &StopSession<'_>,
) -> Result<StopDecision, DispatchError> {
    hook_stop_with_diagnostics(conn, clock, session).map(|outcome| outcome.decision)
}

pub fn hook_stop_with_diagnostics(
    conn: &mut Connection,
    clock: &dyn Clock,
    session: &StopSession<'_>,
) -> Result<StopOutcome, DispatchError> {
    if session.is_worker {
        return Ok(StopOutcome {
            decision: run_worker_stop(conn, clock, session)?,
            diagnostics: Vec::new(),
        });
    }
    let Some(binding) = active_binding(conn, clock, session.session_id)? else {
        if session.paths.is_some() && session.transcript_path.is_some() {
            return Ok(StopOutcome {
                decision: run_worker_stop(conn, clock, session)?,
                diagnostics: Vec::new(),
            });
        }
        return Ok(StopOutcome {
            decision: StopDecision::Allow,
            diagnostics: Vec::new(),
        });
    };
    let target_slug = match next_chain_head(conn, clock, &binding)? {
        Some(next_head) => {
            detach_binding(
                conn,
                clock,
                &binding,
                session.session_id,
                CHAIN_HEAD_SWITCHED_REASON,
            )?;
            if container_task_count(conn, &binding.project_key, &next_head)? == 0 {
                return Ok(StopOutcome {
                    decision: StopDecision::Allow,
                    diagnostics: vec![format!("链头 {next_head} 未拆解")],
                });
            }
            next_head
        }
        None => binding.slug.clone(),
    };
    mark_dispatch_timeout_stalled(conn, clock, &binding.project_key, &target_slug)?;
    let receipt = claim_step(
        conn,
        clock,
        &ClaimStepInput {
            project_key: &binding.project_key,
            slug: &target_slug,
            session_id: session.session_id,
            worktree: None,
        },
    )?;
    let decision = route(
        conn,
        clock,
        &binding.project_key,
        &target_slug,
        session,
        receipt,
    )?;
    Ok(StopOutcome {
        decision,
        diagnostics: Vec::new(),
    })
}

fn next_chain_head(
    conn: &Connection,
    clock: &dyn Clock,
    binding: &SessionBinding,
) -> Result<Option<String>, DispatchError> {
    let events =
        EventLog::new(conn, clock).list_by_scope(&binding.project_key, Stream::Schedule, None)?;
    let state = fold_schedules(&events);
    let Some(chain) = state
        .open
        .iter()
        .find(|chain| chain.done.iter().any(|slug| slug == &binding.slug))
    else {
        return Ok(None);
    };
    Ok(active_head_of(chain).map(str::to_owned))
}

fn container_task_count(
    conn: &Connection,
    project_key: &str,
    slug: &str,
) -> Result<i64, DispatchError> {
    conn.query_row(
        "SELECT COUNT(*) FROM task_tasks WHERE project_key = ?1 AND slug = ?2",
        params![project_key, slug],
        |row| row.get::<_, i64>(0),
    )
    .map_err(DispatchError::from)
}

fn run_worker_stop(
    conn: &Connection,
    clock: &dyn Clock,
    session: &StopSession<'_>,
) -> Result<StopDecision, DispatchError> {
    let outcome = worker_stop(
        conn,
        clock,
        &WorkerStopInput {
            session_id: session.session_id,
            agent_id: session.agent_id,
            paths: session.paths,
            transcript_path: session.transcript_path,
        },
    )?;
    Ok(match outcome {
        WorkerStopOutcome::Block(reason) => StopDecision::Block(StopBlock::Text(reason)),
        WorkerStopOutcome::Diagnostics(_) | WorkerStopOutcome::Pass => StopDecision::Allow,
    })
}

fn route(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
    session: &StopSession<'_>,
    receipt: ClaimReceipt,
) -> Result<StopDecision, DispatchError> {
    let notify_kind = match &receipt {
        ClaimReceipt::AwaitingHuman { .. } => Some(NonProgressKind::AwaitingHuman),
        ClaimReceipt::ScheduleBlocked(_) => Some(NonProgressKind::ScheduleBlocked),
        ClaimReceipt::Claimed(_)
        | ClaimReceipt::TriageRequired(_)
        | ClaimReceipt::NoClaimableTasks { .. } => None,
        ClaimReceipt::ConcurrencyLimitReached { .. } | ClaimReceipt::TriageInProgress { .. } => {
            return Ok(StopDecision::Allow);
        }
    };
    match notify_kind {
        None => Ok(StopDecision::Block(StopBlock::Receipt(receipt))),
        Some(kind) => {
            if notify(conn, clock, project_key, slug, session, kind)? {
                Ok(StopDecision::Block(StopBlock::Receipt(receipt)))
            } else {
                Ok(StopDecision::Allow)
            }
        }
    }
}

/// 单次通报去重 + 连续 8 次兜底（design 2.4 第 6 条跨流归并计数）。
fn notify(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
    session: &StopSession<'_>,
    kind: NonProgressKind,
) -> Result<bool, DispatchError> {
    let log = EventLog::new(conn, clock);
    let run_events = log.list_by_scope(project_key, Stream::Run, Some(slug))?;
    let attempt_events = log.list_by_scope(project_key, Stream::Attempt, Some(slug))?;
    let triage_events = log.list_by_scope(project_key, Stream::Triage, Some(slug))?;
    let last_progress_seq = latest_seq(&run_events, EventType::RunOpened)
        .max(latest_seq(&attempt_events, EventType::AttemptClaimed))
        .max(latest_seq(&triage_events, EventType::TriageRequested));
    if non_progress_stop_count(&run_events, last_progress_seq) >= NON_PROGRESS_STOP_LIMIT {
        return Ok(false);
    }
    let trigger_seq = match kind {
        NonProgressKind::AwaitingHuman => latest_seq(
            &log.list_by_scope(project_key, Stream::Escalation, Some(slug))?,
            EventType::EscalationOpened,
        ),
        NonProgressKind::ScheduleBlocked => {
            latest_stream_seq(&log.list_by_scope(project_key, Stream::Schedule, None)?)
        }
    };
    if trigger_seq <= last_non_progress_stop_seq(&run_events, kind.as_str()) {
        return Ok(false);
    }
    let run_id = fold_run(&run_events).run_id;
    log.append(&DispatchAppend {
        project_key: project_key.to_owned(),
        slug: Some(slug.to_owned()),
        event_type: EventType::RunNonProgressStop,
        entity_id: run_id,
        session_id: Some(session.session_id.to_owned()),
        payload: serde_json::json!({
            "agent": session.agent,
            "reason_kind": kind.as_str(),
        }),
    })?;
    Ok(true)
}

fn latest_seq(events: &[crate::events::DispatchEvent], event_type: EventType) -> i64 {
    events
        .iter()
        .rev()
        .find(|event| event.event_type == event_type)
        .map_or(0, |event| event.seq)
}

fn latest_stream_seq(events: &[crate::events::DispatchEvent]) -> i64 {
    events.last().map_or(0, |event| event.seq)
}
