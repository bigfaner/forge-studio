//! `attempt` 流纯折叠：尝试生命周期聚合、`attempt_seq` 推导与当前执行尝试判定。
//!
//! 折叠是纯函数：输入按 `seq` 升序的容器 `attempt` 流切片，输出按领取顺序排列的
//! `AttemptRecord`。当前执行尝试的判定需交叉核对内核现态（design 2.4 第 2 条），
//! 由调用方传入任务状态回看函数，折叠层不触库。

use chrono::DateTime;
use forge_infra::ports::Clock;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::claim::task_status;
use crate::errors::DispatchError;
use crate::events::{DispatchEvent, EventLog, EventType, Stream};
use crate::progress::{StalledInput, StalledKind, record_attempt_stalled};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttemptClaimedPayload {
    pub run_id: Option<String>,
    pub task_id: String,
    pub local_id: String,
    pub attempt_seq: u32,
    pub expert: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttemptSettledPayload {
    pub task_id: String,
    pub local_id: String,
    pub terminal_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttemptReleasedPayload {
    pub task_id: String,
    pub local_id: String,
    pub reason: String,
}

/// 一次尝试：同 `entity_id`（attempt_id）事件流折叠的现值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptRecord {
    pub attempt_id: String,
    pub claimed_seq: i64,
    pub claimed_at: String,
    pub session_id: Option<String>,
    /// 容器 slug（事件列），供 hook 切片合成任务键与简报。
    pub slug: String,
    pub claim: AttemptClaimedPayload,
    pub terminal_status: Option<String>,
    pub released: bool,
    pub worker_stopped: bool,
}

/// 纯折叠：重放容器 `attempt` 流，得按领取顺序排列的尝试记录；坏载荷行跳过不致命。
#[must_use]
pub fn fold(events: &[DispatchEvent]) -> Vec<AttemptRecord> {
    let mut records: Vec<AttemptRecord> = Vec::new();
    for event in events {
        apply_event(&mut records, event);
    }
    records
}

fn apply_event(records: &mut Vec<AttemptRecord>, event: &DispatchEvent) {
    let Some(attempt_id) = event.entity_id.as_deref() else {
        return;
    };
    match event.event_type {
        EventType::AttemptClaimed => {
            let Ok(claim) = serde_json::from_str::<AttemptClaimedPayload>(&event.payload_json)
            else {
                return;
            };
            records.push(AttemptRecord {
                attempt_id: attempt_id.to_owned(),
                claimed_seq: event.seq,
                claimed_at: event.created_at.clone(),
                session_id: event.session_id.clone(),
                slug: event.slug.clone().unwrap_or_default(),
                claim,
                terminal_status: None,
                released: false,
                worker_stopped: false,
            });
        }
        EventType::AttemptSettled => {
            let Ok(payload) = serde_json::from_str::<AttemptSettledPayload>(&event.payload_json)
            else {
                return;
            };
            if let Some(record) = record_by_id(records, attempt_id) {
                record.terminal_status = Some(payload.terminal_status);
            }
        }
        EventType::AttemptReleased => {
            let Ok(payload) = serde_json::from_str::<AttemptReleasedPayload>(&event.payload_json)
            else {
                return;
            };
            let _ = payload;
            if let Some(record) = record_by_id(records, attempt_id) {
                record.released = true;
            }
        }
        EventType::AttemptWorkerStopped => {
            if let Some(record) = record_by_id(records, attempt_id) {
                record.worker_stopped = true;
            }
        }
        _ => {}
    }
}

fn record_by_id<'a>(
    records: &'a mut [AttemptRecord],
    attempt_id: &str,
) -> Option<&'a mut AttemptRecord> {
    records.iter_mut().find(|r| r.attempt_id == attempt_id)
}

/// `attempt_seq` 推导：同容器切片中该任务既有尝试数 + 1（调用时新尝试尚未追加）。
#[must_use]
pub fn attempt_seq(events: &[DispatchEvent], task_id: &str) -> u32 {
    let claimed_count = events
        .iter()
        .filter(|event| event.event_type == EventType::AttemptClaimed)
        .filter(|event| {
            serde_json::from_str::<AttemptClaimedPayload>(&event.payload_json)
                .is_ok_and(|payload| payload.task_id == task_id)
        })
        .count();
    u32::try_from(claimed_count)
        .unwrap_or(u32::MAX)
        .saturating_add(1)
}

/// 当前执行尝试：未封口（`terminal_status` 缺席）、未释放（released 尝试已随认领退回
/// 或重领封口，不再占并发名额）且对应任务仍在进行中（内核现态由 `status_of` 提供，
/// 缺席即非执行中）。
pub fn executing(
    records: &[AttemptRecord],
    status_of: impl Fn(&str) -> Option<String>,
) -> Vec<&AttemptRecord> {
    records
        .iter()
        .filter(|record| record.terminal_status.is_none())
        .filter(|record| !record.released)
        .filter(|record| {
            status_of(&record.claim.task_id).is_some_and(|status| status == "in_progress")
        })
        .collect()
}

pub fn is_task_in_flight(
    records: &[AttemptRecord],
    task_id: &str,
    status_of: impl Fn(&str) -> Option<String>,
) -> bool {
    executing(records, status_of)
        .into_iter()
        .any(|record| record.claim.task_id == task_id && !record.worker_stopped)
}

pub fn has_in_flight_attempt(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
    task_id: &str,
) -> Result<bool, DispatchError> {
    let status = task_status(conn, project_key, task_id)?;
    if status.as_deref() != Some("in_progress") {
        return Ok(false);
    }
    let events =
        EventLog::new(conn, clock).list_by_scope(project_key, Stream::Attempt, Some(slug))?;
    let records = fold(&events);
    Ok(is_task_in_flight(&records, task_id, |id| {
        (id == task_id).then(|| "in_progress".to_owned())
    }))
}

/// 领取后无匹配 worker 启动信号的告警阈值（秒），与 `claim.rs` 的认领退回阈值同值：
/// 超过即先标 `attempt.stalled(dispatch_timeout)`，退回本身由步进开头的认领退回执行。
pub const DISPATCH_START_TIMEOUT_SECS: i64 = 7200;

/// 领取后超时未启动巡检：当前执行尝试超过阈值仍无匹配 worker 启动信号时标
/// `attempt.stalled(dispatch_timeout)`（同 `attempt_id` + `kind` 去重），不改任务状态。
pub fn mark_dispatch_timeout_stalled(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
) -> Result<(), DispatchError> {
    let events =
        EventLog::new(conn, clock).list_by_scope(project_key, Stream::Attempt, Some(slug))?;
    let records = fold(&events);
    let now = clock.now();
    for record in executing(&records, |task_id| {
        task_status(conn, project_key, task_id).ok().flatten()
    }) {
        let started = events.iter().any(|event| {
            event.entity_id.as_deref() == Some(record.attempt_id.as_str())
                && event.event_type == EventType::AttemptWorkerStarted
        });
        if started {
            continue;
        }
        let elapsed_secs = DateTime::parse_from_rfc3339(&record.claimed_at).map_or(0, |claimed| {
            (now - claimed.with_timezone(&chrono::Utc))
                .num_seconds()
                .max(0)
        });
        if elapsed_secs <= DISPATCH_START_TIMEOUT_SECS {
            continue;
        }
        record_attempt_stalled(
            conn,
            clock,
            &StalledInput {
                project_key,
                slug,
                attempt_id: &record.attempt_id,
                task_id: &record.claim.task_id,
                kind: StalledKind::DispatchTimeout,
                elapsed_secs: u64::try_from(elapsed_secs).unwrap_or(u64::MAX),
            },
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Stream;

    fn event(
        seq: i64,
        event_type: EventType,
        attempt_id: &str,
        payload_json: &str,
        created_at: &str,
    ) -> DispatchEvent {
        DispatchEvent {
            seq,
            id: String::new(),
            project_key: "p".to_owned(),
            slug: Some("s".to_owned()),
            stream: Stream::Attempt,
            event_type,
            entity_id: Some(attempt_id.to_owned()),
            session_id: Some("claude-code:s1".to_owned()),
            payload_json: payload_json.to_owned(),
            created_at: created_at.to_owned(),
        }
    }

    fn claimed(seq: i64, attempt_id: &str, task_id: &str, created_at: &str) -> DispatchEvent {
        event(
            seq,
            EventType::AttemptClaimed,
            attempt_id,
            &serde_json::json!({
                "run_id": "run-1",
                "task_id": task_id,
                "local_id": "01",
                "attempt_seq": 1,
                "expert": null
            })
            .to_string(),
            created_at,
        )
    }

    #[test]
    fn fold_aggregates_attempts_by_entity_id_in_claim_order() {
        let events = [
            claimed(1, "a1", "t1", "2026-06-01T08:00:00.000Z"),
            event(
                2,
                EventType::AttemptSettled,
                "a1",
                r#"{"task_id":"t1","local_id":"01","terminal_status":"completed"}"#,
                "2026-06-01T09:00:00.000Z",
            ),
            claimed(3, "a2", "t1", "2026-06-01T10:00:00.000Z"),
        ];

        let records = fold(&events);

        assert_eq!(records.len(), 2);
        assert_eq!(records[0].attempt_id, "a1");
        assert_eq!(records[0].terminal_status.as_deref(), Some("completed"));
        assert_eq!(records[1].attempt_id, "a2");
        assert_eq!(records[1].terminal_status, None);
        assert_eq!(records[1].claim.run_id.as_deref(), Some("run-1"));
        assert_eq!(records[1].session_id.as_deref(), Some("claude-code:s1"));
    }

    #[test]
    fn released_marks_the_record_without_closing_it() {
        let events = [
            claimed(1, "a1", "t1", "2026-06-01T08:00:00.000Z"),
            event(
                2,
                EventType::AttemptReleased,
                "a1",
                r#"{"task_id":"t1","local_id":"01","reason":"dispatch_timeout"}"#,
                "2026-06-01T08:10:00.000Z",
            ),
        ];

        let records = fold(&events);

        assert!(records[0].released);
        assert_eq!(records[0].terminal_status, None);
    }

    #[test]
    fn malformed_and_foreign_events_are_skipped() {
        let events = [
            event(1, EventType::AttemptClaimed, "a1", "not-json", "t"),
            event(2, EventType::AttemptReleased, "a1", "not-json", "t"),
            event(3, EventType::AttemptWorkerStarted, "a1", "{}", "t"),
            event(4, EventType::RunEnded, "r1", "{}", "t"),
        ];
        assert_eq!(fold(&events), Vec::new());
    }

    #[test]
    fn released_row_targets_only_its_own_attempt_and_leaves_settled_ones_alone() {
        let events = [
            claimed(1, "a1", "t1", "t"),
            event(
                2,
                EventType::AttemptSettled,
                "a1",
                r#"{"task_id":"t1","local_id":"01","terminal_status":"completed"}"#,
                "t",
            ),
            claimed(3, "a2", "t1", "t"),
            event(
                4,
                EventType::AttemptReleased,
                "a1",
                r#"{"task_id":"t1","local_id":"01","reason":"task_left_in_progress"}"#,
                "t",
            ),
        ];

        let records = fold(&events);

        assert!(records[0].released);
        assert_eq!(records[0].terminal_status.as_deref(), Some("completed"));
        assert!(!records[1].released);
        assert_eq!(records[1].terminal_status, None);
    }

    #[test]
    fn released_attempts_are_not_currently_executing() {
        let events = [
            claimed(1, "a1", "t1", "t"),
            event(
                2,
                EventType::AttemptReleased,
                "a1",
                r#"{"task_id":"t1","local_id":"01","reason":"task_left_in_progress"}"#,
                "t",
            ),
            claimed(3, "a2", "t1", "t"),
        ];
        let statuses = [("t1", "in_progress")];

        let records = fold(&events);
        let executing = executing(&records, |task_id| {
            statuses
                .iter()
                .find(|(id, _)| *id == task_id)
                .map(|(_, status)| (*status).to_owned())
        });

        assert_eq!(executing.len(), 1);
        assert_eq!(executing[0].attempt_id, "a2");
    }

    #[test]
    fn attempt_seq_counts_prior_claims_of_the_same_task() {
        let events = [
            claimed(1, "a1", "t1", "t"),
            claimed(2, "a2", "t1", "t"),
            claimed(3, "a3", "t2", "t"),
        ];
        assert_eq!(attempt_seq(&events, "t1"), 3);
        assert_eq!(attempt_seq(&events, "t2"), 2);
        assert_eq!(attempt_seq(&events, "t3"), 1);
    }

    #[test]
    fn executing_needs_both_open_record_and_in_progress_kernel_status() {
        let events = [
            claimed(1, "a1", "t1", "t"),
            claimed(2, "a2", "t2", "t"),
            claimed(3, "a3", "t3", "t"),
            event(
                4,
                EventType::AttemptSettled,
                "a2",
                r#"{"task_id":"t2","local_id":"01","terminal_status":"completed"}"#,
                "t",
            ),
        ];
        let statuses = [
            ("t1", "in_progress"),
            ("t2", "in_progress"),
            ("t3", "pending"),
        ];

        let records = fold(&events);
        let executing = executing(&records, |task_id| {
            statuses
                .iter()
                .find(|(id, _)| *id == task_id)
                .map(|(_, status)| (*status).to_owned())
        });

        assert_eq!(executing.len(), 1);
        assert_eq!(executing[0].claim.task_id, "t1");
    }

    #[test]
    fn is_task_in_flight_excludes_worker_stopped_and_settled_and_released() {
        let events = [
            claimed(1, "a-active", "t-active", "t"),
            claimed(2, "a-stopped", "t-stopped", "t"),
            event(
                3,
                EventType::AttemptWorkerStopped,
                "a-stopped",
                r#"{"task_id":"t-stopped","settled":false,"exited_without_submit":true}"#,
                "t",
            ),
            claimed(4, "a-released", "t-released", "t"),
            event(
                5,
                EventType::AttemptReleased,
                "a-released",
                r#"{"task_id":"t-released","local_id":"01","reason":"dispatch_timeout"}"#,
                "t",
            ),
            claimed(6, "a-settled", "t-settled", "t"),
            event(
                7,
                EventType::AttemptSettled,
                "a-settled",
                r#"{"task_id":"t-settled","local_id":"01","terminal_status":"completed"}"#,
                "t",
            ),
            claimed(8, "a-interrupted", "t-interrupted", "t"),
        ];
        let records = fold(&events);
        let status_of = |task_id: &str| match task_id {
            "t-interrupted" => Some("interrupted".to_owned()),
            _ => Some("in_progress".to_owned()),
        };

        assert!(is_task_in_flight(&records, "t-active", status_of));
        assert!(!is_task_in_flight(&records, "t-stopped", status_of));
        assert!(!is_task_in_flight(&records, "t-released", status_of));
        assert!(!is_task_in_flight(&records, "t-settled", status_of));
        assert!(!is_task_in_flight(&records, "t-interrupted", status_of));
        assert!(!is_task_in_flight(&records, "t-unknown", status_of));
    }

    #[test]
    fn is_task_in_flight_remains_true_when_newer_attempt_is_active_after_stopped_one() {
        let events = [
            claimed(1, "a1", "t1", "t"),
            event(
                2,
                EventType::AttemptWorkerStopped,
                "a1",
                r#"{"task_id":"t1","settled":false,"exited_without_submit":true}"#,
                "t",
            ),
            claimed(3, "a2", "t1", "t"),
        ];
        let records = fold(&events);
        assert!(is_task_in_flight(&records, "t1", |_| {
            Some("in_progress".to_owned())
        }));
    }

    #[test]
    fn attempt_claimed_payload_is_backward_compatible_without_worktree() {
        let legacy_json =
            r#"{"run_id":"r1","task_id":"t1","local_id":"1.1","attempt_seq":1,"expert":null}"#;
        let legacy: AttemptClaimedPayload = serde_json::from_str(legacy_json).expect("legacy");
        assert_eq!(legacy.worktree, None);

        let serialized_none = serde_json::to_string(&legacy).expect("serialize none");
        assert!(!serialized_none.contains("worktree"));

        let with_worktree = AttemptClaimedPayload {
            worktree: Some("/repo/wt-a".to_owned()),
            ..legacy
        };
        let roundtrip: AttemptClaimedPayload =
            serde_json::from_str(&serde_json::to_string(&with_worktree).expect("serialize some"))
                .expect("roundtrip");
        assert_eq!(roundtrip.worktree.as_deref(), Some("/repo/wt-a"));
    }
}
