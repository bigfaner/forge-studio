//! attempt 流折叠投影（api-usage §2.5）：`list_attempts` 从 `dispatch_events` attempt 流
//! 折叠为尝试行——`dispatch_attempts` 表不存在，status / result 由最新事件类型映射；
//! 折叠口径单源复用 `attempts.rs::fold`。

use std::collections::HashMap;

use rusqlite::{Connection, params, params_from_iter};

use crate::events::{DispatchEvent, EventType, Stream};
use crate::studio_read::types::{AttemptPage, AttemptRow, ReadError};
use crate::studio_read::{page_window, sql_placeholders};

pub(crate) const EVENT_COLUMNS: &str = "seq, id, project_key, slug, stream, event_type, entity_id, session_id, payload_json, created_at";

pub(crate) fn map_event_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DispatchEvent> {
    let stream_text: String = row.get(4)?;
    let event_type_text: String = row.get(5)?;
    Ok(DispatchEvent {
        seq: row.get(0)?,
        id: row.get(1)?,
        project_key: row.get(2)?,
        slug: row.get(3)?,
        stream: Stream::parse(&stream_text).ok_or_else(|| closed_vocabulary(4, &stream_text))?,
        event_type: EventType::parse(&event_type_text)
            .ok_or_else(|| closed_vocabulary(5, &event_type_text))?,
        entity_id: row.get(6)?,
        session_id: row.get(7)?,
        payload_json: row.get(8)?,
        created_at: row.get(9)?,
    })
}

fn closed_vocabulary(column: usize, value: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        column,
        rusqlite::types::Type::Text,
        format!("stored value `{value}` is not in the closed vocabulary").into(),
    )
}

pub(crate) fn attempt_events(
    conn: &Connection,
    project_key: &str,
) -> Result<Vec<DispatchEvent>, ReadError> {
    let sql = format!(
        "SELECT {EVENT_COLUMNS} FROM dispatch_events
         WHERE project_key = ?1 AND stream = 'attempt' ORDER BY seq ASC"
    );
    query_events(conn, &sql, params![project_key])
}

/// 批量读 attempt 流：一条 SQL 覆盖全部 project_key（项目内 seq 升序不变）。
pub(crate) fn attempt_events_for_keys(
    conn: &Connection,
    project_keys: &[String],
) -> Result<HashMap<String, Vec<DispatchEvent>>, ReadError> {
    if project_keys.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = format!(
        "SELECT {EVENT_COLUMNS} FROM dispatch_events
         WHERE project_key IN ({keys}) AND stream = 'attempt'
         ORDER BY project_key ASC, seq ASC",
        keys = sql_placeholders(project_keys.len()),
    );
    let events = query_events(conn, &sql, params_from_iter(project_keys))?;
    let mut by_key: HashMap<String, Vec<DispatchEvent>> = HashMap::new();
    for event in events {
        by_key
            .entry(event.project_key.clone())
            .or_default()
            .push(event);
    }
    Ok(by_key)
}

fn query_events(
    conn: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<DispatchEvent>, ReadError> {
    let mut statement = conn.prepare(sql)?;
    let rows = statement
        .query_map(params, map_event_row)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// worker_started 载荷的 worker_id（同 attempt 取最新一条启动信号）。
pub(crate) fn worker_id_of(events: &[DispatchEvent], attempt_id: &str) -> String {
    events
        .iter()
        .rev()
        .find(|event| {
            event.entity_id.as_deref() == Some(attempt_id)
                && event.event_type == EventType::AttemptWorkerStarted
        })
        .and_then(|event| serde_json::from_str::<serde_json::Value>(&event.payload_json).ok())
        .and_then(|payload| {
            payload
                .get("worker_id")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_default()
}

pub(crate) fn worker_signal_received(events: &[DispatchEvent], attempt_id: &str) -> bool {
    events.iter().any(|event| {
        event.entity_id.as_deref() == Some(attempt_id)
            && matches!(
                event.event_type,
                EventType::AttemptWorkerStarted | EventType::AttemptWorkerStopped
            )
    })
}

pub(crate) fn attempt_status_of(
    terminal_status: Option<&str>,
    released: bool,
    started: bool,
) -> &'static str {
    match (terminal_status, released, started) {
        (Some(_), _, _) => "settled",
        (None, true, _) => "released",
        (None, false, true) => "running",
        (None, false, false) => "dispatching",
    }
}

pub(crate) fn attempt_row(
    events: &[DispatchEvent],
    record: &crate::attempts::AttemptRecord,
) -> AttemptRow {
    AttemptRow {
        attempt_id: record.attempt_id.clone(),
        task_id: record.claim.task_id.clone(),
        expert: record.claim.expert.clone().unwrap_or_default(),
        created_at: record.claimed_at.clone(),
        result: record.terminal_status.clone().unwrap_or_default(),
        status: attempt_status_of(
            record.terminal_status.as_deref(),
            record.released,
            worker_signal_received(events, &record.attempt_id),
        )
        .to_owned(),
        worker_id: worker_id_of(events, &record.attempt_id),
    }
}

/// 尝试行集（未分页）：`attempt_id` = 事件 `entity_id`，`(created_at DESC, claimed_seq DESC)` 固定排序。
pub(crate) fn attempt_rows(
    conn: &Connection,
    project_key: &str,
) -> Result<Vec<AttemptRow>, ReadError> {
    let events = attempt_events(conn, project_key)?;
    let mut rows: Vec<(i64, AttemptRow)> = crate::attempts::fold(&events)
        .iter()
        .map(|record| (record.claimed_seq, attempt_row(&events, record)))
        .collect();
    rows.sort_by(|a, b| {
        b.1.created_at
            .cmp(&a.1.created_at)
            .then_with(|| b.0.cmp(&a.0))
    });
    Ok(rows.into_iter().map(|(_, row)| row).collect())
}

pub fn list_attempts(
    conn: &Connection,
    project_key: &str,
    offset: u64,
    limit: u64,
) -> Result<AttemptPage, ReadError> {
    let rows = attempt_rows(conn, project_key)?;
    let total = rows.len();
    let (start, count) = page_window(total, offset, limit);
    Ok(AttemptPage {
        rows: rows.into_iter().skip(start).take(count).collect(),
        total: u64::try_from(total).unwrap_or(u64::MAX),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(event_type: EventType, attempt_id: &str, payload_json: &str) -> DispatchEvent {
        DispatchEvent {
            seq: 0,
            id: String::new(),
            project_key: "p".into(),
            slug: Some("s".into()),
            stream: Stream::Attempt,
            event_type,
            entity_id: Some(attempt_id.into()),
            session_id: Some("claude-code:w1".into()),
            payload_json: payload_json.into(),
            created_at: "2026-06-01T08:00:00.000Z".into(),
        }
    }

    #[test]
    fn worker_id_reads_latest_started_payload() {
        let events = [
            event(
                EventType::AttemptWorkerStarted,
                "a1",
                r#"{"worker_id":"w1"}"#,
            ),
            event(
                EventType::AttemptWorkerStarted,
                "a2",
                r#"{"worker_id":"w2"}"#,
            ),
            event(
                EventType::AttemptWorkerStarted,
                "a1",
                r#"{"worker_id":"w9"}"#,
            ),
        ];
        assert_eq!(worker_id_of(&events, "a1"), "w9");
        assert_eq!(worker_id_of(&events, "missing"), "");
    }

    #[test]
    fn status_maps_terminal_released_started_and_open() {
        assert_eq!(attempt_status_of(Some("completed"), false, true), "settled");
        assert_eq!(attempt_status_of(None, true, false), "released");
        assert_eq!(attempt_status_of(None, false, true), "running");
        assert_eq!(attempt_status_of(None, false, false), "dispatching");
    }
}
