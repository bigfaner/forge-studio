//! 进行中工人分段（api-usage §2.3–§2.4）：attempt 流折叠投影——
//! 折叠口径单源复用 `attempts.rs::fold` / `attempts::executing`，禁第二套口径。

use std::collections::HashMap;

use rusqlite::{Connection, params};

use crate::attempts;
use crate::events::DispatchEvent;
use crate::studio_read::attempts::{
    AttemptSignals, EVENT_COLUMNS, attempt_events, attempt_status_of,
};
use crate::studio_read::invalid_value;
use crate::studio_read::types::{ReadError, TraceEvent, WorkerCard, WorkerDetail};

pub(crate) struct TaskEntry {
    pub title: String,
    pub status: String,
}

/// 项目任务索引：id → (title, status)，供 `attempts::executing` 的内核现态回看。
pub(crate) fn task_index(
    conn: &Connection,
    project_key: &str,
) -> Result<HashMap<String, TaskEntry>, ReadError> {
    let mut statement =
        conn.prepare("SELECT id, title, task_status FROM task_tasks WHERE project_key = ?1")?;
    let rows = statement
        .query_map(params![project_key], |row| {
            Ok((
                row.get::<_, String>(0)?,
                TaskEntry {
                    title: row.get(1)?,
                    status: row.get(2)?,
                },
            ))
        })?
        .collect::<Result<HashMap<_, _>, _>>()?;
    Ok(rows)
}

/// 折叠纯函数：attempt 事件 + 任务现态 → 当前执行工人卡（open 记录 + 已启动信号）。
pub(crate) fn active_workers_from(
    events: &[DispatchEvent],
    tasks: &HashMap<String, TaskEntry>,
) -> Vec<WorkerCard> {
    let signals = AttemptSignals::index(events);
    let mut cards: Vec<WorkerCard> = attempts::executing(&attempts::fold(events), |task_id| {
        tasks.get(task_id).map(|entry| entry.status.clone())
    })
    .into_iter()
    .filter(|record| signals.has_signal(&record.attempt_id))
    .map(|record| {
        let task_id = record.claim.task_id.clone();
        WorkerCard {
            session_id: record.session_id.clone().unwrap_or_default(),
            expert: record.claim.expert.clone().unwrap_or_default(),
            task_id: task_id.clone(),
            task_title: tasks.get(&task_id).map_or_else(
                || record.claim.local_id.clone(),
                |entry| entry.title.clone(),
            ),
            status: "running".to_owned(),
            started_at: record.claimed_at.clone(),
        }
    })
    .collect();
    cards.sort_by(|a, b| {
        b.started_at
            .cmp(&a.started_at)
            .then_with(|| a.session_id.cmp(&b.session_id))
    });
    cards
}

pub fn active_workers(conn: &Connection, project_key: &str) -> Result<Vec<WorkerCard>, ReadError> {
    let events = attempt_events(conn, project_key)?;
    let tasks = task_index(conn, project_key)?;
    Ok(active_workers_from(&events, &tasks))
}

pub fn worker_detail(conn: &Connection, session_id: &str) -> Result<WorkerDetail, ReadError> {
    let sql = format!(
        "SELECT {EVENT_COLUMNS} FROM dispatch_events
         WHERE session_id = ?1 AND stream = 'attempt' ORDER BY seq ASC"
    );
    let mut statement = conn.prepare(&sql)?;
    let events = statement
        .query_map(
            params![session_id],
            crate::studio_read::attempts::map_event_row,
        )?
        .collect::<Result<Vec<_>, _>>()?;
    let records = attempts::fold(&events);
    let record = records
        .iter()
        .rev()
        .find(|record| record.session_id.as_deref() == Some(session_id))
        .ok_or_else(|| {
            invalid_value(
                "session_id",
                format!("no attempt for session `{session_id}`"),
            )
        })?;
    let started = AttemptSignals::index(&events).has_signal(&record.attempt_id);
    Ok(WorkerDetail {
        status: attempt_status_of(record.terminal_status.as_deref(), record.released, started)
            .to_owned(),
        task_id: record.claim.task_id.clone(),
        session_id: session_id.to_owned(),
        started_at: record.claimed_at.clone(),
        events: events.iter().map(trace_event).collect(),
    })
}

fn trace_event(event: &DispatchEvent) -> TraceEvent {
    TraceEvent {
        tool: event.event_type.as_str().to_owned(),
        target: event
            .entity_id
            .clone()
            .or_else(|| event.slug.clone())
            .unwrap_or_default(),
        out: event.payload_json.clone(),
        at: event.created_at.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(event_type: crate::events::EventType, attempt_id: &str) -> DispatchEvent {
        DispatchEvent {
            seq: 1,
            id: "e1".into(),
            project_key: "p".into(),
            slug: Some("s".into()),
            stream: crate::events::Stream::Attempt,
            event_type,
            entity_id: Some(attempt_id.into()),
            session_id: Some("claude-code:w1".into()),
            payload_json: r#"{"worker_id":"w1"}"#.into(),
            created_at: "2026-06-01T08:00:00.000Z".into(),
        }
    }

    #[test]
    fn trace_events_project_event_fields() {
        let trace = trace_event(&event(crate::events::EventType::AttemptWorkerStarted, "a1"));
        assert_eq!(trace.tool, "attempt.worker_started");
        assert_eq!(trace.target, "a1");
        assert_eq!(trace.out, r#"{"worker_id":"w1"}"#);
        assert_eq!(trace.at, "2026-06-01T08:00:00.000Z");
    }
}
