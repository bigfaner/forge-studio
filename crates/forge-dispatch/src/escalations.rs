//! `escalation` 流：按任务待裁决的出现与解除（design §2 流 6）。
//! 折叠是纯函数；写入走写前查重（`idx_dispatch_events_entity` 取同实体最新行，
//! 已为 `escalation.opened` 则幂等跳过），支持在调用方已开启的写事务内落行。

use std::collections::HashMap;

use forge_infra::ports::Clock;
use forge_task::fixchain::RestoredTaskRef;
use forge_task::machines::TaskStatus;
use rusqlite::{Connection, OptionalExtension, params};

use crate::errors::DispatchError;
use crate::events::{
    DispatchAppend, DispatchEvent, EventLog, EventType, SQL_LATEST_BY_ENTITY, Stream,
};

/// 受阻三类待裁决：任务离开受阻态即解除（design 2.4 第 5 条）。
pub const BLOCKED_KINDS: [&str; 3] = ["triage_over_limit", "escalated", "triage_replay_failed"];
/// 提交分支校验转移失败的待裁决：任务离开 `completed` 即解除。
pub const BRANCH_CHECK_KIND: &str = "branch_check_rollback_failed";

#[derive(Debug, Clone)]
pub struct EscalationOpenInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    pub kind: &'a str,
    pub task_id: &'a str,
    pub local_id: &'a str,
    pub detail: &'a str,
    pub session_id: Option<&'a str>,
}

#[derive(Debug, Clone)]
pub struct EscalationResolveInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    pub kind: &'a str,
    pub task_id: &'a str,
    pub local_id: &'a str,
    pub reason: &'a str,
}

/// 纯折叠：同 `entity_id` 取最新事件，仍为 `escalation.opened` 且未满足解除谓词的即待裁决。
#[must_use]
pub fn fold_open<'e>(
    events: &'e [DispatchEvent],
    status_of: &dyn Fn(&str) -> Option<String>,
) -> Vec<(&'e DispatchEvent, EscalationOpenedPayload)> {
    let mut latest: HashMap<&str, &DispatchEvent> = HashMap::new();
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

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EscalationOpenedPayload {
    pub kind: String,
    pub task_id: String,
    pub local_id: String,
    pub detail: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EscalationResolvedPayload {
    pub kind: String,
    pub task_id: String,
    pub local_id: String,
    pub reason: String,
}

/// 解除谓词（design 2.4 第 5 条按 kind 分派；未知 kind 视为已解除）。
#[must_use]
pub fn escalation_resolved(kind: &str, status: Option<&str>) -> bool {
    if BLOCKED_KINDS.contains(&kind) {
        status != Some("blocked")
    } else if kind == BRANCH_CHECK_KIND {
        status != Some("completed")
    } else {
        true
    }
}

fn entity_id(kind: &str, task_id: &str) -> String {
    format!("{kind}:{task_id}")
}

/// 独立短事务登记待裁决；同实体最新行已为 `escalation.opened` 时幂等跳过。
pub fn open_escalation(
    conn: &Connection,
    clock: &dyn Clock,
    input: &EscalationOpenInput<'_>,
) -> Result<bool, DispatchError> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome = open_escalation_in_open_transaction(conn, clock, input);
    if outcome.is_ok() {
        conn.execute_batch("COMMIT")?;
    } else {
        let _ = conn.execute_batch("ROLLBACK");
    }
    outcome
}

/// 在调用方已开启的写事务内登记待裁决（与 triage.submitted 同事务原子落盘时复用）。
pub fn open_escalation_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    input: &EscalationOpenInput<'_>,
) -> Result<bool, DispatchError> {
    let entity = entity_id(input.kind, input.task_id);
    let latest: Option<String> = conn
        .query_row(
            SQL_LATEST_BY_ENTITY,
            params![input.project_key, entity],
            |row| row.get(0),
        )
        .optional()?;
    if latest.as_deref() == Some(EventType::EscalationOpened.as_str()) {
        return Ok(false);
    }
    EventLog::new(conn, clock).append_in_open_transaction(&DispatchAppend {
        project_key: input.project_key.to_owned(),
        slug: Some(input.slug.to_owned()),
        event_type: EventType::EscalationOpened,
        entity_id: Some(entity),
        session_id: input.session_id.map(str::to_owned),
        payload: serde_json::to_value(EscalationOpenedPayload {
            kind: input.kind.to_owned(),
            task_id: input.task_id.to_owned(),
            local_id: input.local_id.to_owned(),
            detail: input.detail.to_owned(),
        })?,
    })?;
    Ok(true)
}

/// 独立短事务解除待裁决；同实体最新行已为 `escalation.resolved` 时幂等跳过。
pub fn resolve_escalation(
    conn: &Connection,
    clock: &dyn Clock,
    input: &EscalationResolveInput<'_>,
) -> Result<bool, DispatchError> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome = resolve_escalation_in_open_transaction(conn, clock, input);
    if outcome.is_ok() {
        conn.execute_batch("COMMIT")?;
    } else {
        let _ = conn.execute_batch("ROLLBACK");
    }
    outcome
}

/// 在调用方已开启的写事务内解除待裁决（transition 路由后处理接入用，本切片先落写入口）。
pub fn resolve_escalation_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    input: &EscalationResolveInput<'_>,
) -> Result<bool, DispatchError> {
    let entity = entity_id(input.kind, input.task_id);
    let latest: Option<String> = conn
        .query_row(
            SQL_LATEST_BY_ENTITY,
            params![input.project_key, entity],
            |row| row.get(0),
        )
        .optional()?;
    if latest.as_deref() == Some(EventType::EscalationResolved.as_str()) {
        return Ok(false);
    }
    EventLog::new(conn, clock).append_in_open_transaction(&DispatchAppend {
        project_key: input.project_key.to_owned(),
        slug: Some(input.slug.to_owned()),
        event_type: EventType::EscalationResolved,
        entity_id: Some(entity),
        session_id: None,
        payload: serde_json::to_value(EscalationResolvedPayload {
            kind: input.kind.to_owned(),
            task_id: input.task_id.to_owned(),
            local_id: input.local_id.to_owned(),
            reason: input.reason.to_owned(),
        })?,
    })?;
    Ok(true)
}

/// 路由后处理（design §2.4 第 5 条）：任务离开对应状态面后，按 kind 清单解除该任务
/// 尚未解除的待裁决。返回本次实际解除的 kind 清单（升序，幂等跳过已解除项）。
pub fn resolve_open_kinds(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
    task_id: &str,
    kinds: &[&str],
    reason: &str,
) -> Result<Vec<String>, DispatchError> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let outcome = resolve_open_kinds_in_open_transaction(
        conn,
        clock,
        project_key,
        slug,
        task_id,
        kinds,
        reason,
    );
    if outcome.is_ok() {
        conn.execute_batch("COMMIT")?;
    } else {
        let _ = conn.execute_batch("ROLLBACK");
    }
    outcome
}

pub fn resolve_open_kinds_in_open_transaction(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
    task_id: &str,
    kinds: &[&str],
    reason: &str,
) -> Result<Vec<String>, DispatchError> {
    let events =
        EventLog::new(conn, clock).list_by_scope(project_key, Stream::Escalation, Some(slug))?;
    let mut latest: HashMap<&str, &DispatchEvent> = HashMap::new();
    for event in &events {
        latest.insert(event.entity_id.as_deref().unwrap_or(""), event);
    }
    let mut resolved: Vec<String> = Vec::new();
    for event in latest.into_values() {
        if event.event_type != EventType::EscalationOpened {
            continue;
        }
        let Ok(payload) = serde_json::from_str::<EscalationOpenedPayload>(&event.payload_json)
        else {
            continue;
        };
        if payload.task_id != task_id || !kinds.contains(&payload.kind.as_str()) {
            continue;
        }
        resolve_escalation_in_open_transaction(
            conn,
            clock,
            &EscalationResolveInput {
                project_key,
                slug,
                kind: &payload.kind,
                task_id,
                local_id: &payload.local_id,
                reason,
            },
        )?;
        resolved.push(payload.kind);
    }
    resolved.sort();
    Ok(resolved)
}

#[derive(Debug, Clone, Copy)]
pub struct StatusLeaveInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    pub task_id: &'a str,
    pub from: TaskStatus,
    pub to: TaskStatus,
    pub reason: &'a str,
}

#[must_use]
pub fn kinds_for_left_status(from: TaskStatus, to: TaskStatus) -> &'static [&'static str] {
    if from == to {
        return &[];
    }
    match from {
        TaskStatus::Blocked => &BLOCKED_KINDS,
        TaskStatus::Completed => std::slice::from_ref(&BRANCH_CHECK_KIND),
        _ => &[],
    }
}

pub fn resolve_on_status_leave(
    conn: &Connection,
    clock: &dyn Clock,
    input: &StatusLeaveInput<'_>,
) -> Result<Vec<String>, DispatchError> {
    let kinds = kinds_for_left_status(input.from, input.to);
    if kinds.is_empty() {
        return Ok(Vec::new());
    }
    resolve_open_kinds(
        conn,
        clock,
        input.project_key,
        input.slug,
        input.task_id,
        kinds,
        input.reason,
    )
}

pub fn resolve_for_restored(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    restored: &[RestoredTaskRef],
    reason: &str,
) -> Result<Vec<(String, Vec<String>)>, DispatchError> {
    let mut resolved = Vec::new();
    for task in restored {
        let kinds = resolve_open_kinds(
            conn,
            clock,
            project_key,
            &task.slug,
            &task.task_id,
            &BLOCKED_KINDS,
            reason,
        )?;
        if !kinds.is_empty() {
            resolved.push((task.local_id.clone(), kinds));
        }
    }
    Ok(resolved)
}

pub fn resolve_after_transition(
    conn: &Connection,
    clock: &dyn Clock,
    input: &StatusLeaveInput<'_>,
    restored: &[RestoredTaskRef],
) -> Result<Vec<String>, DispatchError> {
    let mut resolved = resolve_on_status_leave(conn, clock, input)?;
    if !restored.is_empty() {
        let auto_reason = format!("关联流转触发自动恢复：{}", input.reason);
        for (_, kinds) in
            resolve_for_restored(conn, clock, input.project_key, restored, &auto_reason)?
        {
            resolved.extend(kinds);
        }
        resolved.sort();
        resolved.dedup();
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{DispatchEvent, Stream};

    fn opened(seq: i64, entity_id: &str, kind: &str, task_id: &str) -> DispatchEvent {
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
                "local_id": "01",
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

    fn count(events: &[DispatchEvent], status: Option<&str>) -> usize {
        fold_open(events, &|_| status.map(str::to_owned)).len()
    }

    #[test]
    fn blocked_kinds_release_when_the_task_leaves_blocked() {
        let events = [opened(1, "k:t1", "escalated", "t1")];
        assert_eq!(count(&events, Some("blocked")), 1);
        assert_eq!(count(&events, Some("pending")), 0);
    }

    #[test]
    fn branch_check_kind_releases_when_the_task_leaves_completed() {
        let events = [opened(1, "k:t1", BRANCH_CHECK_KIND, "t1")];
        assert_eq!(count(&events, Some("completed")), 1);
        assert_eq!(count(&events, Some("pending")), 0);
    }

    #[test]
    fn a_later_resolved_event_closes_the_escalation_and_missing_tasks_resolve() {
        let events = [
            opened(1, "k:t1", "escalated", "t1"),
            resolved(2, "k:t1", "escalated", "t1"),
            opened(3, "k:t2", "escalated", "t2"),
        ];
        assert_eq!(count(&events, None), 0);
    }

    #[test]
    fn unresolved_escalations_are_sorted_by_seq() {
        let events = [
            opened(1, "k:t1", "triage_over_limit", "t1"),
            opened(2, "k:t2", "escalated", "t2"),
        ];
        assert_eq!(count(&events, Some("blocked")), 2);
    }
}
