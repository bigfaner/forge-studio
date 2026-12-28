//! `run` 流：运行与会话绑定的现值折叠、编排进入时的绑定写入与无任务收尾的结束写入。
//! 折叠是纯函数；写入路径全部 `BEGIN IMMEDIATE` 短事务（绑定在领取事务内调用，不自行开关）。

use forge_infra::ports::Clock;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::claim::task_status;
use crate::errors::DispatchError;
use crate::escalations::fold_open;
use crate::events::{DispatchAppend, DispatchEvent, EventLog, EventType, Stream};
use crate::session_identity;

/// 运行现值：`run_id` 由 `run.opened` 开启、逢 `run.ended` 清空；`driver` 是当前活跃驱动会话。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunState {
    pub run_id: Option<String>,
    pub driver: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunOpenedPayload {
    pub agent: String,
    pub reopen: bool,
    pub base_wave_seq: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunDriverAttachedPayload {
    pub agent: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunEndedPayload {
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunDriverDetachedPayload {
    pub agent: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunNonProgressStopPayload {
    pub agent: String,
    pub reason_kind: String,
}

/// 运行状态推导（spec 2.4）：待裁决 ＞ 已结束 ＞ 运行中，从未开启另计。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    Running,
    AwaitingHuman,
    Ended,
    NeverOpened,
}

impl RunStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::AwaitingHuman => "awaiting_human",
            Self::Ended => "ended",
            Self::NeverOpened => "never_opened",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Running => "运行中",
            Self::AwaitingHuman => "待裁决",
            Self::Ended => "已结束",
            Self::NeverOpened => "未开启",
        }
    }
}

/// 纯折叠：按全局 `seq` 序重放容器 `run` 流，得运行与会话绑定现值。
#[must_use]
pub fn fold(events: &[DispatchEvent]) -> RunState {
    let mut state = RunState::default();
    for event in events {
        match event.event_type {
            EventType::RunOpened => {
                state.run_id.clone_from(&event.entity_id);
                state.driver.clone_from(&event.session_id);
            }
            EventType::RunDriverAttached if event.entity_id == state.run_id => {
                state.driver.clone_from(&event.session_id);
            }
            EventType::RunDriverDetached if event.entity_id == state.run_id => {
                state.driver = None;
            }
            EventType::RunEnded => {
                state = RunState::default();
            }
            _ => {}
        }
    }
    state
}

/// 无新进展连续拦停计数（design 2.4 第 6 条）：`seq` 晚于最近一次推进的拦停行数。
#[must_use]
pub fn non_progress_stop_count(run_events: &[DispatchEvent], last_progress_seq: i64) -> usize {
    run_events
        .iter()
        .filter(|event| {
            event.event_type == EventType::RunNonProgressStop && event.seq > last_progress_seq
        })
        .count()
}

/// 最近一次同类无进展拦停的 `seq`（`reason_kind` 匹配）；从未拦停返回 0。
#[must_use]
pub fn last_non_progress_stop_seq(run_events: &[DispatchEvent], reason_kind: &str) -> i64 {
    run_events
        .iter()
        .rev()
        .find(|event| {
            event.event_type == EventType::RunNonProgressStop
                && serde_json::from_str::<RunNonProgressStopPayload>(&event.payload_json)
                    .is_ok_and(|payload| payload.reason_kind == reason_kind)
        })
        .map_or(0, |event| event.seq)
}

/// 会话号的执行器标签（`claude-code:<id>` → `claude-code`），委托 `session_identity::executor_label`。
#[must_use]
pub fn agent_of(session_id: &str) -> &str {
    session_identity::executor_label(session_id)
}

/// `run` 流写入器：连接与时钟注入。
pub struct RunLog<'c> {
    conn: &'c Connection,
    clock: &'c dyn Clock,
}

impl std::fmt::Debug for RunLog<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunLog").finish_non_exhaustive()
    }
}

impl<'c> RunLog<'c> {
    #[must_use]
    pub fn new(conn: &'c Connection, clock: &'c dyn Clock) -> Self {
        Self { conn, clock }
    }

    /// 成功进入调度（`claimed` / `triage_required`）时的绑定：容器无运行 → `run.opened`
    /// （首次开启或结束重开）；有运行且活跃驱动非本会话 → `run.driver_attached`；
    /// 本会话已是驱动 → 零写入。返回绑定后的当前 `run_id`。
    pub fn bind_in_open_transaction(
        &self,
        project_key: &str,
        slug: &str,
        session_id: &str,
    ) -> Result<String, DispatchError> {
        let events = self
            .log()
            .list_by_scope(project_key, Stream::Run, Some(slug))?;
        let state = fold(&events);
        if let Some(run_id) = &state.run_id {
            if state.driver.as_deref() != Some(session_id) {
                self.append(
                    project_key,
                    slug,
                    EventType::RunDriverAttached,
                    Some(run_id.clone()),
                    Some(session_id),
                    serde_json::to_value(RunDriverAttachedPayload {
                        agent: session_identity::executor_label(session_id).to_owned(),
                    })?,
                )?;
            }
            Ok(run_id.clone())
        } else {
            let run_id = uuid::Uuid::new_v4().to_string();
            self.append(
                project_key,
                slug,
                EventType::RunOpened,
                Some(run_id.clone()),
                Some(session_id),
                serde_json::to_value(RunOpenedPayload {
                    agent: session_identity::executor_label(session_id).to_owned(),
                    reopen: !events.is_empty(),
                    base_wave_seq: base_wave_seq(self.conn, project_key, slug)?,
                })?,
            )?;
            Ok(run_id)
        }
    }

    /// 无任务收尾：容器存在未结束运行时写 `run.ended` 解绑；从未开启（或已结束）的
    /// 容器零写入。返回是否写入。
    pub fn end_open_run(
        &self,
        project_key: &str,
        slug: &str,
        session_id: Option<&str>,
        reason: &str,
    ) -> Result<bool, DispatchError> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let outcome = self.end_open_run_in_open_transaction(project_key, slug, session_id, reason);
        if outcome.is_ok() {
            self.conn.execute_batch("COMMIT")?;
        } else {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        outcome
    }

    /// 在调用方已开启的写事务内收尾（与绑定同事务原子落盘时复用）。
    pub fn end_open_run_in_open_transaction(
        &self,
        project_key: &str,
        slug: &str,
        session_id: Option<&str>,
        reason: &str,
    ) -> Result<bool, DispatchError> {
        let state = fold(
            &self
                .log()
                .list_by_scope(project_key, Stream::Run, Some(slug))?,
        );
        let Some(run_id) = state.run_id else {
            return Ok(false);
        };
        self.append(
            project_key,
            slug,
            EventType::RunEnded,
            Some(run_id),
            session_id,
            serde_json::to_value(RunEndedPayload {
                reason: reason.to_owned(),
            })?,
        )?;
        Ok(true)
    }

    fn log(&self) -> EventLog<'c> {
        EventLog::new(self.conn, self.clock)
    }

    fn append(
        &self,
        project_key: &str,
        slug: &str,
        event_type: EventType,
        entity_id: Option<String>,
        session_id: Option<&str>,
        payload: serde_json::Value,
    ) -> Result<(), DispatchError> {
        self.log().append_in_open_transaction(&DispatchAppend {
            project_key: project_key.to_owned(),
            slug: Some(slug.to_owned()),
            event_type,
            entity_id,
            session_id: session_id.map(str::to_owned),
            payload,
        })?;
        Ok(())
    }

    /// 解绑重连例外（裁决 53）：容器运行未结束且当前无活跃驱动时重绑本会话，
    /// 返回是否写入；驱动在场（含本会话已是驱动）或无运行时零写入。
    pub fn reattach_if_detached(
        &self,
        project_key: &str,
        slug: &str,
        session_id: &str,
    ) -> Result<bool, DispatchError> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let outcome = self.reattach_in_open_transaction(project_key, slug, session_id);
        if outcome.is_ok() {
            self.conn.execute_batch("COMMIT")?;
        } else {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        outcome
    }

    fn reattach_in_open_transaction(
        &self,
        project_key: &str,
        slug: &str,
        session_id: &str,
    ) -> Result<bool, DispatchError> {
        let state = fold(
            &self
                .log()
                .list_by_scope(project_key, Stream::Run, Some(slug))?,
        );
        let Some(run_id) = state.run_id.filter(|_| state.driver.is_none()) else {
            return Ok(false);
        };
        self.append(
            project_key,
            slug,
            EventType::RunDriverAttached,
            Some(run_id),
            Some(session_id),
            serde_json::to_value(RunDriverAttachedPayload {
                agent: session_identity::executor_label(session_id).to_owned(),
            })?,
        )?;
        Ok(true)
    }
}

/// 本会话的活跃绑定：最近一次成功进入调度且容器现值核对仍由本会话驱动的容器
/// （design §3.2 的 hook_stop 反查规则；同会话多容器时指向最新一次）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionBinding {
    pub project_key: String,
    pub slug: String,
    pub run_id: String,
}

/// 会话活跃绑定反查（`idx_dispatch_events_session`）：先按会话 `run` 流取最近的
/// 绑定候选，再用容器 `run` 流核对运行未结束且活跃驱动仍为本会话。
pub fn active_binding(
    conn: &Connection,
    clock: &dyn Clock,
    session_id: &str,
) -> Result<Option<SessionBinding>, DispatchError> {
    let events = EventLog::new(conn, clock).list_by_session(session_id, Stream::Run)?;
    let mut latest: Option<SessionBinding> = None;
    for event in &events {
        match event.event_type {
            EventType::RunOpened | EventType::RunDriverAttached
                if event.session_id.as_deref() == Some(session_id) =>
            {
                latest = Some(SessionBinding {
                    project_key: event.project_key.clone(),
                    slug: event.slug.clone().unwrap_or_default(),
                    run_id: event.entity_id.clone().unwrap_or_default(),
                });
            }
            EventType::RunEnded | EventType::RunDriverDetached
                if latest.as_ref().is_some_and(|binding| {
                    event.entity_id.as_deref() == Some(binding.run_id.as_str())
                }) =>
            {
                latest = None;
            }
            _ => {}
        }
    }
    let Some(binding) = latest else {
        return Ok(None);
    };
    let state = fold(&EventLog::new(conn, clock).list_by_scope(
        &binding.project_key,
        Stream::Run,
        Some(&binding.slug),
    )?);
    let still_driving = state.run_id.as_deref() == Some(binding.run_id.as_str())
        && state.driver.as_deref() == Some(session_id);
    Ok(still_driving.then_some(binding))
}

const DETACH_REASON: &str = "stop_task_loop";

/// `stop_task_loop`（裁决 53）：只解除本会话的活跃绑定并记 `run.driver_detached`，
/// 不结束容器运行、不动任务与并发名额；无活跃绑定返回 `NotBound`，零写入。
pub fn stop_task_loop(
    conn: &Connection,
    clock: &dyn Clock,
    session_id: &str,
) -> Result<SessionBinding, DispatchError> {
    let Some(binding) = active_binding(conn, clock, session_id)? else {
        return Err(DispatchError::NotBound);
    };
    detach_binding(conn, clock, &binding, session_id, DETACH_REASON)?;
    Ok(binding)
}

pub fn detach_binding(
    conn: &Connection,
    clock: &dyn Clock,
    binding: &SessionBinding,
    session_id: &str,
    reason: &str,
) -> Result<(), DispatchError> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome = detach_active_in_open_transaction(conn, clock, binding, session_id, reason);
    match outcome {
        Ok(()) => {
            conn.execute_batch("COMMIT")?;
            Ok(())
        }
        Err(error) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(error)
        }
    }
}

fn detach_active_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    binding: &SessionBinding,
    session_id: &str,
    reason: &str,
) -> Result<(), DispatchError> {
    let state = fold(&EventLog::new(conn, clock).list_by_scope(
        &binding.project_key,
        Stream::Run,
        Some(&binding.slug),
    )?);
    let still_driving = state.run_id.as_deref() == Some(binding.run_id.as_str())
        && state.driver.as_deref() == Some(session_id);
    if !still_driving {
        return Err(DispatchError::NotBound);
    }
    EventLog::new(conn, clock).append_in_open_transaction(&DispatchAppend {
        project_key: binding.project_key.clone(),
        slug: Some(binding.slug.clone()),
        event_type: EventType::RunDriverDetached,
        entity_id: Some(binding.run_id.clone()),
        session_id: Some(session_id.to_owned()),
        payload: serde_json::to_value(RunDriverDetachedPayload {
            agent: session_identity::executor_label(session_id).to_owned(),
            reason: reason.to_owned(),
        })?,
    })?;
    Ok(())
}

/// 容器运行状态推导（spec 2.4）：待裁决优先于已结束，已结束优先于运行中。
pub fn run_status(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
) -> Result<RunStatus, DispatchError> {
    let log = EventLog::new(conn, clock);
    let run_events = log.list_by_scope(project_key, Stream::Run, Some(slug))?;
    if run_events.is_empty() {
        return Ok(RunStatus::NeverOpened);
    }
    let escalation_events = log.list_by_scope(project_key, Stream::Escalation, Some(slug))?;
    let open_escalations = fold_open(&escalation_events, &|task_id| {
        task_status(conn, project_key, task_id).ok().flatten()
    });
    if !open_escalations.is_empty() {
        return Ok(RunStatus::AwaitingHuman);
    }
    if fold(&run_events).run_id.is_none() {
        return Ok(RunStatus::Ended);
    }
    Ok(RunStatus::Running)
}

/// 开启瞬间容器已有的最大修正波次号（无则 0），作修正波去重边界（design §4）。
fn base_wave_seq(conn: &Connection, project_key: &str, slug: &str) -> Result<u32, DispatchError> {
    container_max_wave_seq(conn, project_key, slug)
}

/// 容器 `task_checkpoints` 中当前最大 `review-wave-N` 波次号（无则 0）。
pub fn container_max_wave_seq(
    conn: &Connection,
    project_key: &str,
    slug: &str,
) -> Result<u32, DispatchError> {
    let max: i64 = conn.query_row(
        "SELECT COALESCE(MAX(wave_seq), 0) FROM task_checkpoints \
         WHERE project_key = ?1 AND slug = ?2 AND mark = 'review-wave-N'",
        params![project_key, slug],
        |row| row.get(0),
    )?;
    Ok(u32::try_from(max).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Stream;

    fn event(
        seq: i64,
        event_type: EventType,
        run_id: &str,
        session_id: Option<&str>,
    ) -> DispatchEvent {
        DispatchEvent {
            seq,
            id: String::new(),
            project_key: "p".to_owned(),
            slug: Some("s".to_owned()),
            stream: Stream::Run,
            event_type,
            entity_id: Some(run_id.to_owned()),
            session_id: session_id.map(str::to_owned),
            payload_json: "{}".to_owned(),
            created_at: String::new(),
        }
    }

    #[test]
    fn empty_run_stream_folds_to_unbound_state() {
        assert_eq!(fold(&[]), RunState::default());
    }

    #[test]
    fn attach_switches_and_detach_clears_only_the_driver() {
        let events = [
            event(1, EventType::RunOpened, "r1", Some("claude-code:s1")),
            event(
                2,
                EventType::RunDriverAttached,
                "r1",
                Some("claude-code:s2"),
            ),
            event(
                3,
                EventType::RunDriverDetached,
                "r1",
                Some("claude-code:s2"),
            ),
        ];
        let state = fold(&events);
        assert_eq!(state.run_id.as_deref(), Some("r1"));
        assert_eq!(state.driver, None);
    }

    #[test]
    fn ended_clears_both_run_and_driver() {
        let events = [
            event(1, EventType::RunOpened, "r1", Some("claude-code:s1")),
            event(2, EventType::RunEnded, "r1", Some("claude-code:s1")),
            event(
                3,
                EventType::RunDriverAttached,
                "r1",
                Some("claude-code:s2"),
            ),
        ];
        assert_eq!(fold(&events), RunState::default());
    }

    #[test]
    fn reopened_run_rebinds_fresh() {
        let events = [
            event(1, EventType::RunOpened, "r1", Some("claude-code:s1")),
            event(2, EventType::RunEnded, "r1", Some("claude-code:s1")),
            event(3, EventType::RunOpened, "r2", Some("claude-code:s2")),
        ];
        let state = fold(&events);
        assert_eq!(state.run_id.as_deref(), Some("r2"));
        assert_eq!(state.driver.as_deref(), Some("claude-code:s2"));
    }

    fn non_progress(seq: i64, reason_kind: &str) -> DispatchEvent {
        let mut event = event(
            seq,
            EventType::RunNonProgressStop,
            "r1",
            Some("claude-code:s1"),
        );
        event.payload_json = serde_json::to_string(&RunNonProgressStopPayload {
            agent: "claude-code".to_owned(),
            reason_kind: reason_kind.to_owned(),
        })
        .expect("payload");
        event
    }

    #[test]
    fn non_progress_count_only_counts_stops_after_the_latest_progress() {
        let events = [
            event(1, EventType::RunOpened, "r1", Some("claude-code:s1")),
            non_progress(2, "awaiting_human"),
            non_progress(3, "schedule_blocked"),
            non_progress(4, "awaiting_human"),
        ];
        assert_eq!(non_progress_stop_count(&events, 1), 3);
        assert_eq!(non_progress_stop_count(&events, 3), 1);
        assert_eq!(non_progress_stop_count(&events, 4), 0);
    }

    #[test]
    fn last_non_progress_stop_seq_is_keyed_by_reason_kind() {
        let events = [
            non_progress(2, "awaiting_human"),
            non_progress(3, "schedule_blocked"),
        ];
        assert_eq!(last_non_progress_stop_seq(&events, "awaiting_human"), 2);
        assert_eq!(last_non_progress_stop_seq(&events, "schedule_blocked"), 3);
        assert_eq!(last_non_progress_stop_seq(&events, "other"), 0);
        assert_eq!(last_non_progress_stop_seq(&[], "awaiting_human"), 0);
    }

    #[test]
    fn agent_of_takes_the_prefix_before_the_colon() {
        assert_eq!(agent_of("agy:conv-1"), "agy");
        assert_eq!(agent_of("claude-code:s1"), "claude-code");
    }
}
