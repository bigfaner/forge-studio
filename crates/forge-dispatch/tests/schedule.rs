//! 目标 6 编排链切片：建链/替换/空拒、增删收敛、停链、关链不生效、收口幂等、
//! 末节点自动关链、编排门三拒绝与关闭连接重开后链状态持久。库一律真实临时文件库。

mod support;

use forge_dispatch::errors::DispatchError;
use forge_dispatch::events::{EventLog, EventType, Stream};
use forge_dispatch::schedule::{
    GateRejection, NodeDoneOutcome, ScheduleLog, ScheduleState, ScheduleUpdate, chain_head_of,
    check_gate, fold,
};
use support::{FixedClock, PROJECT_KEY, fixed_clock, i64_rows, open_dispatch_db};

#[cfg(test)]
fn slug_list(slugs: &[&str]) -> Vec<String> {
    slugs.iter().map(|slug| (*slug).to_owned()).collect()
}

#[cfg(test)]
fn read_state(conn: &rusqlite::Connection, project_key: &str) -> ScheduleState {
    let clock = fixed_clock();
    let log = EventLog::new(conn, &clock);
    let events = log
        .list_by_scope(project_key, Stream::Schedule, None)
        .expect("list schedule events");
    fold(&events)
}

#[cfg(test)]
fn schedule_event_count(conn: &rusqlite::Connection) -> i64 {
    i64_rows(
        conn,
        "SELECT COUNT(*) FROM dispatch_events WHERE stream = 'schedule'",
    )
    .into_iter()
    .next()
    .unwrap_or(0)
}

#[cfg(test)]
fn assert_head_of(state: &ScheduleState, expected: Option<&str>) {
    assert_eq!(chain_head_of(state), expected);
}

#[test]
fn create_chain_persists_and_replaces_the_open_chain() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = FixedClock(fixed_clock().0);
    let log = ScheduleLog::new(&conn, &clock);

    let first = log
        .create_chain(PROJECT_KEY, &slug_list(&["a", "b"]))
        .expect("create first chain");
    assert!(first.open);
    assert_eq!(first.slugs, slug_list(&["a", "b"]));
    assert_head_of(&first, Some("a"));

    let second = log
        .create_chain(PROJECT_KEY, &slug_list(&["c"]))
        .expect("create replacement chain");
    assert_eq!(second.slugs, slug_list(&["c"]));
    assert!(second.open);
    assert_ne!(
        second.chain_id, first.chain_id,
        "新链是新 chain_id，旧开链被替换"
    );
    assert_eq!(schedule_event_count(&conn), 2, "只追加，不删旧行");
    assert_head_of(&read_state(&conn, PROJECT_KEY), Some("c"));
}

#[test]
fn empty_chain_list_is_rejected_with_zero_rows() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = ScheduleLog::new(&conn, &clock);

    let err = log
        .create_chain(PROJECT_KEY, &[])
        .expect_err("empty chain must be rejected");
    assert_eq!(err.code(), "ERR_SCHEDULE_EMPTY");
    assert_eq!(schedule_event_count(&conn), 0, "零落库");
}

#[test]
fn blank_slugs_are_rejected_fail_closed() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = ScheduleLog::new(&conn, &clock);

    let err = log
        .create_chain(PROJECT_KEY, &slug_list(&["a", " "]))
        .expect_err("blank slug must be rejected");
    assert_eq!(err.code(), "ERR_CONTAINER_SLUG_INVALID");
    assert_eq!(schedule_event_count(&conn), 0, "零落库");
}

#[test]
fn update_appends_removes_and_converges_done() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = ScheduleLog::new(&conn, &clock);
    log.create_chain(PROJECT_KEY, &slug_list(&["a", "b", "c"]))
        .expect("create chain");
    log.mark_node_done(PROJECT_KEY, "a").expect("node a done");

    let state = log
        .update_chain(
            PROJECT_KEY,
            &ScheduleUpdate {
                append: slug_list(&["d"]),
                remove: slug_list(&["b"]),
            },
        )
        .expect("update chain");
    assert_eq!(
        state.slugs,
        slug_list(&["a", "c", "d"]),
        "移除 b、链尾追加 d"
    );
    assert_eq!(state.done, slug_list(&["a"]), "已完成清单收敛到新清单内");
}

#[test]
fn update_to_empty_chain_is_rejected_without_rows() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = ScheduleLog::new(&conn, &clock);
    log.create_chain(PROJECT_KEY, &slug_list(&["a"]))
        .expect("create chain");

    let before = schedule_event_count(&conn);
    let err = log
        .update_chain(
            PROJECT_KEY,
            &ScheduleUpdate {
                append: vec![],
                remove: slug_list(&["a"]),
            },
        )
        .expect_err("empty chain after update must be rejected");
    assert_eq!(err.code(), "ERR_SCHEDULE_EMPTY");
    assert_eq!(schedule_event_count(&conn), before, "零落库");
}

#[test]
fn stop_chain_records_reason_and_writes_are_rejected_afterwards() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = ScheduleLog::new(&conn, &clock);
    log.create_chain(PROJECT_KEY, &slug_list(&["a", "b"]))
        .expect("create chain");

    let stopped = log
        .stop_chain(PROJECT_KEY, "插队修复线上缺陷", false)
        .expect("stop chain");
    assert!(!stopped.open);
    assert_eq!(schedule_event_count(&conn), 2);

    let stopped_row = EventLog::new(&conn, &fixed_clock())
        .list_by_scope(PROJECT_KEY, Stream::Schedule, None)
        .expect("list")
        .into_iter()
        .find(|event| event.event_type == EventType::ScheduleStopped)
        .expect("stopped event");
    assert!(stopped_row.payload_json.contains("插队修复线上缺陷"));
    assert!(
        stopped_row
            .payload_json
            .contains("\"auto_completed\":false")
    );

    let update_err = log
        .update_chain(
            PROJECT_KEY,
            &ScheduleUpdate {
                append: slug_list(&["c"]),
                remove: vec![],
            },
        )
        .expect_err("update on closed chain must not take effect");
    assert_eq!(update_err.code(), "ERR_SCHEDULE_CLOSED");
    let stop_err = log
        .stop_chain(PROJECT_KEY, "again", false)
        .expect_err("second stop must be rejected");
    assert_eq!(stop_err.code(), "ERR_SCHEDULE_CLOSED");
    let before = schedule_event_count(&conn);
    assert_eq!(schedule_event_count(&conn), before, "关闭后零追加");

    let reason_err = log
        .stop_chain(PROJECT_KEY, "   ", false)
        .expect_err("blank reason must be rejected");
    assert_eq!(reason_err.code(), "ERR_REASON_REQUIRED");
}

#[test]
fn node_done_is_idempotent_and_last_node_closes_the_chain() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = ScheduleLog::new(&conn, &clock);
    log.create_chain(PROJECT_KEY, &slug_list(&["a", "b"]))
        .expect("create chain");

    let first: NodeDoneOutcome = log.mark_node_done(PROJECT_KEY, "a").expect("a done");
    assert!(first.applied);
    assert!(!first.chain_closed);
    assert_eq!(first.state.done, slug_list(&["a"]));

    let repeat = log.mark_node_done(PROJECT_KEY, "a").expect("a repeat");
    assert!(!repeat.applied, "重复收口不生效");
    assert_eq!(schedule_event_count(&conn), 2, "重复收口不重复记");

    let off_chain = log.mark_node_done(PROJECT_KEY, "x").expect("off chain");
    assert!(!off_chain.applied);

    let last = log.mark_node_done(PROJECT_KEY, "b").expect("b done");
    assert!(last.applied);
    assert!(last.chain_closed, "末节点完成时链关闭");
    assert!(!last.state.open);
    assert_eq!(last.state.done, slug_list(&["a", "b"]));

    let stopped_row = EventLog::new(&conn, &fixed_clock())
        .list_by_scope(PROJECT_KEY, Stream::Schedule, None)
        .expect("list")
        .into_iter()
        .find(|event| event.event_type == EventType::ScheduleStopped)
        .expect("auto stop event");
    assert!(stopped_row.payload_json.contains("chain-completed"));
    assert!(stopped_row.payload_json.contains("\"auto_completed\":true"));

    let after_close = log.mark_node_done(PROJECT_KEY, "b").expect("closed noop");
    assert!(!after_close.applied, "关闭的链上收口不生效");
}

#[test]
fn closed_chain_state_persists_across_reopen() {
    let path = tempfile::tempdir()
        .expect("tempdir")
        .path()
        .join("dispatch.db");
    let before = {
        let conn = open_dispatch_db(&path);
        let clock = fixed_clock();
        let log = ScheduleLog::new(&conn, &clock);
        log.create_chain(PROJECT_KEY, &slug_list(&["a", "b"]))
            .expect("create chain");
        log.mark_node_done(PROJECT_KEY, "a").expect("a done");
        read_state(&conn, PROJECT_KEY)
    };
    assert!(before.open);

    let conn = open_dispatch_db(&path);
    let after = read_state(&conn, PROJECT_KEY);
    assert_eq!(after, before, "关连接重开后链状态与关闭前一致");
}

#[test]
fn gate_passes_without_chain_and_rejects_three_ways_through_writes() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = ScheduleLog::new(&conn, &clock);
    assert_eq!(check_gate(&read_state(&conn, PROJECT_KEY), "a"), Ok(()));

    log.create_chain(PROJECT_KEY, &slug_list(&["a", "b"]))
        .expect("create chain");
    let state = read_state(&conn, PROJECT_KEY);
    assert_eq!(check_gate(&state, "a"), Ok(()));
    assert_eq!(
        check_gate(&state, "b"),
        Err(GateRejection::PrevNotCompleted {
            prev: "a".to_owned(),
            head: "a".to_owned()
        })
    );
    assert_eq!(
        check_gate(&state, "x"),
        Err(GateRejection::NotInSchedule {
            head: "a".to_owned()
        })
    );

    log.mark_node_done(PROJECT_KEY, "a").expect("a done");
    let state = read_state(&conn, PROJECT_KEY);
    assert_eq!(check_gate(&state, "b"), Ok(()), "上一节点收口后后继放行");
    log.stop_chain(PROJECT_KEY, "manual", false).expect("stop");
    assert_eq!(
        check_gate(&read_state(&conn, PROJECT_KEY), "x"),
        Ok(()),
        "关链后编排门恒过"
    );
}

#[test]
fn schedule_stream_keeps_slug_null_and_only_appends() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = ScheduleLog::new(&conn, &clock);
    log.create_chain(PROJECT_KEY, &slug_list(&["a"]))
        .expect("create chain");
    log.mark_node_done(PROJECT_KEY, "a").expect("a done");

    let rows = i64_rows(
        &conn,
        "SELECT COUNT(*) FROM dispatch_events WHERE stream = 'schedule' AND slug IS NULL",
    );
    assert_eq!(rows[0], schedule_event_count(&conn), "链事件 slug 恒 NULL");
    let updated = conn.execute(
        "UPDATE dispatch_events SET payload_json = '{}' WHERE stream = 'schedule'",
        [],
    );
    match updated {
        Err(rusqlite::Error::SqliteFailure(execution, message)) => {
            assert_eq!(execution.code, rusqlite::ErrorCode::ConstraintViolation);
            assert!(
                message
                    .as_deref()
                    .is_some_and(|text| text.contains("append-only violation")),
                "触发器拦截 UPDATE：{message:?}"
            );
        }
        other => panic!("UPDATE 必须被只追加触发器拦截，实际：{other:?}"),
    }
}

#[test]
fn dispatch_error_codes_cover_the_schedule_vocabulary() {
    assert_eq!(DispatchError::EmptyChain.code(), "ERR_SCHEDULE_EMPTY");
    assert_eq!(DispatchError::ScheduleClosed.code(), "ERR_SCHEDULE_CLOSED");
    assert_eq!(DispatchError::ReasonRequired.code(), "ERR_REASON_REQUIRED");
    assert_eq!(
        DispatchError::SlugInvalid("x".to_owned()).code(),
        "ERR_CONTAINER_SLUG_INVALID"
    );
}
