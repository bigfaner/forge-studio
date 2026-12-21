//! 待裁决四行聚合：一次装配项目内全部等人事项（ui-design §3.3 工单阶段表「人」四行）。
//! attempt / escalation 折叠口径单源复用 `attempts.rs` / `escalations.rs`，不另写折叠；
//! 等待验收行集由调用方注入（forge-spec `list_awaiting_acceptance` 结果）。

use forge_spec::service::AwaitingItem;
use rusqlite::{Connection, params};

use crate::attempts;
use crate::errors::DispatchError;
use crate::escalations;
use crate::events::{DispatchEvent, EventType, Stream};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingKind {
    InputUndelivered,
    AwaitingAnswer,
    AwaitingAcceptance,
    BlockedFailed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingDecision {
    pub kind: PendingKind,
    pub key: String,
    pub title: String,
    pub phase: &'static str,
    pub ref_paths: Vec<String>,
    pub actions: Vec<&'static str>,
}

/// 工人提问族：triage Escalate 动作与 progress `blocked/ask-user` 同径开放的 kind。
const ASK_USER_KIND: &str = "escalated";
/// 效果失败三次重试用尽：triage 拒绝提交计次超限后开放的 kind。
const OVER_LIMIT_KIND: &str = "triage_over_limit";

const SQL_PROJECT_STREAM: &str = "SELECT seq, id, project_key, slug, stream, event_type, entity_id, session_id, payload_json, created_at FROM dispatch_events WHERE project_key = ?1 AND stream = ?2 ORDER BY seq ASC";

const SQL_PROJECT_TASKS: &str = "SELECT id, title, task_status, scope_json FROM task_tasks WHERE project_key = ?1 ORDER BY created_at DESC, id DESC";

const SQL_SPEC_SLUG_BY_ID: &str = "SELECT slug FROM spec_specs WHERE project_key = ?1 AND id = ?2";

pub fn pending_decisions(
    conn: &Connection,
    awaiting: &[AwaitingItem],
    project_key: &str,
) -> Result<Vec<PendingDecision>, DispatchError> {
    let attempt_events = read_stream(conn, project_key, Stream::Attempt)?;
    let escalation_events = read_stream(conn, project_key, Stream::Escalation)?;
    let tasks = TaskIndex::load(conn, project_key)?;
    let status_of = |task_id: &str| tasks.status_of(task_id);

    let mut rows = Vec::new();
    rows.extend(input_undelivered(&attempt_events, &tasks));
    rows.extend(awaiting_answer(&escalation_events, &status_of, &tasks));
    rows.extend(awaiting_acceptance(conn, awaiting, project_key)?);
    rows.extend(blocked_failed(&escalation_events, &status_of, &tasks));
    Ok(rows)
}

fn input_undelivered(events: &[DispatchEvent], tasks: &TaskIndex) -> Vec<PendingDecision> {
    let mut rows: Vec<_> = attempts::fold(events)
        .iter()
        .filter(|record| record.terminal_status.is_none() && !record.released)
        .filter(|record| !worker_signal_received(events, &record.attempt_id))
        .map(|record| PendingDecision {
            kind: PendingKind::InputUndelivered,
            key: record.attempt_id.clone(),
            title: tasks
                .title_of(&record.claim.task_id)
                .unwrap_or(&record.claim.local_id)
                .to_owned(),
            phase: "dispatch",
            ref_paths: tasks.ref_paths_of(&record.claim.task_id),
            actions: vec!["重试", "转中断"],
        })
        .collect();
    rows.sort_by(|a, b| a.key.cmp(&b.key));
    rows
}

fn worker_signal_received(events: &[DispatchEvent], attempt_id: &str) -> bool {
    events.iter().any(|event| {
        event.entity_id.as_deref() == Some(attempt_id)
            && matches!(
                event.event_type,
                EventType::AttemptWorkerStarted | EventType::AttemptWorkerStopped
            )
    })
}

fn awaiting_answer(
    events: &[DispatchEvent],
    status_of: &dyn Fn(&str) -> Option<String>,
    tasks: &TaskIndex,
) -> Vec<PendingDecision> {
    let mut rows: Vec<_> = escalations::fold_open(events, status_of)
        .into_iter()
        .filter(|(_, payload)| payload.kind == ASK_USER_KIND)
        .map(|(_, payload)| {
            task_decision(
                PendingKind::AwaitingAnswer,
                &payload.task_id,
                &payload.local_id,
                tasks,
                "escalation",
                vec!["回答", "转中断"],
            )
        })
        .collect();
    rows.sort_by(|a, b| a.key.cmp(&b.key));
    rows
}

fn awaiting_acceptance(
    conn: &Connection,
    items: &[AwaitingItem],
    project_key: &str,
) -> Result<Vec<PendingDecision>, DispatchError> {
    items
        .iter()
        .map(|item| {
            let ref_paths = match item.kind {
                "spec" => spec_doc_path(conn, project_key, &item.id)?
                    .into_iter()
                    .collect(),
                _ => Vec::new(),
            };
            Ok(PendingDecision {
                kind: PendingKind::AwaitingAcceptance,
                key: item.id.clone(),
                title: item.title.clone(),
                phase: "acceptance",
                ref_paths,
                actions: vec!["验收"],
            })
        })
        .collect()
}

fn spec_doc_path(
    conn: &Connection,
    project_key: &str,
    spec_id: &str,
) -> Result<Option<String>, DispatchError> {
    conn.query_row(SQL_SPEC_SLUG_BY_ID, params![project_key, spec_id], |row| {
        row.get::<_, String>(0)
    })
    .map(|slug| Some(format!(".forge/specs/{slug}/spec.md")))
    .or_else(|error| {
        if error == rusqlite::Error::QueryReturnedNoRows {
            Ok(None)
        } else {
            Err(error.into())
        }
    })
}

fn blocked_failed(
    events: &[DispatchEvent],
    status_of: &dyn Fn(&str) -> Option<String>,
    tasks: &TaskIndex,
) -> Vec<PendingDecision> {
    let mut rows: Vec<_> = tasks
        .blocked()
        .map(|entry| PendingDecision {
            kind: PendingKind::BlockedFailed,
            key: entry.id.clone(),
            title: entry.title.clone(),
            phase: "blocked",
            ref_paths: entry.ref_paths.clone(),
            actions: vec!["重试", "转中断"],
        })
        .collect();
    rows.extend(
        escalations::fold_open(events, status_of)
            .into_iter()
            .filter(|(_, payload)| payload.kind == OVER_LIMIT_KIND)
            .map(|(event, payload)| PendingDecision {
                kind: PendingKind::BlockedFailed,
                key: event
                    .entity_id
                    .clone()
                    .unwrap_or_else(|| payload.task_id.clone()),
                title: tasks
                    .title_of(&payload.task_id)
                    .unwrap_or(&payload.local_id)
                    .to_owned(),
                phase: "blocked",
                ref_paths: tasks.ref_paths_of(&payload.task_id),
                actions: vec!["重试", "转中断"],
            }),
    );
    rows.sort_by(|a, b| a.key.cmp(&b.key));
    rows
}

fn task_decision(
    kind: PendingKind,
    task_id: &str,
    fallback_title: &str,
    tasks: &TaskIndex,
    phase: &'static str,
    actions: Vec<&'static str>,
) -> PendingDecision {
    PendingDecision {
        kind,
        key: task_id.to_owned(),
        title: tasks.title_of(task_id).unwrap_or(fallback_title).to_owned(),
        phase,
        ref_paths: tasks.ref_paths_of(task_id),
        actions,
    }
}

struct TaskEntry {
    id: String,
    title: String,
    status: Option<String>,
    ref_paths: Vec<String>,
}

struct TaskIndex(Vec<TaskEntry>);

impl TaskIndex {
    fn load(conn: &Connection, project_key: &str) -> Result<Self, DispatchError> {
        let mut statement = conn.prepare(SQL_PROJECT_TASKS)?;
        let entries = statement
            .query_map(params![project_key], |row| {
                let scope_json: Option<String> = row.get(3)?;
                Ok(TaskEntry {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    status: row.get(2)?,
                    ref_paths: scope_json.as_deref().map_or_default(scope_ref_paths),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Self(entries))
    }

    fn status_of(&self, task_id: &str) -> Option<String> {
        self.entry(task_id).and_then(|entry| entry.status.clone())
    }

    fn title_of(&self, task_id: &str) -> Option<&str> {
        self.entry(task_id).map(|entry| entry.title.as_str())
    }

    fn ref_paths_of(&self, task_id: &str) -> Vec<String> {
        self.entry(task_id)
            .map_or_default(|entry| entry.ref_paths.clone())
    }

    fn blocked(&self) -> impl Iterator<Item = &TaskEntry> {
        self.0
            .iter()
            .filter(|entry| entry.status.as_deref() == Some("blocked"))
    }

    fn entry(&self, task_id: &str) -> Option<&TaskEntry> {
        self.0.iter().find(|entry| entry.id == task_id)
    }
}

/// scope 形制 `{created[], modified[], removed[]}`，各键为相对路径数组。
fn scope_ref_paths(scope_json: &str) -> Vec<String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(scope_json) else {
        return Vec::new();
    };
    let Some(map) = value.as_object() else {
        return Vec::new();
    };
    ["created", "modified", "removed"]
        .into_iter()
        .filter_map(|key| map.get(key))
        .filter_map(serde_json::Value::as_array)
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn read_stream(
    conn: &Connection,
    project_key: &str,
    stream: Stream,
) -> Result<Vec<DispatchEvent>, DispatchError> {
    let mut statement = conn.prepare(SQL_PROJECT_STREAM)?;
    let rows = statement.query_map(params![project_key, stream.as_str()], |row| {
        let stream_text: String = row.get(4)?;
        let event_type_text: String = row.get(5)?;
        Ok(DispatchEvent {
            seq: row.get(0)?,
            id: row.get(1)?,
            project_key: row.get(2)?,
            slug: row.get(3)?,
            stream: Stream::parse(&stream_text)
                .ok_or_else(|| closed_vocabulary_violation(4, &stream_text))?,
            event_type: EventType::parse(&event_type_text)
                .ok_or_else(|| closed_vocabulary_violation(5, &event_type_text))?,
            entity_id: row.get(6)?,
            session_id: row.get(7)?,
            payload_json: row.get(8)?,
            created_at: row.get(9)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

fn closed_vocabulary_violation(column: usize, value: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        column,
        rusqlite::types::Type::Text,
        format!("stored value `{value}` is not in the closed vocabulary").into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_kinds_are_pinned_to_the_escalation_vocabulary() {
        assert!(
            escalations::BLOCKED_KINDS.contains(&ASK_USER_KIND),
            "工人提问 kind 必须落在 escalation 受阻词表内"
        );
        assert!(
            escalations::BLOCKED_KINDS.contains(&OVER_LIMIT_KIND),
            "效果超限 kind 必须落在 escalation 受阻词表内"
        );
    }

    #[test]
    fn scope_ref_paths_collect_paths_in_key_order() {
        let paths = scope_ref_paths(
            r#"{"modified":["b/src/lib.rs"],"created":["a/src/new.rs"],"removed":[]}"#,
        );
        assert_eq!(paths, ["a/src/new.rs", "b/src/lib.rs"]);
    }

    #[test]
    fn malformed_scope_yields_no_paths() {
        assert_eq!(scope_ref_paths("not-json"), [] as [String; 0]);
        assert_eq!(scope_ref_paths("[]"), [] as [String; 0]);
    }
}
