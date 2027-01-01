//! 待裁决四行聚合：一次装配项目内全部等人事项（ui-design §3.3 工单阶段表「人」四行）。
//! attempt / escalation 折叠口径单源复用 `attempts.rs` / `escalations.rs`，不另写折叠；
//! 等待验收行集由调用方注入（forge-spec `list_awaiting_acceptance` 结果）。

use std::collections::HashMap;

use forge_infra::ports::Clock;
use forge_spec::service::AwaitingItem;
use forge_task::audit::AuditActor;
use forge_task::machines::TaskStatus;
use forge_task::transition::{TransitionInput, transition_human};
use rusqlite::{Connection, params, params_from_iter};

use crate::attempts::{self, AttemptClaimedPayload, AttemptReleasedPayload};
use crate::errors::DispatchError;
use crate::escalations;
use crate::events::{DispatchAppend, DispatchEvent, EventLog, EventType, Stream};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingKind {
    InputUndelivered,
    AwaitingAnswer,
    AwaitingApproval,
    AwaitingAcceptance,
    BlockedFailed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingDecision {
    pub kind: PendingKind,
    pub key: String,
    pub title: String,
    pub phase: &'static str,
    pub reason: Option<String>,
    pub ref_paths: Vec<String>,
    pub actions: Vec<&'static str>,
}

const ASK_USER_KIND: &str = "escalated";
const OVER_LIMIT_KIND: &str = "triage_over_limit";
const REPLAY_FAILED_KIND: &str = "triage_replay_failed";

const SQL_PROJECT_STREAM: &str = "SELECT seq, id, project_key, slug, stream, event_type, entity_id, session_id, payload_json, created_at FROM dispatch_events WHERE project_key = ?1 AND stream = ?2 ORDER BY seq ASC";

const SQL_PROJECT_TASKS: &str = "SELECT id, title, task_status, scope_json FROM task_tasks WHERE project_key = ?1 ORDER BY created_at DESC, rowid DESC";

const SQL_SPEC_SLUG_BY_ID: &str = "SELECT slug FROM spec_specs WHERE project_key = ?1 AND id = ?2";

const SQL_AWAITING_APPROVAL: &str = "SELECT id, slug, title FROM spec_specs WHERE project_key = ?1 AND spec_status = 'awaiting_approval' ORDER BY created_at DESC, rowid DESC";

pub fn pending_decisions(
    conn: &Connection,
    awaiting: &[AwaitingItem],
    project_key: &str,
) -> Result<Vec<PendingDecision>, DispatchError> {
    let attempt_events = read_stream(conn, project_key, Stream::Attempt)?;
    let escalation_events = read_stream(conn, project_key, Stream::Escalation)?;
    let tasks = TaskIndex::load(conn, project_key)?;
    let status_of = |task_id: &str| tasks.status_of(task_id);
    let open_escalations = select_open_escalations(&escalation_events, &status_of);

    let mut rows = Vec::new();
    rows.extend(input_undelivered(&attempt_events, &tasks));
    rows.extend(awaiting_answer(&open_escalations, &tasks));
    rows.extend(awaiting_approval(conn, project_key)?);
    rows.extend(awaiting_acceptance(conn, awaiting, project_key)?);
    rows.extend(blocked_failed(&open_escalations, &tasks));
    Ok(rows)
}

/// `pending_decisions` 的批量计数投影：一次 SQL 覆盖全部 project_key（每数据源一条查询），
/// 四行判定复用同一套行函数保证计数与行集同源；等待验收行集是 1:1 投影（无过滤），
/// 计数直接取注入条数。返回顺序与 `project_keys` 输入顺序一一对应。
pub fn pending_decision_counts(
    conn: &Connection,
    awaiting_by_project: &[(String, Vec<AwaitingItem>)],
    project_keys: &[&str],
) -> Result<Vec<(String, u64)>, DispatchError> {
    if project_keys.is_empty() {
        return Ok(Vec::new());
    }
    let attempt_events = read_streams_for_keys(conn, project_keys, Stream::Attempt)?;
    let escalation_events = read_streams_for_keys(conn, project_keys, Stream::Escalation)?;
    let task_indexes = TaskIndex::load_for_keys(conn, project_keys)?;
    let approval_counts = awaiting_approval_counts_for_keys(conn, project_keys)?;

    let mut counts = Vec::with_capacity(project_keys.len());
    for (index, project_key) in project_keys.iter().enumerate() {
        let attempt_events = &attempt_events[index];
        let escalation_events = &escalation_events[index];
        let tasks = &task_indexes[index];
        let status_of = |task_id: &str| tasks.status_of(task_id);
        let open_escalations = select_open_escalations(escalation_events, &status_of);
        let count = input_undelivered(attempt_events, tasks).len()
            + awaiting_answer(&open_escalations, tasks).len()
            + approval_counts.get(*project_key).copied().unwrap_or(0)
            + awaiting_of(awaiting_by_project, project_key).len()
            + blocked_failed(&open_escalations, tasks).len();
        counts.push(((*project_key).to_owned(), count as u64));
    }
    Ok(counts)
}

fn awaiting_of<'a>(
    awaiting_by_project: &'a [(String, Vec<AwaitingItem>)],
    project_key: &str,
) -> &'a [AwaitingItem] {
    awaiting_by_project
        .iter()
        .find(|(key, _)| key == project_key)
        .map_or(&[], |(_, items)| items.as_slice())
}

fn input_undelivered(events: &[DispatchEvent], tasks: &TaskIndex) -> Vec<PendingDecision> {
    let mut rows: Vec<_> = attempts::fold(events)
        .iter()
        .filter(|record| record.terminal_status.is_none() && !record.released)
        .filter(|record| tasks.status_of(&record.claim.task_id).as_deref() == Some("in_progress"))
        .filter(|record| !worker_signal_received(events, &record.attempt_id))
        .map(|record| PendingDecision {
            kind: PendingKind::InputUndelivered,
            key: record.attempt_id.clone(),
            title: tasks
                .title_of(&record.claim.task_id)
                .unwrap_or(&record.claim.local_id)
                .to_owned(),
            phase: "dispatch",
            reason: Some(format!(
                "未收到 Worker 启动信号：请核实外部会话是否正在执行任务 {}",
                record.claim.local_id
            )),
            ref_paths: tasks.ref_paths_of(&record.claim.task_id),
            actions: vec!["忽略", "转待处理", "转中断"],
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
                EventType::AttemptWorkerStarted
                    | EventType::AttemptWorkerStopped
                    | EventType::AttemptInputIgnored
            )
    })
}

fn load_attempt_claim(
    conn: &Connection,
    project_key: &str,
    attempt_id: &str,
) -> Result<(String, AttemptClaimedPayload), DispatchError> {
    let (slug, payload_json): (Option<String>, String) = conn.query_row(
        "SELECT slug, payload_json FROM dispatch_events \
         WHERE project_key = ?1 AND event_type = ?2 AND entity_id = ?3 \
         ORDER BY seq DESC LIMIT 1",
        params![project_key, EventType::AttemptClaimed.as_str(), attempt_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let slug = slug
        .filter(|s| !s.is_empty())
        .ok_or(DispatchError::SlugConstraint(Stream::Attempt))?;
    let payload: AttemptClaimedPayload = serde_json::from_str(&payload_json)?;
    Ok((slug, payload))
}

/// 忽略「输入未送达」提示：确认外部 Worker 正在执行，仅从待裁决移除此条目，不改变任务状态。
pub fn ignore_undelivered_attempt(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    attempt_id: &str,
) -> Result<(), DispatchError> {
    let (slug, claim) = load_attempt_claim(conn, project_key, attempt_id)?;
    EventLog::new(conn, clock).append(&DispatchAppend {
        project_key: project_key.to_owned(),
        slug: Some(slug),
        event_type: EventType::AttemptInputIgnored,
        entity_id: Some(attempt_id.to_owned()),
        session_id: None,
        payload: serde_json::json!({
            "task_id": claim.task_id,
            "local_id": claim.local_id,
        }),
    })?;
    Ok(())
}

/// 处置「输入未送达」尝试：按人工选择将任务转入目标状态（`pending` / `interrupted`）并同事务释放 attempt 占用。
pub fn settle_undelivered_attempt(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    attempt_id: &str,
    to_status: TaskStatus,
    reason: &str,
) -> Result<(), DispatchError> {
    let (slug, claim) = load_attempt_claim(conn, project_key, attempt_id)?;
    transition_human(
        conn,
        clock,
        &TransitionInput {
            project_key,
            task_id: &claim.task_id,
            to_status,
            reason,
        },
        AuditActor::Ui,
    )?;
    EventLog::new(conn, clock).append(&DispatchAppend {
        project_key: project_key.to_owned(),
        slug: Some(slug),
        event_type: EventType::AttemptReleased,
        entity_id: Some(attempt_id.to_owned()),
        session_id: None,
        payload: serde_json::to_value(AttemptReleasedPayload {
            task_id: claim.task_id,
            local_id: claim.local_id,
            reason: reason.to_owned(),
        })?,
    })?;
    Ok(())
}

fn escalation_priority(kind: &str) -> Option<u8> {
    match kind {
        escalations::BRANCH_CHECK_KIND => Some(0),
        ASK_USER_KIND => Some(1),
        OVER_LIMIT_KIND => Some(2),
        REPLAY_FAILED_KIND => Some(3),
        _ => None,
    }
}

fn select_open_escalations(
    events: &[DispatchEvent],
    status_of: &dyn Fn(&str) -> Option<String>,
) -> Vec<escalations::EscalationOpenedPayload> {
    let mut best: HashMap<String, (u8, i64, escalations::EscalationOpenedPayload)> = HashMap::new();
    for (event, payload) in escalations::fold_open(events, status_of) {
        let Some(priority) = escalation_priority(&payload.kind) else {
            continue;
        };
        let replace = match best.get(&payload.task_id) {
            Some((current_priority, current_seq, _)) => {
                priority < *current_priority
                    || (priority == *current_priority && event.seq > *current_seq)
            }
            None => true,
        };
        if replace {
            best.insert(payload.task_id.clone(), (priority, event.seq, payload));
        }
    }
    best.into_values().map(|(_, _, payload)| payload).collect()
}

fn awaiting_answer(
    open_escalations: &[escalations::EscalationOpenedPayload],
    tasks: &TaskIndex,
) -> Vec<PendingDecision> {
    let mut rows: Vec<_> = open_escalations
        .iter()
        .filter(|payload| payload.kind == ASK_USER_KIND)
        .map(|payload| {
            task_decision(
                PendingKind::AwaitingAnswer,
                &payload.task_id,
                &payload.local_id,
                tasks,
                "escalation",
                non_empty(&payload.detail),
                vec!["回答", "转中断"],
            )
        })
        .collect();
    rows.sort_by(|a, b| a.key.cmp(&b.key));
    rows
}

fn awaiting_approval(
    conn: &Connection,
    project_key: &str,
) -> Result<Vec<PendingDecision>, DispatchError> {
    let mut statement = conn.prepare(SQL_AWAITING_APPROVAL)?;
    let rows = statement
        .query_map(params![project_key], |row| {
            let id: String = row.get(0)?;
            let slug: String = row.get(1)?;
            let title: String = row.get(2)?;
            Ok(PendingDecision {
                kind: PendingKind::AwaitingApproval,
                key: id,
                title,
                phase: "approval",
                reason: Some("规格已提交评审，等待批准开工".to_owned()),
                ref_paths: vec![format!(".forge/specs/{slug}/spec.md")],
                actions: vec!["评审"],
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn awaiting_approval_counts_for_keys(
    conn: &Connection,
    project_keys: &[&str],
) -> Result<HashMap<String, usize>, DispatchError> {
    let sql = format!(
        "SELECT project_key, COUNT(*) FROM spec_specs WHERE project_key IN ({}) AND spec_status = 'awaiting_approval' GROUP BY project_key",
        sql_placeholders(project_keys.len()),
    );
    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(project_keys), |row| {
        Ok((
            row.get::<_, String>(0)?,
            usize::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
        ))
    })?;
    let mut counts = HashMap::new();
    for row in rows {
        let (key, count) = row?;
        counts.insert(key, count);
    }
    Ok(counts)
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
            let reason = match item.kind {
                "spec" => "全部目标与 AC 已完成，等待验收确认",
                "milestone" => "里程碑关联规格已完成，等待验收确认",
                "roadmap" => "路线图全部里程碑已完成，等待验收确认",
                _ => "等待验收确认",
            };
            Ok(PendingDecision {
                kind: PendingKind::AwaitingAcceptance,
                key: item.id.clone(),
                title: item.title.clone(),
                phase: "acceptance",
                reason: Some(reason.to_owned()),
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
    open_escalations: &[escalations::EscalationOpenedPayload],
    tasks: &TaskIndex,
) -> Vec<PendingDecision> {
    let mut rows: Vec<_> = open_escalations
        .iter()
        .filter(|payload| payload.kind != ASK_USER_KIND)
        .map(|payload| {
            let (phase, default_reason, actions) = match payload.kind.as_str() {
                escalations::BRANCH_CHECK_KIND => (
                    "branch_check",
                    "提交分支校验回退失败，等待人工处置",
                    vec!["转中断"],
                ),
                REPLAY_FAILED_KIND => (
                    "blocked",
                    "处置缓存重放失败，等待人工处置",
                    vec!["手动派生修复卡", "转中断"],
                ),
                _ => (
                    "blocked",
                    "效果失败重试次数已达上限，等待人工处置",
                    vec!["手动派生修复卡", "转中断"],
                ),
            };
            task_decision(
                PendingKind::BlockedFailed,
                &payload.task_id,
                &payload.local_id,
                tasks,
                phase,
                non_empty(&payload.detail).or_else(|| Some(default_reason.to_owned())),
                actions,
            )
        })
        .collect();
    rows.sort_by(|a, b| a.key.cmp(&b.key));
    rows
}

fn task_decision(
    kind: PendingKind,
    task_id: &str,
    fallback_title: &str,
    tasks: &TaskIndex,
    phase: &'static str,
    reason: Option<String>,
    actions: Vec<&'static str>,
) -> PendingDecision {
    PendingDecision {
        kind,
        key: task_id.to_owned(),
        title: tasks.title_of(task_id).unwrap_or(fallback_title).to_owned(),
        phase,
        reason,
        ref_paths: tasks.ref_paths_of(task_id),
        actions,
    }
}

fn non_empty(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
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

    fn load_for_keys(conn: &Connection, project_keys: &[&str]) -> Result<Vec<Self>, DispatchError> {
        let sql = format!(
            "SELECT id, title, task_status, scope_json, project_key FROM task_tasks WHERE project_key IN ({}) ORDER BY project_key ASC, created_at DESC, rowid DESC",
            sql_placeholders(project_keys.len()),
        );
        let mut statement = conn.prepare(&sql)?;
        let rows = statement.query_map(params_from_iter(project_keys), |row| {
            let scope_json: Option<String> = row.get(3)?;
            Ok((
                row.get::<_, String>(4)?,
                TaskEntry {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    status: row.get(2)?,
                    ref_paths: scope_json.as_deref().map_or_default(scope_ref_paths),
                },
            ))
        })?;
        let mut by_key: HashMap<String, Vec<TaskEntry>> = HashMap::new();
        for row in rows {
            let (project_key, entry) = row?;
            by_key.entry(project_key).or_default().push(entry);
        }
        Ok(project_keys
            .iter()
            .map(|key| Self(by_key.remove(*key).unwrap_or_default()))
            .collect())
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
    let rows = statement.query_map(params![project_key, stream.as_str()], map_event_row)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

/// 批量读流：一条 SQL 覆盖全部 project_key，返回与输入键序一一对应的行集
/// （库中无数据的项目得到空行集）。
fn read_streams_for_keys(
    conn: &Connection,
    project_keys: &[&str],
    stream: Stream,
) -> Result<Vec<Vec<DispatchEvent>>, DispatchError> {
    let sql = format!(
        "SELECT seq, id, project_key, slug, stream, event_type, entity_id, session_id, payload_json, created_at FROM dispatch_events WHERE project_key IN ({}) AND stream = ?{} ORDER BY project_key ASC, seq ASC",
        sql_placeholders(project_keys.len()),
        project_keys.len() + 1,
    );
    let mut bind: Vec<&str> = project_keys.to_vec();
    bind.push(stream.as_str());

    let mut statement = conn.prepare(&sql)?;
    let rows = statement.query_map(params_from_iter(bind), map_event_row)?;
    let mut by_key: HashMap<String, Vec<DispatchEvent>> = HashMap::new();
    for row in rows {
        let event = row?;
        by_key
            .entry(event.project_key.clone())
            .or_default()
            .push(event);
    }
    Ok(project_keys
        .iter()
        .map(|key| by_key.remove(*key).unwrap_or_default())
        .collect())
}

fn map_event_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DispatchEvent> {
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
}

fn sql_placeholders(count: usize) -> String {
    vec!["?"; count].join(", ")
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
        assert!(
            escalations::BLOCKED_KINDS.contains(&REPLAY_FAILED_KIND),
            "重放失败 kind 必须落在 escalation 受阻词表内"
        );
        assert_eq!(escalation_priority(escalations::BRANCH_CHECK_KIND), Some(0));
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
