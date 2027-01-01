//! `dispatch_events` 单表：封闭词表、只追加写入与三条按索引的单流查询。
//!
//! 追加走 `BEGIN IMMEDIATE` 短事务（写入 ≤ 5 秒，事务内无慢操作）；
//! 三条查询分别命中 `idx_dispatch_events_session` / `idx_dispatch_events_scope` /
//! `idx_dispatch_events_entity`，SQL 以常量单源，供读侧折叠与 `EXPLAIN QUERY PLAN` 核验复用。

use std::fmt;

use chrono::SecondsFormat;
use forge_infra::ports::Clock;
use rusqlite::{Connection, params};

use crate::errors::DispatchError;

/// 封闭六条业务流。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stream {
    Run,
    Attempt,
    Triage,
    Schedule,
    Progress,
    Escalation,
}

impl Stream {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::Attempt => "attempt",
            Self::Triage => "triage",
            Self::Schedule => "schedule",
            Self::Progress => "progress",
            Self::Escalation => "escalation",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "run" => Some(Self::Run),
            "attempt" => Some(Self::Attempt),
            "triage" => Some(Self::Triage),
            "schedule" => Some(Self::Schedule),
            "progress" => Some(Self::Progress),
            "escalation" => Some(Self::Escalation),
            _ => None,
        }
    }
}

impl fmt::Display for Stream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// `progress` 流迁入场景码（封闭词表，取自 task-dispatch spec 3.2 复用对照）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProgressScenario {
    ClaimNew,
    ClaimSpawned,
    ClaimInterrupted,
    TaskComplete,
    SettleOutOfBand,
    BlockedWithFix,
    BlockedAutoFixed,
    BlockedSplit,
    BlockedWaitExternal,
    BlockedAskUser,
    BlockedScopeExpanded,
    LoopBlockedPool,
    LoopFinishAll,
    LoopTriage,
    SuspendLandingRejected,
    SuspendRecurrenceEscalation,
    PoolPending,
}

impl ProgressScenario {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ClaimNew => "claim/new",
            Self::ClaimSpawned => "claim/spawned",
            Self::ClaimInterrupted => "claim/interrupted",
            Self::TaskComplete => "task/complete",
            Self::SettleOutOfBand => "settle/out-of-band",
            Self::BlockedWithFix => "blocked/with-fix",
            Self::BlockedAutoFixed => "blocked/auto-fixed",
            Self::BlockedSplit => "blocked/split",
            Self::BlockedWaitExternal => "blocked/wait-external",
            Self::BlockedAskUser => "blocked/ask-user",
            Self::BlockedScopeExpanded => "blocked/scope-expanded",
            Self::LoopBlockedPool => "loop/blocked-pool",
            Self::LoopFinishAll => "loop/finish-all",
            Self::LoopTriage => "loop/triage",
            Self::SuspendLandingRejected => "suspend/landing-rejected",
            Self::SuspendRecurrenceEscalation => "suspend/recurrence-escalation",
            Self::PoolPending => "pool/pending",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        const ALL: [ProgressScenario; 17] = [
            ProgressScenario::ClaimNew,
            ProgressScenario::ClaimSpawned,
            ProgressScenario::ClaimInterrupted,
            ProgressScenario::TaskComplete,
            ProgressScenario::SettleOutOfBand,
            ProgressScenario::BlockedWithFix,
            ProgressScenario::BlockedAutoFixed,
            ProgressScenario::BlockedSplit,
            ProgressScenario::BlockedWaitExternal,
            ProgressScenario::BlockedAskUser,
            ProgressScenario::BlockedScopeExpanded,
            ProgressScenario::LoopBlockedPool,
            ProgressScenario::LoopFinishAll,
            ProgressScenario::LoopTriage,
            ProgressScenario::SuspendLandingRejected,
            ProgressScenario::SuspendRecurrenceEscalation,
            ProgressScenario::PoolPending,
        ];
        ALL.into_iter().find(|code| code.as_str() == value)
    }
}

/// 六流 `event_type` 封闭词表：流由事件类型唯一确定，写入侧不单独选流。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventType {
    RunOpened,
    RunDriverAttached,
    RunDriverDetached,
    RunEnded,
    RunNonProgressStop,
    RunFlywheelRecorded,
    AttemptClaimed,
    AttemptExpectedType,
    AttemptWorkerStarted,
    AttemptInputIgnored,
    AttemptAgentTypeMismatch,
    AttemptSubmitReminded,
    AttemptWorkerStopped,
    AttemptSettled,
    AttemptStalled,
    AttemptReleased,
    TriageRequested,
    TriageAnalystDispatched,
    TriageSubmitted,
    TriageCacheReplayed,
    ScheduleCreated,
    ScheduleUpdated,
    ScheduleNodeDone,
    ScheduleStopped,
    Progress(ProgressScenario),
    EscalationOpened,
    EscalationResolved,
}

impl EventType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RunOpened => "run.opened",
            Self::RunDriverAttached => "run.driver_attached",
            Self::RunDriverDetached => "run.driver_detached",
            Self::RunEnded => "run.ended",
            Self::RunNonProgressStop => "run.non_progress_stop",
            Self::RunFlywheelRecorded => "run.flywheel_recorded",
            Self::AttemptClaimed => "attempt.claimed",
            Self::AttemptExpectedType => "attempt.expected_type",
            Self::AttemptWorkerStarted => "attempt.worker_started",
            Self::AttemptInputIgnored => "attempt.input_ignored",
            Self::AttemptAgentTypeMismatch => "attempt.agent_type_mismatch",
            Self::AttemptSubmitReminded => "attempt.submit_reminded",
            Self::AttemptWorkerStopped => "attempt.worker_stopped",
            Self::AttemptSettled => "attempt.settled",
            Self::AttemptStalled => "attempt.stalled",
            Self::AttemptReleased => "attempt.released",
            Self::TriageRequested => "triage.requested",
            Self::TriageAnalystDispatched => "triage.analyst_dispatched",
            Self::TriageSubmitted => "triage.submitted",
            Self::TriageCacheReplayed => "triage.cache_replayed",
            Self::ScheduleCreated => "schedule.created",
            Self::ScheduleUpdated => "schedule.updated",
            Self::ScheduleNodeDone => "schedule.node_done",
            Self::ScheduleStopped => "schedule.stopped",
            Self::Progress(scenario) => scenario.as_str(),
            Self::EscalationOpened => "escalation.opened",
            Self::EscalationResolved => "escalation.resolved",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        if let Some(scenario) = ProgressScenario::parse(value) {
            return Some(Self::Progress(scenario));
        }
        match value {
            "run.opened" => Some(Self::RunOpened),
            "run.driver_attached" => Some(Self::RunDriverAttached),
            "run.driver_detached" => Some(Self::RunDriverDetached),
            "run.ended" => Some(Self::RunEnded),
            "run.non_progress_stop" => Some(Self::RunNonProgressStop),
            "run.flywheel_recorded" => Some(Self::RunFlywheelRecorded),
            "attempt.claimed" => Some(Self::AttemptClaimed),
            "attempt.expected_type" => Some(Self::AttemptExpectedType),
            "attempt.worker_started" => Some(Self::AttemptWorkerStarted),
            "attempt.input_ignored" => Some(Self::AttemptInputIgnored),
            "attempt.agent_type_mismatch" => Some(Self::AttemptAgentTypeMismatch),
            "attempt.submit_reminded" => Some(Self::AttemptSubmitReminded),
            "attempt.worker_stopped" => Some(Self::AttemptWorkerStopped),
            "attempt.settled" => Some(Self::AttemptSettled),
            "attempt.stalled" => Some(Self::AttemptStalled),
            "attempt.released" => Some(Self::AttemptReleased),
            "triage.requested" => Some(Self::TriageRequested),
            "triage.analyst_dispatched" => Some(Self::TriageAnalystDispatched),
            "triage.submitted" => Some(Self::TriageSubmitted),
            "triage.cache_replayed" => Some(Self::TriageCacheReplayed),
            "schedule.created" => Some(Self::ScheduleCreated),
            "schedule.updated" => Some(Self::ScheduleUpdated),
            "schedule.node_done" => Some(Self::ScheduleNodeDone),
            "schedule.stopped" => Some(Self::ScheduleStopped),
            "escalation.opened" => Some(Self::EscalationOpened),
            "escalation.resolved" => Some(Self::EscalationResolved),
            _ => None,
        }
    }

    #[must_use]
    pub const fn stream(self) -> Stream {
        match self {
            Self::RunOpened
            | Self::RunDriverAttached
            | Self::RunDriverDetached
            | Self::RunEnded
            | Self::RunNonProgressStop
            | Self::RunFlywheelRecorded => Stream::Run,
            Self::AttemptClaimed
            | Self::AttemptExpectedType
            | Self::AttemptWorkerStarted
            | Self::AttemptInputIgnored
            | Self::AttemptAgentTypeMismatch
            | Self::AttemptSubmitReminded
            | Self::AttemptWorkerStopped
            | Self::AttemptSettled
            | Self::AttemptStalled
            | Self::AttemptReleased => Stream::Attempt,
            Self::TriageRequested
            | Self::TriageAnalystDispatched
            | Self::TriageSubmitted
            | Self::TriageCacheReplayed => Stream::Triage,
            Self::ScheduleCreated
            | Self::ScheduleUpdated
            | Self::ScheduleNodeDone
            | Self::ScheduleStopped => Stream::Schedule,
            Self::Progress(_) => Stream::Progress,
            Self::EscalationOpened | Self::EscalationResolved => Stream::Escalation,
        }
    }
}

/// 追加入参：流与词表由 `event_type` 封闭确定，slug 约束在写入前 fail-closed 校验。
#[derive(Debug, Clone)]
pub struct DispatchAppend {
    pub project_key: String,
    pub slug: Option<String>,
    pub event_type: EventType,
    pub entity_id: Option<String>,
    pub session_id: Option<String>,
    pub payload: serde_json::Value,
}

/// 一行事件：`seq` 为全局单调排序锚（固定时钟同时间戳下仍确定）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchEvent {
    pub seq: i64,
    pub id: String,
    pub project_key: String,
    pub slug: Option<String>,
    pub stream: Stream,
    pub event_type: EventType,
    pub entity_id: Option<String>,
    pub session_id: Option<String>,
    pub payload_json: String,
    pub created_at: String,
}

/// 会话反查（`idx_dispatch_events_session`）。
pub const SQL_LIST_BY_SESSION: &str = "SELECT seq, id, project_key, slug, stream, event_type, entity_id, session_id, payload_json, created_at FROM dispatch_events WHERE session_id = ?1 AND stream = ?2 ORDER BY seq ASC";

/// 容器单流折叠（`idx_dispatch_events_scope`）。
pub const SQL_LIST_BY_SCOPE: &str = "SELECT seq, id, project_key, slug, stream, event_type, entity_id, session_id, payload_json, created_at FROM dispatch_events WHERE project_key = ?1 AND stream = ?2 AND slug IS ?3 ORDER BY seq ASC";

/// 实体反查（`idx_dispatch_events_entity`）。
pub const SQL_LIST_BY_ENTITY: &str = "SELECT seq, id, project_key, slug, stream, event_type, entity_id, session_id, payload_json, created_at FROM dispatch_events WHERE project_key = ?1 AND stream = ?2 AND entity_id = ?3 ORDER BY seq ASC";
/// 写前查重：同 entity_id 的最新一行（escalation.opened 幂等判定）。
pub const SQL_LATEST_BY_ENTITY: &str = "SELECT event_type FROM dispatch_events WHERE project_key = ?1 AND stream = 'escalation' AND entity_id = ?2 ORDER BY seq DESC LIMIT 1";

pub struct EventLog<'c> {
    conn: &'c Connection,
    clock: &'c dyn Clock,
}

impl fmt::Debug for EventLog<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventLog").finish_non_exhaustive()
    }
}

impl<'c> EventLog<'c> {
    #[must_use]
    pub fn new(conn: &'c Connection, clock: &'c dyn Clock) -> Self {
        Self { conn, clock }
    }

    /// 短事务追加一行事件；事务内仅一条 INSERT，失败整体回滚。
    pub fn append(&self, event: &DispatchAppend) -> Result<DispatchEvent, DispatchError> {
        validate_slug(event)?;
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let outcome = self.append_in_open_transaction(event);
        if outcome.is_ok() {
            self.conn.execute_batch("COMMIT")?;
        } else {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        outcome
    }

    /// 在调用方已开启的写事务内追加：同一事务需原子落盘多条事件时复用。
    pub fn append_in_open_transaction(
        &self,
        event: &DispatchAppend,
    ) -> Result<DispatchEvent, DispatchError> {
        validate_slug(event)?;
        let payload_json = serde_json::to_string(&event.payload)?;
        let created_at = self
            .clock
            .now()
            .to_rfc3339_opts(SecondsFormat::Millis, true);
        self.append_in_transaction(event, &payload_json, &created_at)
    }

    pub fn list_by_session(
        &self,
        session_id: &str,
        stream: Stream,
    ) -> Result<Vec<DispatchEvent>, DispatchError> {
        self.query(SQL_LIST_BY_SESSION, params![session_id, stream.as_str()])
    }

    pub fn list_by_scope(
        &self,
        project_key: &str,
        stream: Stream,
        slug: Option<&str>,
    ) -> Result<Vec<DispatchEvent>, DispatchError> {
        self.query(
            SQL_LIST_BY_SCOPE,
            params![project_key, stream.as_str(), slug],
        )
    }

    pub fn list_by_entity(
        &self,
        project_key: &str,
        stream: Stream,
        entity_id: &str,
    ) -> Result<Vec<DispatchEvent>, DispatchError> {
        self.query(
            SQL_LIST_BY_ENTITY,
            params![project_key, stream.as_str(), entity_id],
        )
    }

    fn append_in_transaction(
        &self,
        event: &DispatchAppend,
        payload_json: &str,
        created_at: &str,
    ) -> Result<DispatchEvent, DispatchError> {
        let id = uuid::Uuid::new_v4().to_string();
        self.conn.execute(
            "INSERT INTO dispatch_events (id, project_key, slug, stream, event_type, \
             entity_id, session_id, payload_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                event.project_key,
                event.slug,
                event.event_type.stream().as_str(),
                event.event_type.as_str(),
                event.entity_id,
                event.session_id,
                payload_json,
                created_at,
            ],
        )?;
        Ok(DispatchEvent {
            seq: self.conn.last_insert_rowid(),
            id,
            project_key: event.project_key.clone(),
            slug: event.slug.clone(),
            stream: event.event_type.stream(),
            event_type: event.event_type,
            entity_id: event.entity_id.clone(),
            session_id: event.session_id.clone(),
            payload_json: payload_json.to_owned(),
            created_at: created_at.to_owned(),
        })
    }

    fn query(
        &self,
        sql: &str,
        params: impl rusqlite::Params,
    ) -> Result<Vec<DispatchEvent>, DispatchError> {
        let mut statement = self.conn.prepare(sql)?;
        let rows = statement.query_map(params, map_event_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }
}

fn map_event_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DispatchEvent> {
    let stream_text: String = row.get(4)?;
    let event_type_text: String = row.get(5)?;
    let stream = Stream::parse(&stream_text).ok_or(rusqlite::Error::FromSqlConversionFailure(
        4,
        rusqlite::types::Type::Text,
        format!("stored stream `{stream_text}` is not in the closed vocabulary").into(),
    ))?;
    let event_type =
        EventType::parse(&event_type_text).ok_or(rusqlite::Error::FromSqlConversionFailure(
            5,
            rusqlite::types::Type::Text,
            format!("stored event_type `{event_type_text}` is not in the closed vocabulary").into(),
        ))?;
    Ok(DispatchEvent {
        seq: row.get(0)?,
        id: row.get(1)?,
        project_key: row.get(2)?,
        slug: row.get(3)?,
        stream,
        event_type,
        entity_id: row.get(6)?,
        session_id: row.get(7)?,
        payload_json: row.get(8)?,
        created_at: row.get(9)?,
    })
}

/// 与 `ck_dispatch_events_slug` 同语义的写入前校验：非法形状在事务开启前拒绝，零落库。
fn validate_slug(event: &DispatchAppend) -> Result<(), DispatchError> {
    let stream = event.event_type.stream();
    let valid = match event.slug.as_deref() {
        None => stream == Stream::Schedule,
        Some(slug) => stream != Stream::Schedule && !slug.is_empty(),
    };
    if valid {
        Ok(())
    } else {
        Err(DispatchError::SlugConstraint(stream))
    }
}
