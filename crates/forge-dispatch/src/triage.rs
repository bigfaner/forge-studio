//! `triage` 流：阻塞处置簿（design §2 流 3、spec 2.8）。
//!
//! 处置待提交是推导的：任务 `triage` 流最新事件为 `triage.requested`、锚定时间等于内核
//! `last_blocked_entry_at` 且任务仍处受阻态；无关改动不改锚点故不失效。
//! 每次提交都落 `triage.submitted`（成功、报告不合格、执行失败、超限均落行）并按
//! `since_settlement_id` 计次；决策执行失败首次保留缓存（`cached=true`），由下一次领取步进
//! 重放（`triage.cache_replayed`），再败升级待裁决。确定性拒绝（链深超限、外部容器缺席）
//! 计次但不缓存。超限与升级保持受阻态，只记 `escalation.opened`（裁决 44）。

use chrono::DateTime;
use forge_infra::ports::Clock;
use forge_task::add::{AddTaskInput, FIX_CHAIN_DEPTH_LIMIT, add_task_in_tx, fix_chain_depth};
use forge_task::errors::TaskError;
use forge_task::query::last_blocked_entry_at;
use forge_task::repos::TaskRepo;
use forge_task::update::{
    ExpandScopeInput, ScopeDelta, expand_scope_and_restore_in_tx, validate_scope_path,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::claim::{ClaimReceipt, ClaimStepInput, EscalationItem, TriageRequiredReceipt};
use crate::errors::DispatchError;
use crate::escalations::{EscalationOpenInput, open_escalation_in_open_transaction};
use crate::events::{DispatchAppend, DispatchEvent, EventLog, EventType, ProgressScenario, Stream};
use crate::runs::RunLog;

/// 处置提交上限（口径 = dsh `LOOP_TRIAGE_MAX_ATTEMPTS` = 3，自最近一次成功结算起算）。
pub const TRIAGE_ATTEMPTS_LIMIT: u32 = 3;
pub const TRIAGE_TIMEOUT_SECS: i64 = 1800;
const KIND_OVER_LIMIT: &str = "triage_over_limit";
const KIND_ESCALATED: &str = "escalated";
const KIND_REPLAY_FAILED: &str = "triage_replay_failed";
const REPORT_DIGEST_CHARS: usize = 200;

/// 封闭四动作枚举（决策语义归 triage-analyst，程序只做解析、校验与执行）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriageAction {
    AddFix,
    ExpandScope,
    SplitRemainder,
    WaitExternal,
    Escalate,
}

impl TriageAction {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AddFix => "add-fix",
            Self::ExpandScope => "expand-scope",
            Self::SplitRemainder => "split-remainder",
            Self::WaitExternal => "wait-external",
            Self::Escalate => "escalate",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "add-fix" => Some(Self::AddFix),
            "expand-scope" => Some(Self::ExpandScope),
            "split-remainder" => Some(Self::SplitRemainder),
            "wait-external" => Some(Self::WaitExternal),
            "escalate" => Some(Self::Escalate),
            _ => None,
        }
    }
}

/// 主 agent 代 triage-analyst 提交的决策（动作字符串在域内解析，越权动作计次拒绝）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RawTriageDecision {
    pub action: Option<String>,
    pub title: Option<String>,
    pub brief: Option<String>,
    pub expert: Option<String>,
    #[serde(default)]
    pub tiers: Vec<String>,
    #[serde(default)]
    pub acceptance_criteria: Vec<String>,
    pub external_container: Option<String>,
    pub escalation_note: Option<String>,
    #[serde(default)]
    pub scope_add: Option<ScopeDelta>,
}

#[derive(Debug, Clone)]
pub struct SubmitTriageInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    pub local_id: &'a str,
    /// 带 agent 前缀的会话号（hook 并入）；须为容器活跃驱动或原 `triage.requested` 归属会话。
    pub session_id: &'a str,
    pub decision: &'a RawTriageDecision,
    pub report: &'a str,
}

/// 决策执行结果（forge-mcp 据此渲染四种成功回执）。
#[derive(Debug, Clone)]
pub enum TriageApplied {
    AddFix {
        card_local_id: String,
        reused: bool,
    },
    ExpandScope {
        added_count: usize,
        merged_scope_json: String,
    },
    SplitRemainder {
        card_local_id: String,
    },
    WaitExternal {
        external_container: String,
    },
    Escalate {
        note: String,
    },
}

struct TriageTaskRef {
    task_id: String,
    local_id: String,
}

#[derive(Debug, Clone, Copy)]
enum Outcome {
    Applied,
    ReportInvalid,
    ExecFailed,
    OverLimit,
    Timeout,
}

impl Outcome {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::ReportInvalid => "report_invalid",
            Self::ExecFailed => "exec_failed",
            Self::OverLimit => "over_limit",
            Self::Timeout => "timeout",
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Counted {
    Yes,
    No,
}

#[derive(Debug, Clone, Copy)]
enum Cached {
    Yes,
    No,
}

#[derive(Serialize, Deserialize)]
struct TriageRequestedPayload {
    run_id: Option<String>,
    local_id: String,
    blocked_at: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct TriageSubmittedPayload {
    local_id: String,
    #[serde(default)]
    action: Option<String>,
    #[serde(default)]
    decision: Option<RawTriageDecision>,
    #[serde(default)]
    report_digest: Option<String>,
    outcome: String,
    counted: bool,
    cached: bool,
    #[serde(default)]
    since_settlement_id: Option<String>,
    #[serde(default)]
    error_code: Option<String>,
    #[serde(default)]
    escalation_note: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct TriageCacheReplayedPayload {
    local_id: String,
    #[serde(default)]
    action: Option<String>,
    outcome: String,
    #[serde(default)]
    error_code: Option<String>,
}

// ---------------------------------------------------------------------------
// 判定序第 3 步：claim_step 的处置分支（缓存重放 / 待提交回执 / 发起处置）
// ---------------------------------------------------------------------------

/// 有缓存决策先重放（再败升级待裁决）；待提交期间回执处置进行中；
/// 无缓存未发起处置则短事务落 run 绑定与 `triage.requested`，回执要求处置。
/// 返回 `None` 表示本分支不拦领取，判定序继续向下走。
pub fn triage_branch(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
) -> Result<Option<ClaimReceipt>, DispatchError> {
    let Some(candidate) = select_triage_candidate(conn, input)? else {
        return Ok(None);
    };
    let events = EventLog::new(conn, clock).list_by_entity(
        input.project_key,
        Stream::Triage,
        &candidate.task_id,
    )?;
    match classify(&events, conn, clock, input.project_key, &candidate.task_id)? {
        TriagePhase::Pending { requested_seq } => {
            // 解绑重连例外（裁决 53）：已解绑容器命中处置待提交时，任意会话可重绑活跃驱动。
            RunLog::new(conn, clock).reattach_if_detached(
                input.project_key,
                input.slug,
                input.session_id,
            )?;
            Ok(Some(ClaimReceipt::TriageInProgress {
                slug: input.slug.to_owned(),
                local_id: candidate.local_id,
                analyst_dispatched: events.iter().any(|event| {
                    event.event_type == EventType::TriageAnalystDispatched
                        && event.seq > requested_seq
                }),
            }))
        }
        TriagePhase::TimedOut => handle_triage_timeout(conn, clock, input, &candidate).map(Some),
        TriagePhase::Cached(decision) => {
            replay_cached_decision(conn, clock, input, &candidate, &decision)
        }
        TriagePhase::Fresh => request_triage(conn, clock, input, &candidate)
            .map(|receipt| Some(ClaimReceipt::TriageRequired(receipt))),
    }
}

/// 处置候选：容器内受阻、无活后继的任务，按 local_id 序取第一张——并发名额为 1，
/// 处置逐张推进。
fn select_triage_candidate(
    conn: &Connection,
    input: &ClaimStepInput<'_>,
) -> Result<Option<TriageCandidate>, DispatchError> {
    let mut statement = conn.prepare(
        "SELECT id, local_id FROM task_tasks \
         WHERE project_key = ?1 AND slug = ?2 AND task_status = 'blocked' ORDER BY local_id",
    )?;
    let rows = statement
        .query_map(params![input.project_key, input.slug], |row| {
            Ok(TriageCandidate {
                task_id: row.get(0)?,
                local_id: row.get(1)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for candidate in rows {
        if !has_live_successor(conn, &candidate.task_id)?
            && !has_unsatisfied_prerequisite(conn, &candidate.task_id)?
        {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

fn has_unsatisfied_prerequisite(conn: &Connection, task_id: &str) -> Result<bool, DispatchError> {
    let unsatisfied: bool = conn.query_row(
        "SELECT EXISTS(\
            SELECT 1 FROM task_edges e \
            LEFT JOIN task_tasks p ON p.id = e.prerequisite_id \
            WHERE e.task_id = ?1 \
              AND (p.id IS NULL OR p.task_status NOT IN ('completed', 'skipped', 'rejected'))\
        )",
        params![task_id],
        |row| row.get(0),
    )?;
    Ok(unsatisfied)
}

struct TriageCandidate {
    task_id: String,
    local_id: String,
}

/// 活后继判定（口径 = dsh `findLiveSuccessor`）：fix_of 后继为 pending / in_progress /
/// interrupted / suspended 即活；blocked 后继沿其自有后继递归展开；其余终态断链。
pub fn has_live_successor(conn: &Connection, task_id: &str) -> Result<bool, DispatchError> {
    let mut visited = std::collections::HashSet::from([task_id.to_owned()]);
    let mut stack = fix_of_successors(conn, task_id)?;
    while let Some((id, status)) = stack.pop() {
        if !visited.insert(id.clone()) {
            continue;
        }
        match status.as_str() {
            "pending" | "in_progress" | "interrupted" | "suspended" => return Ok(true),
            "blocked" => stack.extend(fix_of_successors(conn, &id)?),
            _ => {}
        }
    }
    Ok(false)
}

fn fix_of_successors(
    conn: &Connection,
    task_id: &str,
) -> Result<Vec<(String, String)>, rusqlite::Error> {
    let mut statement = conn.prepare(
        "SELECT id, task_status FROM task_tasks WHERE fix_of_task_id = ?1 ORDER BY local_id",
    )?;
    let rows = statement
        .query_map(params![task_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

enum TriagePhase {
    Pending { requested_seq: i64 },
    TimedOut,
    Cached(Box<RawTriageDecision>),
    Fresh,
}

fn is_triage_timed_out(clock: &dyn Clock, requested_at: &str) -> bool {
    DateTime::parse_from_rfc3339(requested_at).is_ok_and(|requested| {
        (clock.now() - requested.with_timezone(&chrono::Utc)).num_seconds() > TRIAGE_TIMEOUT_SECS
    })
}

/// 相位判定只看调度相位事件；`triage.analyst_dispatched` 恒随有效的
/// `triage.requested` 之后落行，不改变待提交相位。
fn latest_phase_event(events: &[DispatchEvent]) -> Option<&DispatchEvent> {
    events
        .iter()
        .rev()
        .find(|event| event.event_type != EventType::TriageAnalystDispatched)
}

fn classify(
    events: &[DispatchEvent],
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    task_id: &str,
) -> Result<TriagePhase, DispatchError> {
    let Some(latest) = latest_phase_event(events) else {
        return Ok(TriagePhase::Fresh);
    };
    match latest.event_type {
        EventType::TriageRequested => {
            let payload = serde_json::from_str::<TriageRequestedPayload>(&latest.payload_json)?;
            if !pending_anchor_holds(conn, project_key, task_id, payload.blocked_at.as_deref())? {
                return Ok(TriagePhase::Fresh);
            }
            if is_triage_timed_out(clock, &latest.created_at) {
                Ok(TriagePhase::TimedOut)
            } else {
                Ok(TriagePhase::Pending {
                    requested_seq: latest.seq,
                })
            }
        }
        EventType::TriageSubmitted => {
            let payload = serde_json::from_str::<TriageSubmittedPayload>(&latest.payload_json)?;
            match (payload.cached, payload.decision) {
                (true, Some(decision)) => Ok(TriagePhase::Cached(Box::new(decision))),
                _ => Ok(TriagePhase::Fresh),
            }
        }
        _ => Ok(TriagePhase::Fresh),
    }
}

fn pending_anchor_holds(
    conn: &Connection,
    project_key: &str,
    task_id: &str,
    anchored_at: Option<&str>,
) -> Result<bool, DispatchError> {
    let blocked_at = last_blocked_entry_at(conn, project_key, task_id)?;
    Ok(blocked_at.as_deref() == anchored_at && task_is_blocked(conn, project_key, task_id)?)
}

fn task_is_blocked(
    conn: &Connection,
    project_key: &str,
    task_id: &str,
) -> Result<bool, DispatchError> {
    Ok(conn
        .query_row(
            "SELECT task_status FROM task_tasks WHERE project_key = ?1 AND id = ?2",
            params![project_key, task_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .as_deref()
        == Some("blocked"))
}

/// 发起处置：短事务落 run 绑定（若未绑）与 `triage.requested`，锚定内核
/// `last_blocked_entry_at`；零提示词文件写入。
fn request_triage(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
    candidate: &TriageCandidate,
) -> Result<TriageRequiredReceipt, DispatchError> {
    let blocked_at = last_blocked_entry_at(conn, input.project_key, &candidate.task_id)?;
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome = request_triage_in_open_transaction(conn, clock, input, candidate, blocked_at);
    match outcome {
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

fn request_triage_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
    candidate: &TriageCandidate,
    blocked_at: Option<String>,
) -> Result<TriageRequiredReceipt, DispatchError> {
    let run_id = RunLog::new(conn, clock).bind_in_open_transaction(
        input.project_key,
        input.slug,
        input.session_id,
    )?;
    EventLog::new(conn, clock).append_in_open_transaction(&DispatchAppend {
        project_key: input.project_key.to_owned(),
        slug: Some(input.slug.to_owned()),
        event_type: EventType::TriageRequested,
        entity_id: Some(candidate.task_id.clone()),
        session_id: Some(input.session_id.to_owned()),
        payload: serde_json::to_value(TriageRequestedPayload {
            run_id: Some(run_id),
            local_id: candidate.local_id.clone(),
            blocked_at,
        })?,
    })?;
    triage_receipt(conn, clock, input, candidate)
}

fn handle_triage_timeout(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
    candidate: &TriageCandidate,
) -> Result<ClaimReceipt, DispatchError> {
    let blocked_at = last_blocked_entry_at(conn, input.project_key, &candidate.task_id)?;
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome =
        handle_triage_timeout_in_open_transaction(conn, clock, input, candidate, blocked_at);
    match outcome {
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

fn handle_triage_timeout_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
    candidate: &TriageCandidate,
    blocked_at: Option<String>,
) -> Result<ClaimReceipt, DispatchError> {
    let since = latest_success_settlement_id(conn, input.project_key, &candidate.task_id)?;
    EventLog::new(conn, clock).append_in_open_transaction(&DispatchAppend {
        project_key: input.project_key.to_owned(),
        slug: Some(input.slug.to_owned()),
        event_type: EventType::TriageSubmitted,
        entity_id: Some(candidate.task_id.clone()),
        session_id: Some(input.session_id.to_owned()),
        payload: serde_json::to_value(TriageSubmittedPayload {
            local_id: candidate.local_id.clone(),
            action: None,
            decision: None,
            report_digest: None,
            outcome: Outcome::Timeout.as_str().to_owned(),
            counted: true,
            cached: false,
            since_settlement_id: since,
            error_code: None,
            escalation_note: None,
        })?,
    })?;
    let used = attempts_used(conn, clock, input.project_key, &candidate.task_id)?;
    if used >= TRIAGE_ATTEMPTS_LIMIT {
        let detail = format!(
            "处置超时且累计提交已达 {TRIAGE_ATTEMPTS_LIMIT} 次上限（自最近一次成功结算起算）"
        );
        open_escalation_in_open_transaction(
            conn,
            clock,
            &EscalationOpenInput {
                project_key: input.project_key,
                slug: input.slug,
                kind: KIND_OVER_LIMIT,
                task_id: &candidate.task_id,
                local_id: &candidate.local_id,
                detail: &detail,
                session_id: Some(input.session_id),
            },
        )?;
        return Ok(ClaimReceipt::AwaitingHuman {
            items: vec![EscalationItem {
                kind: KIND_OVER_LIMIT.to_owned(),
                task_key: format!("{}/{}", input.slug, candidate.local_id),
                detail,
                opened_at: clock
                    .now()
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            }],
        });
    }
    let receipt = request_triage_in_open_transaction(conn, clock, input, candidate, blocked_at)?;
    Ok(ClaimReceipt::TriageRequired(receipt))
}

fn triage_receipt(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
    candidate: &TriageCandidate,
) -> Result<TriageRequiredReceipt, DispatchError> {
    let depth = fix_chain_depth(&TaskRepo::new(conn), &candidate.task_id)?;
    let reason = blocked_reason(conn, input.project_key, &candidate.task_id)?;
    let used = attempts_used(conn, clock, input.project_key, &candidate.task_id)?;
    let direct_triage = is_direct_triage(conn, input.project_key, &candidate.task_id)?;
    Ok(TriageRequiredReceipt {
        task_id: candidate.task_id.clone(),
        slug: input.slug.to_owned(),
        local_id: candidate.local_id.clone(),
        blocked_reason: reason,
        attempts_used: used,
        attempts_limit: TRIAGE_ATTEMPTS_LIMIT,
        fix_chain_remaining: FIX_CHAIN_DEPTH_LIMIT.saturating_sub(depth),
        direct_triage,
    })
}

fn is_direct_triage(
    conn: &Connection,
    project_key: &str,
    task_id: &str,
) -> Result<bool, DispatchError> {
    let has_blocked_settlement: bool = conn.query_row(
        "SELECT EXISTS(\
            SELECT 1 FROM task_settlements s \
            JOIN task_tasks t ON t.id = s.task_id \
            WHERE t.project_key = ?1 AND s.task_id = ?2 AND s.result = 'blocked'\
        )",
        params![project_key, task_id],
        |row| row.get(0),
    )?;
    if !has_blocked_settlement {
        return Ok(false);
    }
    Ok(fix_of_successors(conn, task_id)?.is_empty())
}

// ---------------------------------------------------------------------------
// submit_triage：解析 → 校验 → 执行（add-fix / split-remainder / wait-external / escalate）
// ---------------------------------------------------------------------------

/// 校验与执行主体。每次提交都落 `triage.submitted`：
/// - 报告/决策不合格：计次拒绝（`report_invalid`），零执行；
/// - 确定性拒绝（链深超限、外部容器缺席）：计次拒绝，不缓存（重放同一决策必然再败）；
/// - 其余执行失败：计次并保留缓存（`cached=true`），由下一次领取步进重放；
/// - 三次用尽：拒绝并标处置超限（`escalation.opened(triage_over_limit)`），本次不计次。
pub fn submit_decision(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &SubmitTriageInput<'_>,
) -> Result<TriageApplied, DispatchError> {
    let task_id = container_task_id(conn, input)?;
    let pending = pending_of(conn, clock, input.project_key, &task_id)?;
    assert_session(conn, clock, input, pending.as_ref())?;
    let Some(pending) = pending else {
        return Err(DispatchError::TriageNotPending);
    };
    if attempts_used(conn, clock, input.project_key, &task_id)? >= TRIAGE_ATTEMPTS_LIMIT {
        reject_over_limit(
            conn,
            clock,
            input,
            &task_id,
            &pending,
            &candidate_of(input, &task_id),
        )?;
        return Err(DispatchError::TriageAttemptsExceeded);
    }
    let action = match validate_decision(input.decision)
        .and_then(|action| validate_report(input.report).map(|()| action))
    {
        Ok(action) => action,
        Err(error) => {
            append_submitted(
                conn,
                clock,
                input,
                &task_id,
                input.decision.action.as_deref(),
                None,
                Outcome::ReportInvalid,
                Counted::Yes,
                Cached::No,
                Some(error.code()),
                None,
            )?;
            return Err(error);
        }
    };
    execute(conn, clock, input, &candidate_of(input, &task_id), action)
}

fn candidate_of(input: &SubmitTriageInput<'_>, task_id: &str) -> TriageTaskRef {
    TriageTaskRef {
        task_id: task_id.to_owned(),
        local_id: input.local_id.to_owned(),
    }
}

fn container_task_id(
    conn: &Connection,
    input: &SubmitTriageInput<'_>,
) -> Result<String, DispatchError> {
    TaskRepo::new(conn)
        .container_task_id(input.project_key, input.slug, input.local_id)?
        .ok_or_else(|| {
            DispatchError::Task(TaskError::TaskNotFound {
                project_key: input.project_key.to_owned(),
                task_id: format!("{}/{}", input.slug, input.local_id),
            })
        })
}

pub(crate) struct PendingTriage {
    requested_session: Option<String>,
}

/// 待提交现值：最新 `triage` 事件为锚点有效的 `triage.requested` 且任务仍受阻。
pub(crate) fn pending_of(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    task_id: &str,
) -> Result<Option<PendingTriage>, DispatchError> {
    let events = EventLog::new(conn, clock).list_by_entity(project_key, Stream::Triage, task_id)?;
    let Some(latest) = latest_phase_event(&events) else {
        return Ok(None);
    };
    if latest.event_type != EventType::TriageRequested {
        return Ok(None);
    }
    let payload = serde_json::from_str::<TriageRequestedPayload>(&latest.payload_json)?;
    if pending_anchor_holds(conn, project_key, task_id, payload.blocked_at.as_deref())?
        && !is_triage_timed_out(clock, &latest.created_at)
    {
        Ok(Some(PendingTriage {
            requested_session: latest.session_id.clone(),
        }))
    } else {
        Ok(None)
    }
}

/// 调用归属校验（spec 2.8）：调用会话须为容器活跃驱动或原 `triage.requested` 归属会话
/// （支持解绑重绑后换会话接管处置），否则拒绝、零写入。
fn assert_session(
    conn: &Connection,
    clock: &dyn Clock,
    input: &SubmitTriageInput<'_>,
    pending: Option<&PendingTriage>,
) -> Result<(), DispatchError> {
    let events = EventLog::new(conn, clock).list_by_scope(
        input.project_key,
        Stream::Run,
        Some(input.slug),
    )?;
    if crate::runs::fold(&events).driver.as_deref() == Some(input.session_id) {
        return Ok(());
    }
    if pending.is_some_and(|pending| pending.requested_session.as_deref() == Some(input.session_id))
    {
        return Ok(());
    }
    Err(DispatchError::TriageSessionMismatch)
}

/// 计次 = `since_settlement_id` 等于最近一次成功结算（无结算即 `None`）且 `counted` 的提交数。
fn attempts_used(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    task_id: &str,
) -> Result<u32, DispatchError> {
    let since = latest_success_settlement_id(conn, project_key, task_id)?;
    let events = EventLog::new(conn, clock).list_by_entity(project_key, Stream::Triage, task_id)?;
    let used = events
        .iter()
        .filter(|event| event.event_type == EventType::TriageSubmitted)
        .filter_map(|event| {
            serde_json::from_str::<TriageSubmittedPayload>(&event.payload_json).ok()
        })
        .filter(|payload| payload.counted && payload.since_settlement_id == since)
        .count();
    Ok(u32::try_from(used).unwrap_or(u32::MAX))
}

fn latest_success_settlement_id(
    conn: &Connection,
    project_key: &str,
    task_id: &str,
) -> Result<Option<String>, DispatchError> {
    Ok(conn
        .query_row(
            "SELECT s.id FROM task_settlements s \
             JOIN task_tasks t ON t.id = s.task_id \
             WHERE t.project_key = ?1 AND s.task_id = ?2 AND s.result = 'success' \
             ORDER BY s.seq DESC LIMIT 1",
            params![project_key, task_id],
            |row| row.get(0),
        )
        .optional()?)
}

fn validate_decision(decision: &RawTriageDecision) -> Result<TriageAction, DispatchError> {
    let action = decision
        .action
        .as_deref()
        .and_then(TriageAction::parse)
        .ok_or_else(|| {
            DispatchError::TriageActionInvalid(decision.action.clone().unwrap_or_default())
        })?;
    let required = |value: Option<&str>, field: &str| -> Result<(), DispatchError> {
        if value.is_some_and(|value| !value.trim().is_empty()) {
            Ok(())
        } else {
            Err(DispatchError::TriageDecisionInvalid(format!(
                "{field} 必填且非空白"
            )))
        }
    };
    match action {
        TriageAction::AddFix | TriageAction::SplitRemainder => {
            required(decision.title.as_deref(), "title")?;
            required(decision.brief.as_deref(), "brief")?;
            if decision.acceptance_criteria.is_empty()
                || decision
                    .acceptance_criteria
                    .iter()
                    .any(|criterion| criterion.trim().is_empty())
            {
                return Err(DispatchError::TriageDecisionInvalid(
                    "acceptance_criteria 必填且须为无空白条目的非空数组".to_owned(),
                ));
            }
        }
        TriageAction::ExpandScope => {
            let scope_add = decision.scope_add.as_ref().ok_or_else(|| {
                DispatchError::TriageDecisionInvalid("scope_add 必填且非空".to_owned())
            })?;
            validate_scope_add(scope_add)?;
        }
        TriageAction::WaitExternal => {
            required(decision.external_container.as_deref(), "external_container")?;
        }
        TriageAction::Escalate => {
            required(decision.escalation_note.as_deref(), "escalation_note")?;
        }
    }
    Ok(action)
}

fn validate_scope_add(scope_add: &ScopeDelta) -> Result<(), DispatchError> {
    if scope_add.created.is_empty() && scope_add.modified.is_empty() && scope_add.removed.is_empty()
    {
        return Err(DispatchError::TriageDecisionInvalid(
            "scope_add 须至少包含一条路径".to_owned(),
        ));
    }
    let mut seen: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    for (key, list) in [
        ("created", &scope_add.created),
        ("modified", &scope_add.modified),
        ("removed", &scope_add.removed),
    ] {
        for path in list {
            validate_scope_path(path).map_err(|detail| {
                DispatchError::TriageDecisionInvalid(format!("scope_add.{key} {detail}"))
            })?;
            if let Some(&prev_key) = seen.get(path.as_str())
                && prev_key != key
            {
                return Err(DispatchError::TriageDecisionInvalid(format!(
                    "路径 '{path}' 在 scope_add 跨数组重复 ({prev_key} / {key})"
                )));
            }
            seen.insert(path.as_str(), key);
        }
    }
    Ok(())
}

fn validate_report(report: &str) -> Result<(), DispatchError> {
    if report.trim().is_empty() {
        Err(DispatchError::TriageDecisionInvalid(
            "report 缺席或为空白——须携带 triage-analyst 报告正文".to_owned(),
        ))
    } else {
        Ok(())
    }
}

fn reject_over_limit(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &SubmitTriageInput<'_>,
    task_id: &str,
    pending: &PendingTriage,
    candidate: &TriageTaskRef,
) -> Result<(), DispatchError> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome =
        reject_over_limit_in_open_transaction(conn, clock, input, task_id, pending, candidate);
    match outcome {
        Ok(()) => conn.execute_batch("COMMIT").map_err(DispatchError::from),
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

/// 超限拒绝：标处置超限（保持受阻态）并落一行超限提交（不计次——三次已用尽）。
fn reject_over_limit_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    input: &SubmitTriageInput<'_>,
    task_id: &str,
    _pending: &PendingTriage,
    candidate: &TriageTaskRef,
) -> Result<(), DispatchError> {
    let over_limit_detail =
        format!("处置提交已达 {TRIAGE_ATTEMPTS_LIMIT} 次上限（自最近一次成功结算起算）");
    open_escalation_in_open_transaction(
        conn,
        clock,
        &EscalationOpenInput {
            project_key: input.project_key,
            slug: input.slug,
            kind: KIND_OVER_LIMIT,
            task_id,
            local_id: &candidate.local_id,
            detail: &over_limit_detail,
            session_id: Some(input.session_id),
        },
    )?;
    append_submitted_in_open_transaction(
        conn,
        clock,
        input,
        task_id,
        input.decision.action.as_deref(),
        None,
        Outcome::OverLimit,
        Counted::No,
        Cached::No,
        Some(DispatchError::TriageAttemptsExceeded.code()),
        None,
    )?;
    Ok(())
}

/// 决策执行：单事务内执行四动作之一并落 `triage.submitted(applied)`；
/// 执行失败整体回滚后按失败种类补记提交行。
fn execute(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &SubmitTriageInput<'_>,
    candidate: &TriageTaskRef,
    action: TriageAction,
) -> Result<TriageApplied, DispatchError> {
    if action == TriageAction::WaitExternal && !container_exists(conn, input)? {
        let error = DispatchError::ExternalContainerNotFound(
            input
                .decision
                .external_container
                .clone()
                .unwrap_or_default(),
        );
        append_submitted(
            conn,
            clock,
            input,
            &candidate.task_id,
            Some(action.as_str()),
            Some(input.decision),
            Outcome::ReportInvalid,
            Counted::Yes,
            Cached::No,
            Some(error.code()),
            None,
        )?;
        return Err(error);
    }
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome = apply_decision_in_open_transaction(conn, clock, input, candidate, action);
    match outcome {
        Ok(applied) => {
            append_submitted_in_open_transaction(
                conn,
                clock,
                input,
                &candidate.task_id,
                Some(action.as_str()),
                Some(input.decision),
                Outcome::Applied,
                Counted::Yes,
                Cached::No,
                None,
                escalate_note(action, input.decision).as_deref(),
            )?;
            conn.execute_batch("COMMIT")?;
            Ok(applied)
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            let deterministic = matches!(
                error.code(),
                "ERR_CHAIN_DEPTH_EXCEEDED" | "ERR_SCOPE_INVALID" | "ERR_TASK_LOCKED"
            );
            let (outcome, cached) = if deterministic {
                (Outcome::ReportInvalid, Cached::No)
            } else {
                (Outcome::ExecFailed, Cached::Yes)
            };
            append_submitted(
                conn,
                clock,
                input,
                &candidate.task_id,
                Some(action.as_str()),
                Some(input.decision),
                outcome,
                Counted::Yes,
                cached,
                Some(error.code()),
                None,
            )?;
            Err(error)
        }
    }
}

fn escalate_note(action: TriageAction, decision: &RawTriageDecision) -> Option<String> {
    (action == TriageAction::Escalate).then(|| decision.escalation_note.clone().unwrap_or_default())
}

/// 四动作主体（调用方持有写事务；`triage.submitted` 由调用方按结果补记）：
/// - `add-fix`：内核建卡径阻塞源任务（同事务同成同败，链深超限由内核拒绝）；
/// - `split-remainder`：建余量卡，源任务不动；
/// - `wait-external`：记录等待（容器存在性已在事务外预检）；
/// - `escalate`：保持受阻态，保存上报内容并记待裁决。
fn apply_decision_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    input: &SubmitTriageInput<'_>,
    candidate: &TriageTaskRef,
    action: TriageAction,
) -> Result<TriageApplied, DispatchError> {
    match action {
        TriageAction::AddFix => {
            let card = create_card(conn, clock, input, &candidate.task_id, true)?;
            append_progress(
                conn,
                clock,
                input,
                &candidate.local_id,
                ProgressScenario::BlockedWithFix,
                &card.local_id,
            )?;
            Ok(TriageApplied::AddFix {
                card_local_id: card.local_id,
                reused: card.reused,
            })
        }
        TriageAction::ExpandScope => apply_expand_scope_in_tx(conn, clock, input, candidate),
        TriageAction::SplitRemainder => {
            let card = create_card(conn, clock, input, &candidate.task_id, false)?;
            append_progress(
                conn,
                clock,
                input,
                &candidate.local_id,
                ProgressScenario::BlockedSplit,
                &card.local_id,
            )?;
            Ok(TriageApplied::SplitRemainder {
                card_local_id: card.local_id,
            })
        }
        TriageAction::WaitExternal => {
            let external = input
                .decision
                .external_container
                .as_deref()
                .unwrap_or_default()
                .to_owned();
            append_progress(
                conn,
                clock,
                input,
                &candidate.local_id,
                ProgressScenario::BlockedWaitExternal,
                &external,
            )?;
            Ok(TriageApplied::WaitExternal {
                external_container: external,
            })
        }
        TriageAction::Escalate => {
            let note = input
                .decision
                .escalation_note
                .as_deref()
                .unwrap_or_default()
                .trim()
                .to_owned();
            open_escalation_in_open_transaction(
                conn,
                clock,
                &EscalationOpenInput {
                    project_key: input.project_key,
                    slug: input.slug,
                    kind: KIND_ESCALATED,
                    task_id: &candidate.task_id,
                    local_id: &candidate.local_id,
                    detail: &note,
                    session_id: Some(input.session_id),
                },
            )?;
            append_progress(
                conn,
                clock,
                input,
                &candidate.local_id,
                ProgressScenario::BlockedAskUser,
                &note,
            )?;
            Ok(TriageApplied::Escalate { note })
        }
    }
}

fn apply_expand_scope_in_tx(
    conn: &Connection,
    clock: &dyn Clock,
    input: &SubmitTriageInput<'_>,
    candidate: &TriageTaskRef,
) -> Result<TriageApplied, DispatchError> {
    let scope_add =
        input.decision.scope_add.as_ref().ok_or_else(|| {
            DispatchError::TriageDecisionInvalid("scope_add 必填且非空".to_owned())
        })?;
    let outcome = expand_scope_and_restore_in_tx(
        conn,
        clock,
        &ExpandScopeInput {
            project_key: input.project_key,
            slug: input.slug,
            local_id: &candidate.local_id,
            scope_add,
            reason: input.report.trim(),
            session_id: Some(input.session_id),
        },
    )?;
    append_progress(
        conn,
        clock,
        input,
        &candidate.local_id,
        ProgressScenario::BlockedScopeExpanded,
        &outcome.merged_scope_json,
    )?;
    Ok(TriageApplied::ExpandScope {
        added_count: outcome.added_count,
        merged_scope_json: outcome.merged_scope_json,
    })
}

struct CreatedCard {
    local_id: String,
    reused: bool,
}

/// 经内核建卡径建卡；档位缺省继承源任务（内核建卡面无专家键，专家由领取回执按卡面处理）。
fn create_card(
    conn: &Connection,
    clock: &dyn Clock,
    input: &SubmitTriageInput<'_>,
    task_id: &str,
    block_source: bool,
) -> Result<CreatedCard, DispatchError> {
    let decision = input.decision;
    let source_tiers = source_tiers(conn, task_id)?;
    let acceptance_criteria_json = serde_json::to_string(&decision.acceptance_criteria)?;
    let decision_tiers_json = serde_json::to_string(&decision.tiers)?;
    let tiers_json = if decision.tiers.is_empty() {
        source_tiers
    } else {
        Some(decision_tiers_json)
    };
    let card = add_task_in_tx(
        conn,
        clock,
        &AddTaskInput {
            project_key: input.project_key,
            slug: input.slug,
            title: decision.title.as_deref().unwrap_or_default().trim(),
            brief: decision.brief.as_deref(),
            acceptance_criteria_json: Some(&acceptance_criteria_json),
            priority: None,
            tiers_json: tiers_json.as_deref(),
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: block_source.then_some(input.local_id),
            block_source,
        },
    )?;
    Ok(CreatedCard {
        local_id: card.local_id,
        reused: card.reused,
    })
}

fn source_tiers(conn: &Connection, task_id: &str) -> Result<Option<String>, rusqlite::Error> {
    conn.query_row(
        "SELECT tiers FROM task_tasks WHERE id = ?1",
        params![task_id],
        |row| row.get::<_, Option<String>>(0),
    )
}

/// 外部容器存在性：容器 slug 在项目内命中任务卡即存在。
fn container_exists(
    conn: &Connection,
    input: &SubmitTriageInput<'_>,
) -> Result<bool, DispatchError> {
    let slug = input
        .decision
        .external_container
        .as_deref()
        .unwrap_or_default()
        .trim();
    if slug.is_empty() {
        return Ok(false);
    }
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM task_tasks WHERE project_key = ?1 AND slug = ?2 LIMIT 1",
            params![input.project_key, slug],
            |row| row.get(0),
        )
        .optional()?;
    Ok(exists.is_some())
}

fn append_progress(
    conn: &Connection,
    clock: &dyn Clock,
    input: &SubmitTriageInput<'_>,
    source_local_id: &str,
    scenario: ProgressScenario,
    note: &str,
) -> Result<(), DispatchError> {
    let status = match scenario {
        ProgressScenario::BlockedScopeExpanded => "pending",
        _ => "blocked",
    };
    EventLog::new(conn, clock).append_in_open_transaction(&DispatchAppend {
        project_key: input.project_key.to_owned(),
        slug: Some(input.slug.to_owned()),
        event_type: EventType::Progress(scenario),
        entity_id: None,
        session_id: Some(input.session_id.to_owned()),
        payload: serde_json::json!({
            "verb": scenario.as_str(),
            "status": status,
            "local_id": source_local_id,
            "note": note,
        }),
    })?;
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "提交行契约含动作/决策/结果/计次/缓存/错误码/上报说明等正交载荷字段"
)]
fn append_submitted(
    conn: &Connection,
    clock: &dyn Clock,
    input: &SubmitTriageInput<'_>,
    task_id: &str,
    action: Option<&str>,
    decision: Option<&RawTriageDecision>,
    outcome: Outcome,
    counted: Counted,
    cached: Cached,
    error_code: Option<&'static str>,
    escalation_note: Option<&str>,
) -> Result<(), DispatchError> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome = append_submitted_in_open_transaction(
        conn,
        clock,
        input,
        task_id,
        action,
        decision,
        outcome,
        counted,
        cached,
        error_code,
        escalation_note,
    );
    match outcome {
        Ok(()) => conn.execute_batch("COMMIT").map_err(DispatchError::from),
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "提交行契约含动作/决策/结果/计次/缓存/错误码/上报说明等正交载荷字段"
)]
fn append_submitted_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    input: &SubmitTriageInput<'_>,
    task_id: &str,
    action: Option<&str>,
    decision: Option<&RawTriageDecision>,
    outcome: Outcome,
    counted: Counted,
    cached: Cached,
    error_code: Option<&'static str>,
    escalation_note: Option<&str>,
) -> Result<(), DispatchError> {
    let since = latest_success_settlement_id(conn, input.project_key, task_id)?;
    EventLog::new(conn, clock).append_in_open_transaction(&DispatchAppend {
        project_key: input.project_key.to_owned(),
        slug: Some(input.slug.to_owned()),
        event_type: EventType::TriageSubmitted,
        entity_id: Some(task_id.to_owned()),
        session_id: Some(input.session_id.to_owned()),
        payload: serde_json::to_value(TriageSubmittedPayload {
            local_id: input.local_id.to_owned(),
            action: action.map(str::to_owned),
            decision: decision.cloned(),
            report_digest: Some(report_digest(input.report)),
            outcome: outcome.as_str().to_owned(),
            counted: matches!(counted, Counted::Yes),
            cached: matches!(cached, Cached::Yes),
            since_settlement_id: since,
            error_code: error_code.map(str::to_owned),
            escalation_note: escalation_note.map(str::to_owned),
        })?,
    })?;
    Ok(())
}

fn report_digest(report: &str) -> String {
    report
        .trim()
        .replace(['\r', '\n'], " ")
        .chars()
        .take(REPORT_DIGEST_CHARS)
        .collect()
}

/// 受阻原因：最近一次受阻结算的 evidence_json `reason`，缺省回落任务简报。
pub(crate) fn blocked_reason(
    conn: &Connection,
    project_key: &str,
    task_id: &str,
) -> Result<String, DispatchError> {
    let evidence: Option<String> = conn
        .query_row(
            "SELECT s.evidence_json FROM task_settlements s \
             JOIN task_tasks t ON t.id = s.task_id \
             WHERE t.project_key = ?1 AND s.task_id = ?2 AND s.result = 'blocked' \
             ORDER BY s.seq DESC LIMIT 1",
            params![project_key, task_id],
            |row| row.get(0),
        )
        .optional()?;
    let from_settlement = evidence
        .as_deref()
        .and_then(|json| serde_json::from_str::<serde_json::Value>(json).ok())
        .and_then(|value| {
            value
                .get("reason")
                .and_then(|reason| reason.as_str())
                .map(str::to_owned)
        })
        .filter(|reason| !reason.trim().is_empty());
    if let Some(reason) = from_settlement {
        return Ok(reason);
    }
    let brief: Option<String> = conn
        .query_row(
            "SELECT brief FROM task_tasks WHERE project_key = ?1 AND id = ?2",
            params![project_key, task_id],
            |row| row.get(0),
        )
        .optional()
        .unwrap_or(None);
    Ok(brief
        .filter(|brief| !brief.trim().is_empty())
        .unwrap_or_else(|| "（无受阻原因记录）".to_owned()))
}

// ---------------------------------------------------------------------------
// 缓存重放：claim_step 对 `cached=true` 的决策再执行一次
// ---------------------------------------------------------------------------

/// 重放缓存决策：成功记 `triage.cache_replayed(applied)` 并继续领取（修复卡随即在池中）；
/// 再败记 `escalated` 并升级待裁决（`triage_replay_failed`），本次步进回执待裁决。
/// 重放不落 `triage.submitted` 行——处置簿只追加，重放事实由 `cache_replayed` 承载。
fn replay_cached_decision(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
    candidate: &TriageCandidate,
    decision: &RawTriageDecision,
) -> Result<Option<ClaimReceipt>, DispatchError> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome =
        replay_cached_decision_in_open_transaction(conn, clock, input, candidate, decision);
    match outcome {
        Ok(()) => {
            conn.execute_batch("COMMIT")?;
            Ok(None)
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            escalate_replay_failure(conn, clock, input, candidate, decision, &error)?;
            Ok(Some(ClaimReceipt::AwaitingHuman {
                items: vec![EscalationItem {
                    kind: KIND_REPLAY_FAILED.to_owned(),
                    task_key: format!("{}/{}", input.slug, candidate.local_id),
                    detail: format!("缓存决策重放再败——缓存清账，交人工裁决：{error}"),
                    opened_at: clock
                        .now()
                        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                }],
            }))
        }
    }
}

fn replay_cached_decision_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
    candidate: &TriageCandidate,
    decision: &RawTriageDecision,
) -> Result<(), DispatchError> {
    let action = decision
        .action
        .as_deref()
        .and_then(TriageAction::parse)
        .ok_or_else(|| {
            DispatchError::TriageActionInvalid(decision.action.clone().unwrap_or_default())
        })?;
    validate_decision(decision)?;
    if action == TriageAction::WaitExternal
        && !container_exists(conn, &replay_input(input, candidate, decision))?
    {
        return Err(DispatchError::ExternalContainerNotFound(
            decision.external_container.clone().unwrap_or_default(),
        ));
    }
    apply_decision_in_open_transaction(
        conn,
        clock,
        &replay_input(input, candidate, decision),
        &TriageTaskRef {
            task_id: candidate.task_id.clone(),
            local_id: candidate.local_id.clone(),
        },
        action,
    )?;
    EventLog::new(conn, clock).append_in_open_transaction(&DispatchAppend {
        project_key: input.project_key.to_owned(),
        slug: Some(input.slug.to_owned()),
        event_type: EventType::TriageCacheReplayed,
        entity_id: Some(candidate.task_id.clone()),
        session_id: Some(input.session_id.to_owned()),
        payload: serde_json::to_value(TriageCacheReplayedPayload {
            local_id: candidate.local_id.clone(),
            action: Some(action.as_str().to_owned()),
            outcome: "applied".to_owned(),
            error_code: None,
        })?,
    })?;
    Ok(())
}

fn replay_input<'a>(
    claim: &'a ClaimStepInput<'a>,
    candidate: &'a TriageCandidate,
    decision: &'a RawTriageDecision,
) -> SubmitTriageInput<'a> {
    SubmitTriageInput {
        project_key: claim.project_key,
        slug: claim.slug,
        local_id: &candidate.local_id,
        session_id: claim.session_id,
        decision,
        report: "",
    }
}

fn escalate_replay_failure(
    conn: &mut Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
    candidate: &TriageCandidate,
    decision: &RawTriageDecision,
    error: &DispatchError,
) -> Result<(), DispatchError> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome =
        escalate_replay_failure_in_open_transaction(conn, clock, input, candidate, decision, error);
    match outcome {
        Ok(()) => conn.execute_batch("COMMIT").map_err(DispatchError::from),
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

fn escalate_replay_failure_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    input: &ClaimStepInput<'_>,
    candidate: &TriageCandidate,
    decision: &RawTriageDecision,
    error: &DispatchError,
) -> Result<(), DispatchError> {
    EventLog::new(conn, clock).append_in_open_transaction(&DispatchAppend {
        project_key: input.project_key.to_owned(),
        slug: Some(input.slug.to_owned()),
        event_type: EventType::TriageCacheReplayed,
        entity_id: Some(candidate.task_id.clone()),
        session_id: Some(input.session_id.to_owned()),
        payload: serde_json::to_value(TriageCacheReplayedPayload {
            local_id: candidate.local_id.clone(),
            action: decision.action.clone(),
            outcome: "escalated".to_owned(),
            error_code: Some(error.code().to_owned()),
        })?,
    })?;
    let replay_failed_detail = format!("缓存决策重放再败——缓存清账，交人工裁决：{error}");
    open_escalation_in_open_transaction(
        conn,
        clock,
        &EscalationOpenInput {
            project_key: input.project_key,
            slug: input.slug,
            kind: KIND_REPLAY_FAILED,
            task_id: &candidate.task_id,
            local_id: &candidate.local_id,
            detail: &replay_failed_detail,
            session_id: Some(input.session_id),
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {

    /// 处置提示词集成核对（function 档）：任务简报、阻塞原因、池快照、执行记录与
    /// 链深余量齐备；复发链信号随 bug 台账未交付而留空。
    #[test]
    fn composed_prompt_covers_brief_reason_pool_records_and_fix_chain() {
        let prompt = crate::brief::compose_triage_prompt(&crate::brief::TriagePromptInput {
            task_key: "spec-slug/1.1".to_owned(),
            title: "受阻候选任务".to_owned(),
            expert_label: "feature-builder".to_owned(),
            brief: Some("受阻切片简报".to_owned()),
            acceptance_criteria: vec!["判据一".to_owned()],
            blocked_reason: "cargo gate 失败".to_owned(),
            pool: crate::brief::TriagePoolSnapshot {
                pending: 2,
                in_progress: 0,
                blocked: 1,
                unmet_pending: 1,
            },
            records: vec![crate::brief::TriageRecordLine {
                verb: "submit".to_owned(),
                to_status: Some("blocked".to_owned()),
                note: Some("cargo gate 失败".to_owned()),
            }],
            fix_chain: Some(crate::brief::TriageFixChain {
                depth: 1,
                limit: 6,
                remaining: 5,
            }),
            no_progress: false,
            last_failure: None,
        });
        assert!(prompt.contains("受阻切片简报"), "{prompt}");
        assert!(prompt.contains("cargo gate 失败"), "{prompt}");
        assert!(
            prompt.contains("待执行 2 · 执行中 0 · 阻塞 1 · 前置未满足 1"),
            "{prompt}"
        );
        assert!(
            prompt.contains("[submit] → blocked — cargo gate 失败"),
            "{prompt}"
        );
        assert!(
            prompt.contains("fix 链深: 1（上限 6，剩余余量 5）"),
            "{prompt}"
        );
    }

    use super::*;
    use chrono::{Duration, Utc};
    use forge_task::machines::{TaskAction, TaskStatus};
    use forge_task::transition::{TransitionInput, transition_programmatic, transition_via_tool};

    struct TestClock(DateTime<Utc>);

    impl Clock for TestClock {
        fn now(&self) -> DateTime<Utc> {
            self.0
        }
    }

    fn open_test_db(path: &std::path::Path) -> forge_db::SharedConn {
        let spec_m = forge_spec::migrations::spec_migrations();
        let task_m = forge_task::migrations::task_migrations();
        let dispatch_m = crate::migrations::dispatch_migrations();
        forge_db::open_shared(
            path,
            &[
                (forge_spec::migrations::SPEC_DOMAIN, spec_m.as_slice()),
                (forge_task::migrations::TASK_DOMAIN, task_m.as_slice()),
                (crate::migrations::STUDIO_DOMAIN, dispatch_m.as_slice()),
            ],
            "2026-06-01",
        )
        .expect("open test db")
    }

    fn add_test_task(
        conn: &Connection,
        clock: &dyn Clock,
        slug: &str,
        title: &str,
        source_task: Option<&str>,
        block_source: bool,
    ) -> forge_task::add::AddTaskResult {
        forge_task::add::add_task(
            conn,
            clock,
            &AddTaskInput {
                project_key: "proj",
                slug,
                title,
                brief: Some("brief"),
                acceptance_criteria_json: Some(r#"["AC1"]"#),
                priority: None,
                tiers_json: None,
                scope_json: None,
                context_json: None,
                depends_on: &[],
                source_task,
                block_source,
            },
        )
        .expect("add task")
    }

    fn escalate_decision() -> RawTriageDecision {
        RawTriageDecision {
            action: Some("escalate".to_owned()),
            escalation_note: Some("late submit".to_owned()),
            ..RawTriageDecision::default()
        }
    }

    fn setup_blocked_triage_task(
        shared: &forge_db::SharedConn,
        clock: &TestClock,
        slug: &str,
        session: &str,
    ) -> forge_task::add::AddTaskResult {
        let mut conn = shared.lock().expect("lock");
        let task = add_test_task(&conn, clock, slug, "超时测试卡", None, false);
        let input = ClaimStepInput {
            project_key: "proj",
            slug,
            session_id: session,
            worktree: None,
        };
        let _ = crate::claim::claim_step(&mut conn, clock, &input).expect("claim");
        transition_programmatic(
            &conn,
            clock,
            &TransitionInput {
                project_key: "proj",
                task_id: &task.task_id,
                to_status: TaskStatus::Blocked,
                reason: "blocked",
            },
            TaskAction::SubmitTask,
        )
        .expect("block");
        let receipt = crate::claim::claim_step(&mut conn, clock, &input).expect("initial triage");
        let ClaimReceipt::TriageRequired(req) = receipt else {
            panic!("expected TriageRequired, got {receipt:?}");
        };
        assert_eq!(req.attempts_used, 0);
        task
    }

    #[test]
    fn triage_timeout_boundary_retry_and_late_submit_rejected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let shared = open_test_db(&dir.path().join("forge.db"));
        let t0 = DateTime::parse_from_rfc3339("2026-06-01T08:00:00Z")
            .expect("t0")
            .with_timezone(&Utc);
        let slug = "triage-timeout-retry";
        let session = "claude-code:s1";
        let task = setup_blocked_triage_task(&shared, &TestClock(t0), slug, session);

        let at_boundary = TestClock(t0 + Duration::seconds(TRIAGE_TIMEOUT_SECS));
        let mut conn = shared.lock().expect("lock");
        let input = ClaimStepInput {
            project_key: "proj",
            slug,
            session_id: session,
            worktree: None,
        };
        let pending = pending_of(&conn, &at_boundary, "proj", &task.task_id)
            .expect("pending_of")
            .expect("boundary must remain pending");
        assert_eq!(pending.requested_session.as_deref(), Some(session));
        let receipt = crate::claim::claim_step(&mut conn, &at_boundary, &input).expect("boundary");
        assert!(matches!(receipt, ClaimReceipt::TriageInProgress { .. }));

        let after_timeout = TestClock(t0 + Duration::seconds(TRIAGE_TIMEOUT_SECS + 1));
        assert!(
            pending_of(&conn, &after_timeout, "proj", &task.task_id)
                .expect("pending_of")
                .is_none()
        );
        let late_err = submit_decision(
            &mut conn,
            &after_timeout,
            &SubmitTriageInput {
                project_key: "proj",
                slug,
                local_id: &task.local_id,
                session_id: session,
                decision: &escalate_decision(),
                report: "late report",
            },
        )
        .expect_err("late submit must be rejected");
        assert!(matches!(late_err, DispatchError::TriageNotPending));

        let receipt =
            crate::claim::claim_step(&mut conn, &after_timeout, &input).expect("timeout #1");
        let ClaimReceipt::TriageRequired(req) = receipt else {
            panic!("expected TriageRequired on timeout #1, got {receipt:?}");
        };
        assert_eq!(req.attempts_used, 1);
    }

    #[test]
    fn triage_timeout_over_limit_opens_escalation_and_returns_awaiting_human() {
        let dir = tempfile::tempdir().expect("tempdir");
        let shared = open_test_db(&dir.path().join("forge.db"));
        let t0 = DateTime::parse_from_rfc3339("2026-06-01T08:00:00Z")
            .expect("t0")
            .with_timezone(&Utc);
        let slug = "triage-timeout-limit";
        let session = "claude-code:s1";
        let task = setup_blocked_triage_task(&shared, &TestClock(t0), slug, session);

        let mut conn = shared.lock().expect("lock");
        let input = ClaimStepInput {
            project_key: "proj",
            slug,
            session_id: session,
            worktree: None,
        };
        let step = Duration::seconds(TRIAGE_TIMEOUT_SECS + 1);
        let t1 = TestClock(t0 + step);
        let t2 = TestClock(t1.0 + step);
        let t3 = TestClock(t2.0 + step);

        let r1 = crate::claim::claim_step(&mut conn, &t1, &input).expect("timeout #1");
        assert!(matches!(r1, ClaimReceipt::TriageRequired(r) if r.attempts_used == 1));
        let r2 = crate::claim::claim_step(&mut conn, &t2, &input).expect("timeout #2");
        assert!(matches!(r2, ClaimReceipt::TriageRequired(r) if r.attempts_used == 2));
        let r3 = crate::claim::claim_step(&mut conn, &t3, &input).expect("timeout #3");
        let ClaimReceipt::AwaitingHuman { items } = r3 else {
            panic!("expected AwaitingHuman on timeout #3, got {r3:?}");
        };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, KIND_OVER_LIMIT);

        let triage_events = EventLog::new(&conn, &t3)
            .list_by_entity("proj", Stream::Triage, &task.task_id)
            .expect("triage events");
        let timeouts: Vec<TriageSubmittedPayload> = triage_events
            .iter()
            .filter(|e| e.event_type == EventType::TriageSubmitted)
            .map(|e| serde_json::from_str(&e.payload_json).expect("payload"))
            .collect();
        assert_eq!(timeouts.len(), 3);
        assert!(
            timeouts
                .iter()
                .all(|p| p.outcome == "timeout" && p.counted && !p.cached)
        );

        let esc_events = EventLog::new(&conn, &t3)
            .list_by_scope("proj", Stream::Escalation, Some(slug))
            .expect("escalation events");
        assert!(esc_events.iter().any(|e| {
            e.event_type == EventType::EscalationOpened && e.payload_json.contains(KIND_OVER_LIMIT)
        }));

        let late_err = submit_decision(
            &mut conn,
            &t3,
            &SubmitTriageInput {
                project_key: "proj",
                slug,
                local_id: &task.local_id,
                session_id: session,
                decision: &escalate_decision(),
                report: "late after over limit",
            },
        )
        .expect_err("late submit after over-limit must be rejected");
        assert!(matches!(late_err, DispatchError::TriageNotPending));

        let next = crate::claim::claim_step(&mut conn, &t3, &input).expect("subsequent claim");
        assert!(matches!(next, ClaimReceipt::AwaitingHuman { .. }));
    }

    #[test]
    fn has_live_successor_treats_suspended_fix_card_as_live() {
        let dir = tempfile::tempdir().expect("tempdir");
        let shared = open_test_db(&dir.path().join("forge.db"));
        let clock = TestClock(
            DateTime::parse_from_rfc3339("2026-06-01T08:00:00Z")
                .expect("t0")
                .with_timezone(&Utc),
        );
        let slug = "suspended-fix";
        let mut conn = shared.lock().expect("lock");
        let source = add_test_task(&conn, &clock, slug, "源卡", None, false);
        let fix = add_test_task(&conn, &clock, slug, "修复卡", Some(&source.local_id), true);
        transition_via_tool(
            &conn,
            &clock,
            &TransitionInput {
                project_key: "proj",
                task_id: &fix.task_id,
                to_status: TaskStatus::Suspended,
                reason: "暂停修复卡",
            },
        )
        .expect("suspend fix card");

        assert!(has_live_successor(&conn, &source.task_id).expect("has_live_successor"));
        let branch = triage_branch(
            &mut conn,
            &clock,
            &ClaimStepInput {
                project_key: "proj",
                slug,
                session_id: "claude-code:s1",
                worktree: None,
            },
        )
        .expect("triage_branch");
        assert!(branch.is_none());
    }

    #[test]
    fn blocked_source_with_completed_fix_and_unsatisfied_depends_on_skips_triage() {
        let dir = tempfile::tempdir().expect("tempdir");
        let shared = open_test_db(&dir.path().join("forge.db"));
        let clock = TestClock(
            DateTime::parse_from_rfc3339("2026-06-01T08:00:00Z")
                .expect("t0")
                .with_timezone(&Utc),
        );
        let slug = "blocked-with-prereq";
        let mut conn = shared.lock().expect("lock");
        let prereq = add_test_task(&conn, &clock, slug, "前置卡", None, false);
        let source = forge_task::add::add_task(
            &conn,
            &clock,
            &AddTaskInput {
                project_key: "proj",
                slug,
                title: "源卡",
                brief: Some("brief"),
                acceptance_criteria_json: Some(r#"["AC1"]"#),
                priority: None,
                tiers_json: None,
                scope_json: None,
                context_json: None,
                depends_on: &[prereq.local_id.as_str()],
                source_task: None,
                block_source: false,
            },
        )
        .expect("add source");
        let fix = add_test_task(&conn, &clock, slug, "修复卡", Some(&source.local_id), true);
        conn.execute(
            "UPDATE task_tasks SET task_status = 'completed' WHERE id = ?1",
            params![fix.task_id],
        )
        .expect("complete fix card");

        assert!(!has_live_successor(&conn, &source.task_id).expect("no live successor"));
        assert!(has_unsatisfied_prerequisite(&conn, &source.task_id).expect("unsatisfied prereq"));
        let branch = triage_branch(
            &mut conn,
            &clock,
            &ClaimStepInput {
                project_key: "proj",
                slug,
                session_id: "claude-code:s1",
                worktree: None,
            },
        )
        .expect("triage_branch");
        assert_eq!(branch, None);
    }

    #[test]
    fn blocked_source_with_rejected_fix_card_is_triage_candidate() {
        let dir = tempfile::tempdir().expect("tempdir");
        let shared = open_test_db(&dir.path().join("forge.db"));
        let clock = TestClock(
            DateTime::parse_from_rfc3339("2026-06-01T08:00:00Z")
                .expect("t0")
                .with_timezone(&Utc),
        );
        let slug = "rejected-fix";
        let mut conn = shared.lock().expect("lock");
        let source = add_test_task(&conn, &clock, slug, "源卡", None, false);
        let fix = add_test_task(&conn, &clock, slug, "修复卡", Some(&source.local_id), true);
        conn.execute(
            "UPDATE task_tasks SET task_status = 'rejected' WHERE id = ?1",
            params![fix.task_id],
        )
        .expect("reject fix card");

        assert!(!has_live_successor(&conn, &source.task_id).expect("no live successor"));
        assert!(
            !has_unsatisfied_prerequisite(&conn, &source.task_id)
                .expect("rejected prereq satisfied")
        );
        let branch = triage_branch(
            &mut conn,
            &clock,
            &ClaimStepInput {
                project_key: "proj",
                slug,
                session_id: "claude-code:s1",
                worktree: None,
            },
        )
        .expect("triage_branch");
        let Some(ClaimReceipt::TriageRequired(receipt)) = branch else {
            panic!("被拒绝的修复卡不应挡住处置候选：{branch:?}");
        };
        assert_eq!(receipt.task_id, source.task_id);
        assert_eq!(receipt.slug, slug);
    }
}
