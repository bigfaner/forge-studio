//! 目标 5 待裁决切片：写前查重（同桩未解除不重复记）与按 kind 清单的路由后处理解除
//! （受阻三类在离开受阻态解除、`branch_check_rollback_failed` 仅在离开已完成态解除）。

mod support;

use forge_dispatch::escalations::{
    BLOCKED_KINDS, BRANCH_CHECK_KIND, EscalationOpenInput, fold_open, open_escalation,
    resolve_open_kinds,
};
use forge_dispatch::events::{EventLog, Stream};
use support::{PROJECT_KEY, fixed_clock, open_forge_db};

const SLUG: &str = "escalation-spec";
const TASK_ID: &str = "task-09b";

#[cfg(test)]
fn lock(shared: &forge_db::SharedConn) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
    shared.lock().expect("conn lock")
}

#[cfg(test)]
fn open_input(kind: &str) -> EscalationOpenInput<'_> {
    EscalationOpenInput {
        project_key: PROJECT_KEY,
        slug: SLUG,
        kind,
        task_id: TASK_ID,
        local_id: "1.1",
        detail: "明细",
        session_id: None,
    }
}

#[cfg(test)]
fn escalations(conn: &rusqlite::Connection) -> Vec<forge_dispatch::events::DispatchEvent> {
    EventLog::new(conn, &fixed_clock())
        .list_by_scope(PROJECT_KEY, Stream::Escalation, Some(SLUG))
        .expect("read escalation stream")
}

#[test]
fn the_same_open_escalation_is_not_recorded_twice_while_unresolved() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("forge.db"));
    let clock = fixed_clock();
    let opened_twice = {
        let guard = lock(&shared);
        let conn = &guard;
        let first = open_escalation(conn, &clock, &open_input("escalated")).expect("first open");
        let second = open_escalation(conn, &clock, &open_input("escalated")).expect("second open");
        (first, second)
    };
    assert_eq!(opened_twice, (true, false), "同 entity_id 未解除不重复记");
    let guard = lock(&shared);
    assert_eq!(escalations(&guard).len(), 1);
}

#[test]
fn leaving_blocked_resolves_blocked_kinds_and_leaving_completed_resolves_branch_check() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("forge.db"));
    let clock = fixed_clock();
    {
        let guard = lock(&shared);
        let conn = &guard;
        for kind in BLOCKED_KINDS {
            open_escalation(conn, &clock, &open_input(kind)).expect("open blocked kind");
        }
        open_escalation(conn, &clock, &open_input(BRANCH_CHECK_KIND))
            .expect("open branch check kind");
    }
    {
        let guard = lock(&shared);
        let resolved = resolve_open_kinds(
            &guard,
            &clock,
            PROJECT_KEY,
            SLUG,
            TASK_ID,
            &BLOCKED_KINDS,
            "离开受阻态",
        )
        .expect("resolve blocked kinds");
        assert_eq!(
            resolved,
            ["escalated", "triage_over_limit", "triage_replay_failed"]
        );
    }
    {
        let guard = lock(&shared);
        let events = escalations(&guard);
        let open = fold_open(&events, &|task_id| {
            (task_id == TASK_ID).then(|| "completed".to_owned())
        });
        assert_eq!(
            open.len(),
            1,
            "受阻三类已解除，branch_check 在 completed 态仍挂起"
        );
        assert_eq!(open[0].1.kind, BRANCH_CHECK_KIND);
    }
    {
        let guard = lock(&shared);
        let resolved = resolve_open_kinds(
            &guard,
            &clock,
            PROJECT_KEY,
            SLUG,
            TASK_ID,
            &[BRANCH_CHECK_KIND],
            "离开已完成态",
        )
        .expect("resolve branch check kind");
        assert_eq!(resolved, [BRANCH_CHECK_KIND]);
    }
    let guard = lock(&shared);
    let events = escalations(&guard);
    assert!(
        fold_open(&events, &|_| Some("completed".to_owned())).is_empty(),
        "离开已完成态后 branch_check 待裁决解除"
    );
}

#[test]
fn resolve_is_idempotent_and_writes_one_resolved_row_per_kind() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("forge.db"));
    let clock = fixed_clock();
    {
        let guard = lock(&shared);
        open_escalation(&guard, &clock, &open_input("escalated")).expect("open escalation");
    }
    {
        let guard = lock(&shared);
        let resolved = resolve_open_kinds(
            &guard,
            &clock,
            PROJECT_KEY,
            SLUG,
            TASK_ID,
            &BLOCKED_KINDS,
            "解除一",
        )
        .expect("first resolve");
        assert_eq!(resolved, ["escalated"]);
        let again = resolve_open_kinds(
            &guard,
            &clock,
            PROJECT_KEY,
            SLUG,
            TASK_ID,
            &BLOCKED_KINDS,
            "解除二",
        )
        .expect("second resolve");
        assert!(again.is_empty(), "已解除的桩不重复落解除行");
    }
    let guard = lock(&shared);
    assert_eq!(escalations(&guard).len(), 2);
}

#[test]
fn resolve_after_transition_handles_left_status_and_restored_waiters() {
    use forge_dispatch::escalations::{StatusLeaveInput, resolve_after_transition};
    use forge_task::fixchain::RestoredTaskRef;
    use forge_task::machines::TaskStatus;

    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("forge.db"));
    let clock = fixed_clock();
    let waiter_id = "waiter-task-1";
    {
        let guard = lock(&shared);
        open_escalation(&guard, &clock, &open_input(BRANCH_CHECK_KIND)).expect("open branch check");
        open_escalation(
            &guard,
            &clock,
            &EscalationOpenInput {
                project_key: PROJECT_KEY,
                slug: SLUG,
                kind: "escalated",
                task_id: waiter_id,
                local_id: "1.2",
                detail: "等待者旧裁决",
                session_id: None,
            },
        )
        .expect("open waiter escalation");
    }
    let resolved = {
        let guard = lock(&shared);
        resolve_after_transition(
            &guard,
            &clock,
            &StatusLeaveInput {
                project_key: PROJECT_KEY,
                slug: SLUG,
                task_id: TASK_ID,
                from: TaskStatus::Completed,
                to: TaskStatus::Interrupted,
                reason: "人工纠偏",
            },
            &[RestoredTaskRef {
                task_id: waiter_id.to_owned(),
                slug: SLUG.to_owned(),
                local_id: "1.2".to_owned(),
            }],
        )
        .expect("resolve after transition")
    };
    assert_eq!(resolved, [BRANCH_CHECK_KIND, "escalated"]);
    let guard = lock(&shared);
    let events = escalations(&guard);
    assert_eq!(
        fold_open(&events, &|task_id| match task_id {
            TASK_ID => Some("completed".to_owned()),
            id if id == waiter_id => Some("blocked".to_owned()),
            _ => None,
        })
        .len(),
        0
    );
}
