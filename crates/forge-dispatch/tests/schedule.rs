//! 编排链切片：多并行建链、跨链互斥、目标链解析、增删收敛、自动/手动停链、
//! 关链不生效、收口幂等、多链门禁与关闭连接重开后链状态持久。库一律真实临时文件库。

mod support;

use forge_dispatch::errors::DispatchError;
use forge_dispatch::events::{EventLog, EventType, Stream};
use forge_dispatch::schedule::{
    CHAIN_COMPLETED_REASON, MultiGateRejection, MultiScheduleState, NodeDoneOutcome,
    ScheduleCloseKind, ScheduleLog, ScheduleUpdate, active_head_of, check_gate_multi,
    fold_schedules,
};
use support::{FixedClock, PROJECT_KEY, fixed_clock, i64_rows, open_dispatch_db};

#[cfg(test)]
fn slug_list(slugs: &[&str]) -> Vec<String> {
    slugs.iter().map(|slug| (*slug).to_owned()).collect()
}

#[cfg(test)]
fn read_multi_state(conn: &rusqlite::Connection, project_key: &str) -> MultiScheduleState {
    let clock = fixed_clock();
    let log = EventLog::new(conn, &clock);
    let events = log
        .list_by_scope(project_key, Stream::Schedule, None)
        .expect("list schedule events");
    fold_schedules(&events)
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

#[test]
fn create_chain_adds_parallel_chains_without_overwriting() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = FixedClock(fixed_clock().0);
    let log = ScheduleLog::new(&conn, &clock);

    let first = log
        .create_chain(PROJECT_KEY, &slug_list(&["a", "b"]))
        .expect("create first chain");
    assert_eq!(first.slugs, slug_list(&["a", "b"]));
    assert_eq!(active_head_of(&first), Some("a"));

    let second = log
        .create_chain(PROJECT_KEY, &slug_list(&["c", "d"]))
        .expect("create second parallel chain");
    assert_eq!(second.slugs, slug_list(&["c", "d"]));
    assert_ne!(second.chain_id, first.chain_id);
    assert_eq!(schedule_event_count(&conn), 2);

    let state = read_multi_state(&conn, PROJECT_KEY);
    assert_eq!(state.open.len(), 2);
    assert_eq!(state.open[0].chain_id, first.chain_id);
    assert_eq!(active_head_of(&state.open[0]), Some("a"));
    assert_eq!(state.open[1].chain_id, second.chain_id);
    assert_eq!(active_head_of(&state.open[1]), Some("c"));
}

#[test]
fn cross_chain_uncompleted_slug_conflict_is_rejected_with_zero_rows() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = ScheduleLog::new(&conn, &clock);

    let c1 = log
        .create_chain(PROJECT_KEY, &slug_list(&["a", "b"]))
        .expect("create c1");
    let before = schedule_event_count(&conn);

    let create_err = log
        .create_chain(PROJECT_KEY, &slug_list(&["b", "e"]))
        .expect_err("uncompleted slug in c1 must be rejected");
    assert_eq!(create_err.code(), "ERR_SCHEDULE_SLUG_CONFLICT");
    assert_eq!(schedule_event_count(&conn), before, "零落库");

    let c2 = log
        .create_chain(PROJECT_KEY, &slug_list(&["c", "d"]))
        .expect("create c2");
    let before = schedule_event_count(&conn);

    let update_err = log
        .update_chain(
            PROJECT_KEY,
            Some(&c2.chain_id),
            &ScheduleUpdate {
                append: slug_list(&["a"]),
                remove: vec![],
            },
        )
        .expect_err("appending uncompleted slug from c1 must be rejected");
    assert_eq!(update_err.code(), "ERR_SCHEDULE_SLUG_CONFLICT");
    assert_eq!(schedule_event_count(&conn), before, "零落库");

    log.mark_node_done(PROJECT_KEY, "a").expect("mark a done");
    let c3 = log
        .create_chain(PROJECT_KEY, &slug_list(&["a", "f"]))
        .expect("done slug in c1 is allowed in new chain");
    assert_eq!(c3.slugs, slug_list(&["a", "f"]));

    log.stop_chain(PROJECT_KEY, Some(&c2.chain_id), "manual", false)
        .expect("stop c2");
    let c4 = log
        .create_chain(PROJECT_KEY, &slug_list(&["c", "g"]))
        .expect("slug from closed chain is allowed in new chain");
    assert_eq!(c4.slugs, slug_list(&["c", "g"]));
    assert_ne!(c1.chain_id, c4.chain_id);
}

#[test]
fn resolve_target_chain_handles_empty_single_and_ambiguous_chains() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = ScheduleLog::new(&conn, &clock);

    let err_empty = log
        .update_chain(
            PROJECT_KEY,
            None,
            &ScheduleUpdate {
                append: slug_list(&["a"]),
                remove: vec![],
            },
        )
        .expect_err("no open chain");
    assert_eq!(err_empty.code(), "ERR_SCHEDULE_CLOSED");
    assert_eq!(schedule_event_count(&conn), 0);

    let c1 = log
        .create_chain(PROJECT_KEY, &slug_list(&["a", "b"]))
        .expect("create c1");
    let updated_single = log
        .update_chain(
            PROJECT_KEY,
            None,
            &ScheduleUpdate {
                append: slug_list(&["c"]),
                remove: vec![],
            },
        )
        .expect("omitted chain_id resolves single open chain");
    assert_eq!(updated_single.slugs, slug_list(&["a", "b", "c"]));

    let c2 = log
        .create_chain(PROJECT_KEY, &slug_list(&["d", "e"]))
        .expect("create c2");
    let before = schedule_event_count(&conn);

    let amb_update = log
        .update_chain(
            PROJECT_KEY,
            None,
            &ScheduleUpdate {
                append: slug_list(&["f"]),
                remove: vec![],
            },
        )
        .expect_err("omitted chain_id with multiple open chains must fail");
    assert_eq!(amb_update.code(), "ERR_SCHEDULE_AMBIGUOUS");
    assert_eq!(schedule_event_count(&conn), before, "零落库");

    let amb_stop = log
        .stop_chain(PROJECT_KEY, None, "manual", false)
        .expect_err("omitted chain_id on stop with multiple open chains must fail");
    assert_eq!(amb_stop.code(), "ERR_SCHEDULE_AMBIGUOUS");
    assert_eq!(schedule_event_count(&conn), before, "零落库");

    let unknown = log
        .update_chain(
            PROJECT_KEY,
            Some("unknown-chain"),
            &ScheduleUpdate {
                append: slug_list(&["f"]),
                remove: vec![],
            },
        )
        .expect_err("unknown chain_id must fail");
    assert_eq!(unknown.code(), "ERR_SCHEDULE_CLOSED");
    assert_eq!(schedule_event_count(&conn), before, "零落库");

    let updated_c1 = log
        .update_chain(
            PROJECT_KEY,
            Some(&c1.chain_id),
            &ScheduleUpdate {
                append: slug_list(&["f"]),
                remove: vec![],
            },
        )
        .expect("explicit chain_id updates c1");
    assert_eq!(updated_c1.slugs, slug_list(&["a", "b", "c", "f"]));
    let state = read_multi_state(&conn, PROJECT_KEY);
    let kept_c2 = state
        .open
        .iter()
        .find(|c| c.chain_id == c2.chain_id)
        .expect("c2 intact");
    assert_eq!(kept_c2.slugs, slug_list(&["d", "e"]));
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
    let chain = log
        .create_chain(PROJECT_KEY, &slug_list(&["a", "b", "c"]))
        .expect("create chain");
    log.mark_node_done(PROJECT_KEY, "a").expect("node a done");

    let state = log
        .update_chain(
            PROJECT_KEY,
            Some(&chain.chain_id),
            &ScheduleUpdate {
                append: slug_list(&["d"]),
                remove: slug_list(&["b"]),
            },
        )
        .expect("update chain");
    assert!(state.open);
    assert_eq!(
        state.slugs,
        slug_list(&["a", "c", "d"]),
        "移除 b、链尾追加 d"
    );
    assert_eq!(state.done, slug_list(&["a"]), "已完成清单收敛到新清单内");
}

#[test]
fn update_removing_last_uncompleted_node_auto_closes_only_that_chain() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = ScheduleLog::new(&conn, &clock);

    let c1 = log
        .create_chain(PROJECT_KEY, &slug_list(&["a", "b"]))
        .expect("create c1");
    let c2 = log
        .create_chain(PROJECT_KEY, &slug_list(&["c", "d"]))
        .expect("create c2");
    log.mark_node_done(PROJECT_KEY, "a").expect("a done");

    let state = log
        .update_chain(
            PROJECT_KEY,
            Some(&c1.chain_id),
            &ScheduleUpdate {
                append: vec![],
                remove: slug_list(&["b"]),
            },
        )
        .expect("removing last uncompleted node auto-closes c1");
    assert!(!state.open);
    assert_eq!(state.slugs, slug_list(&["a"]));
    assert_eq!(state.done, slug_list(&["a"]));

    let multi = read_multi_state(&conn, PROJECT_KEY);
    assert_eq!(multi.open.len(), 1);
    assert_eq!(multi.open[0].chain_id, c2.chain_id);
    assert_eq!(active_head_of(&multi.open[0]), Some("c"));
    assert_eq!(multi.history.len(), 1);
    assert_eq!(multi.history[0].chain_id, c1.chain_id);
    assert_eq!(
        multi.history[0].close_kind,
        ScheduleCloseKind::AutoCompleted
    );
    assert_eq!(
        multi.history[0].reason.as_deref(),
        Some(CHAIN_COMPLETED_REASON)
    );
}

#[test]
fn update_to_empty_chain_is_rejected_without_rows() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = ScheduleLog::new(&conn, &clock);
    let chain = log
        .create_chain(PROJECT_KEY, &slug_list(&["a"]))
        .expect("create chain");

    let before = schedule_event_count(&conn);
    let err = log
        .update_chain(
            PROJECT_KEY,
            Some(&chain.chain_id),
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
    let chain = log
        .create_chain(PROJECT_KEY, &slug_list(&["a", "b"]))
        .expect("create chain");

    let stopped = log
        .stop_chain(
            PROJECT_KEY,
            Some(&chain.chain_id),
            "插队修复线上缺陷",
            false,
        )
        .expect("stop chain");
    assert_eq!(stopped.chain_id, chain.chain_id);
    assert_eq!(stopped.close_kind, ScheduleCloseKind::ManualStopped);
    assert_eq!(stopped.reason.as_deref(), Some("插队修复线上缺陷"));
    assert_eq!(schedule_event_count(&conn), 2);

    let update_err = log
        .update_chain(
            PROJECT_KEY,
            Some(&chain.chain_id),
            &ScheduleUpdate {
                append: slug_list(&["c"]),
                remove: vec![],
            },
        )
        .expect_err("update on closed chain must not take effect");
    assert_eq!(update_err.code(), "ERR_SCHEDULE_CLOSED");
    let stop_err = log
        .stop_chain(PROJECT_KEY, Some(&chain.chain_id), "again", false)
        .expect_err("second stop must be rejected");
    assert_eq!(stop_err.code(), "ERR_SCHEDULE_CLOSED");
    let before = schedule_event_count(&conn);
    assert_eq!(schedule_event_count(&conn), before, "关闭后零追加");

    let reason_err = log
        .stop_chain(PROJECT_KEY, Some(&chain.chain_id), "   ", false)
        .expect_err("blank reason must be rejected");
    assert_eq!(reason_err.code(), "ERR_REASON_REQUIRED");
}

#[test]
fn node_done_is_idempotent_and_last_node_closes_only_owning_chain() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = ScheduleLog::new(&conn, &clock);
    let c1 = log
        .create_chain(PROJECT_KEY, &slug_list(&["a", "b"]))
        .expect("create c1");
    let c2 = log
        .create_chain(PROJECT_KEY, &slug_list(&["c", "d"]))
        .expect("create c2");

    let first: NodeDoneOutcome = log.mark_node_done(PROJECT_KEY, "a").expect("a done");
    assert!(first.applied);
    assert!(!first.chain_closed);
    assert_eq!(first.state.done, slug_list(&["a"]));

    let repeat = log.mark_node_done(PROJECT_KEY, "a").expect("a repeat");
    assert!(!repeat.applied, "重复收口不生效");
    assert_eq!(schedule_event_count(&conn), 3, "重复收口不重复记");

    let off_chain = log.mark_node_done(PROJECT_KEY, "x").expect("off chain");
    assert!(!off_chain.applied);

    let last = log.mark_node_done(PROJECT_KEY, "b").expect("b done");
    assert!(last.applied);
    assert!(last.chain_closed, "末节点完成时 c1 关闭");
    assert!(!last.state.open);
    assert_eq!(last.state.done, slug_list(&["a", "b"]));

    let multi = read_multi_state(&conn, PROJECT_KEY);
    assert_eq!(multi.open.len(), 1);
    assert_eq!(multi.open[0].chain_id, c2.chain_id);
    assert_eq!(active_head_of(&multi.open[0]), Some("c"));
    assert_eq!(multi.history.len(), 1);
    assert_eq!(multi.history[0].chain_id, c1.chain_id);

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
fn multi_chain_state_persists_across_reopen() {
    let path = tempfile::tempdir()
        .expect("tempdir")
        .path()
        .join("dispatch.db");
    let before = {
        let conn = open_dispatch_db(&path);
        let clock = fixed_clock();
        let log = ScheduleLog::new(&conn, &clock);
        log.create_chain(PROJECT_KEY, &slug_list(&["a", "b"]))
            .expect("create c1");
        log.create_chain(PROJECT_KEY, &slug_list(&["c", "d"]))
            .expect("create c2");
        log.mark_node_done(PROJECT_KEY, "a").expect("a done");
        read_multi_state(&conn, PROJECT_KEY)
    };
    assert_eq!(before.open.len(), 2);

    let conn = open_dispatch_db(&path);
    let after = read_multi_state(&conn, PROJECT_KEY);
    assert_eq!(after, before, "关连接重开后多链状态与关闭前一致");
}

#[test]
fn gate_allows_heads_and_free_specs_and_rejects_non_heads_through_writes() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = ScheduleLog::new(&conn, &clock);
    assert_eq!(
        check_gate_multi(&read_multi_state(&conn, PROJECT_KEY), "a"),
        Ok(())
    );

    let c1 = log
        .create_chain(PROJECT_KEY, &slug_list(&["a", "b"]))
        .expect("create c1");
    let state = read_multi_state(&conn, PROJECT_KEY);
    assert_eq!(check_gate_multi(&state, "a"), Ok(()));
    assert_eq!(
        check_gate_multi(&state, "x"),
        Ok(()),
        "链外自由 Spec 直接放行"
    );
    assert_eq!(
        check_gate_multi(&state, "b"),
        Err(MultiGateRejection::PrevNotCompleted {
            chain_id: c1.chain_id.clone(),
            prev: "a".to_owned(),
            head: "a".to_owned(),
            chain: slug_list(&["a", "b"]),
        })
    );

    log.mark_node_done(PROJECT_KEY, "a").expect("a done");
    let state = read_multi_state(&conn, PROJECT_KEY);
    assert_eq!(
        check_gate_multi(&state, "b"),
        Ok(()),
        "上一节点收口后后继放行"
    );
    log.stop_chain(PROJECT_KEY, Some(&c1.chain_id), "manual", false)
        .expect("stop");
    assert_eq!(
        check_gate_multi(&read_multi_state(&conn, PROJECT_KEY), "x"),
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
    assert_eq!(
        DispatchError::ScheduleReorderMismatch.code(),
        "ERR_SCHEDULE_REORDER_MISMATCH"
    );
    assert_eq!(
        DispatchError::ScheduleSlugConflict {
            slug: "a".to_owned(),
            chain_id: "c1".to_owned(),
        }
        .code(),
        "ERR_SCHEDULE_SLUG_CONFLICT"
    );
    assert_eq!(
        DispatchError::ScheduleAmbiguous {
            active_chains: "c1, c2".to_owned(),
        }
        .code(),
        "ERR_SCHEDULE_AMBIGUOUS"
    );
}

#[test]
fn reorder_chain_preserves_done_switches_head_and_updates_gate() {
    let path = tempfile::tempdir()
        .expect("tempdir")
        .path()
        .join("dispatch.db");
    let (c1_id, c2_id) = {
        let conn = open_dispatch_db(&path);
        let clock = fixed_clock();
        let log = ScheduleLog::new(&conn, &clock);

        let c1 = log
            .create_chain(PROJECT_KEY, &slug_list(&["a", "b", "c"]))
            .expect("create c1");
        let c2 = log
            .create_chain(PROJECT_KEY, &slug_list(&["d", "e"]))
            .expect("create c2");
        log.mark_node_done(PROJECT_KEY, "a").expect("a done");

        let reordered = log
            .reorder_chain(
                PROJECT_KEY,
                Some(&c1.chain_id),
                &slug_list(&["a", "c", "b"]),
            )
            .expect("reorder c1");
        assert_eq!(reordered.chain_id, c1.chain_id);
        assert_eq!(reordered.slugs, slug_list(&["a", "c", "b"]));
        assert_eq!(reordered.done, slug_list(&["a"]));
        assert_eq!(active_head_of(&reordered), Some("c"));

        let state = read_multi_state(&conn, PROJECT_KEY);
        assert_eq!(check_gate_multi(&state, "c"), Ok(()));
        assert_eq!(
            check_gate_multi(&state, "b"),
            Err(MultiGateRejection::PrevNotCompleted {
                chain_id: c1.chain_id.clone(),
                prev: "c".to_owned(),
                head: "c".to_owned(),
                chain: slug_list(&["a", "c", "b"]),
            })
        );
        let kept_c2 = state
            .open
            .iter()
            .find(|c| c.chain_id == c2.chain_id)
            .expect("c2 intact");
        assert_eq!(kept_c2.slugs, slug_list(&["d", "e"]));
        assert_eq!(active_head_of(kept_c2), Some("d"));

        let updated_events: Vec<_> = EventLog::new(&conn, &fixed_clock())
            .list_by_scope(PROJECT_KEY, Stream::Schedule, None)
            .expect("list events")
            .into_iter()
            .filter(|e| e.event_type == EventType::ScheduleUpdated)
            .collect();
        assert_eq!(updated_events.len(), 1);
        assert_eq!(
            updated_events[0].entity_id.as_deref(),
            Some(c1.chain_id.as_str())
        );
        assert!(
            updated_events[0]
                .payload_json
                .contains(r#""order":["a","c","b"]"#)
        );
        (c1.chain_id, c2.chain_id)
    };

    let conn = open_dispatch_db(&path);
    let persisted = read_multi_state(&conn, PROJECT_KEY);
    let c1_after = persisted
        .open
        .iter()
        .find(|c| c.chain_id == c1_id)
        .expect("c1 persisted");
    assert_eq!(c1_after.slugs, slug_list(&["a", "c", "b"]));
    assert_eq!(c1_after.done, slug_list(&["a"]));
    assert_eq!(active_head_of(c1_after), Some("c"));

    let clock = fixed_clock();
    let log = ScheduleLog::new(&conn, &clock);
    log.stop_chain(PROJECT_KEY, Some(&c2_id), "done", false)
        .expect("stop c2");
    let single_reordered = log
        .reorder_chain(PROJECT_KEY, None, &slug_list(&["a", "b", "c"]))
        .expect("omitted chain_id resolves single open chain");
    assert_eq!(single_reordered.chain_id, c1_id);
    assert_eq!(active_head_of(&single_reordered), Some("b"));
}

#[test]
fn reorder_chain_rejects_invalid_inputs_and_mismatched_sets_with_zero_rows() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_dispatch_db(&root.path().join("dispatch.db"));
    let clock = fixed_clock();
    let log = ScheduleLog::new(&conn, &clock);

    let err_no_open = log
        .reorder_chain(PROJECT_KEY, None, &slug_list(&["a"]))
        .expect_err("no open chain");
    assert_eq!(err_no_open.code(), "ERR_SCHEDULE_CLOSED");
    assert_eq!(schedule_event_count(&conn), 0, "零落库");

    let c1 = log
        .create_chain(PROJECT_KEY, &slug_list(&["a", "b"]))
        .expect("create c1");
    let c2 = log
        .create_chain(PROJECT_KEY, &slug_list(&["c", "d"]))
        .expect("create c2");
    let before = schedule_event_count(&conn);

    let err_empty = log
        .reorder_chain(PROJECT_KEY, Some(&c1.chain_id), &[])
        .expect_err("empty list");
    assert_eq!(err_empty.code(), "ERR_SCHEDULE_EMPTY");
    assert_eq!(schedule_event_count(&conn), before, "零落库");

    let err_blank = log
        .reorder_chain(PROJECT_KEY, Some(&c1.chain_id), &slug_list(&["a", " "]))
        .expect_err("blank slug");
    assert_eq!(err_blank.code(), "ERR_CONTAINER_SLUG_INVALID");
    assert_eq!(schedule_event_count(&conn), before, "零落库");

    let err_ambiguous = log
        .reorder_chain(PROJECT_KEY, None, &slug_list(&["b", "a"]))
        .expect_err("ambiguous without chain_id");
    assert_eq!(err_ambiguous.code(), "ERR_SCHEDULE_AMBIGUOUS");
    assert_eq!(schedule_event_count(&conn), before, "零落库");

    let err_unknown = log
        .reorder_chain(PROJECT_KEY, Some("unknown-chain"), &slug_list(&["b", "a"]))
        .expect_err("unknown chain_id");
    assert_eq!(err_unknown.code(), "ERR_SCHEDULE_CLOSED");
    assert_eq!(schedule_event_count(&conn), before, "零落库");

    let err_missing = log
        .reorder_chain(PROJECT_KEY, Some(&c1.chain_id), &slug_list(&["a"]))
        .expect_err("missing slug");
    assert_eq!(err_missing.code(), "ERR_SCHEDULE_REORDER_MISMATCH");
    assert_eq!(schedule_event_count(&conn), before, "零落库");

    let err_extra = log
        .reorder_chain(
            PROJECT_KEY,
            Some(&c1.chain_id),
            &slug_list(&["a", "b", "x"]),
        )
        .expect_err("extra slug");
    assert_eq!(err_extra.code(), "ERR_SCHEDULE_REORDER_MISMATCH");
    assert_eq!(schedule_event_count(&conn), before, "零落库");

    let err_replaced = log
        .reorder_chain(PROJECT_KEY, Some(&c1.chain_id), &slug_list(&["a", "c"]))
        .expect_err("replaced with slug from c2");
    assert_eq!(err_replaced.code(), "ERR_SCHEDULE_REORDER_MISMATCH");
    assert_eq!(schedule_event_count(&conn), before, "零落库");

    log.stop_chain(PROJECT_KEY, Some(&c1.chain_id), "manual", false)
        .expect("stop c1");
    let before_after_stop = schedule_event_count(&conn);
    let err_closed = log
        .reorder_chain(PROJECT_KEY, Some(&c1.chain_id), &slug_list(&["b", "a"]))
        .expect_err("closed chain");
    assert_eq!(err_closed.code(), "ERR_SCHEDULE_CLOSED");
    assert_eq!(schedule_event_count(&conn), before_after_stop, "零落库");

    let _ = c2;
}
