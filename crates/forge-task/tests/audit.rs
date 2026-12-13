mod support;

use forge_task::audit::{AuditActor, AuditAppend, TaskRecordRepo};
use forge_task::errors::TaskError;
use rusqlite::params;
use support::{FixedClock, fixed_clock, open_task_db, seed_task};

fn sample<'a>(
    task_id: &'a str,
    verb: &'a str,
    from: Option<&'a str>,
    to: Option<&'a str>,
) -> AuditAppend<'a> {
    AuditAppend {
        task_id,
        verb,
        from_status: from,
        to_status: to,
        note: None,
        payload_json: None,
        dispatch_digest: None,
        loop_sourced: false,
        actor: AuditActor::PluginTool,
        session_id: None,
    }
}

#[test]
fn append_writes_one_row_per_action() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("audit.db"));
    seed_task(&conn, "task-1");
    let clock = fixed_clock();
    let repo = TaskRecordRepo::new(&conn, &clock);

    repo.append(&sample("task-1", "add", None, None))
        .expect("append add");
    repo.append(&sample(
        "task-1",
        "claimTask",
        Some("pending"),
        Some("in_progress"),
    ))
    .expect("append claim");

    let records = repo.list_by_task("task-1").expect("list records");
    assert_eq!(records.len(), 2);
    let mut verbs: Vec<&str> = records.iter().map(|r| r.verb.as_str()).collect();
    verbs.sort_unstable();
    assert_eq!(verbs, ["add", "claimTask"]);
}

#[test]
fn append_carries_statuses_reason_actor_session_and_time() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("audit.db"));
    seed_task(&conn, "task-1");
    let clock = fixed_clock();
    let repo = TaskRecordRepo::new(&conn, &clock);

    repo.append(&AuditAppend {
        task_id: "task-1",
        verb: "transitionTask",
        from_status: Some("in_progress"),
        to_status: Some("interrupted"),
        note: Some("worker 跑飞，人工纠偏"),
        payload_json: None,
        dispatch_digest: None,
        loop_sourced: false,
        actor: AuditActor::Ui,
        session_id: Some("session-abc"),
    })
    .expect("append transition");

    let records = repo.list_by_task("task-1").expect("list records");
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record.from_status.as_deref(), Some("in_progress"));
    assert_eq!(record.to_status.as_deref(), Some("interrupted"));
    assert_eq!(record.note.as_deref(), Some("worker 跑飞，人工纠偏"));
    assert_eq!(record.actor, "ui");
    assert_eq!(record.session_id.as_deref(), Some("session-abc"));
    assert_eq!(record.created_at, "2026-06-01T08:30:00.000Z");
    assert_eq!(record.updated_at, "2026-06-01T08:30:00.000Z");
    assert!(!record.loop_sourced);
}

#[test]
fn append_covers_optional_payload_and_loop_sourced_columns() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("audit.db"));
    seed_task(&conn, "task-1");
    let clock = fixed_clock();
    let repo = TaskRecordRepo::new(&conn, &clock);

    repo.append(&AuditAppend {
        task_id: "task-1",
        verb: "claimTask",
        from_status: Some("pending"),
        to_status: Some("in_progress"),
        note: None,
        payload_json: Some(r#"{"brief":"b"}"#),
        dispatch_digest: Some("digest-1"),
        loop_sourced: true,
        actor: AuditActor::PluginTool,
        session_id: Some("session-1"),
    })
    .expect("append claim");

    let records = repo.list_by_task("task-1").expect("list records");
    assert_eq!(records[0].payload_json.as_deref(), Some(r#"{"brief":"b"}"#));
    assert_eq!(records[0].dispatch_digest.as_deref(), Some("digest-1"));
    assert!(records[0].loop_sourced);
}

#[test]
fn unknown_task_is_rejected_with_zero_rows() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("audit.db"));
    let clock = fixed_clock();
    let repo = TaskRecordRepo::new(&conn, &clock);

    let result = repo.append(&sample("missing-task", "add", None, None));
    let err = result.expect_err("外键约束应拒绝未知任务");
    assert_eq!(err.code(), "ERR_DB_ERROR");
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM task_records", [], |row| row.get(0))
        .expect("count task_records");
    assert_eq!(count, 0, "失败写径零落库");
}

#[test]
fn records_are_append_only_via_triggers() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("audit.db"));
    seed_task(&conn, "task-1");
    let clock = fixed_clock();
    let repo = TaskRecordRepo::new(&conn, &clock);
    repo.append(&sample("task-1", "add", None, None))
        .expect("append");

    let update_err = conn
        .execute("UPDATE task_records SET verb = 'tampered'", [])
        .map_err(TaskError::from)
        .expect_err("UPDATE 应被只追加触发器拒绝");
    assert_eq!(update_err.code(), "ERR_DB_ERROR");
    let delete_err = conn
        .execute("DELETE FROM task_records", [])
        .map_err(TaskError::from)
        .expect_err("DELETE 应被只追加触发器拒绝");
    assert_eq!(delete_err.code(), "ERR_DB_ERROR");
    assert!(
        update_err.to_string().contains("append-only violation"),
        "UPDATE 拒绝应来自只追加触发器"
    );
    assert!(
        delete_err.to_string().contains("append-only violation"),
        "DELETE 拒绝应来自只追加触发器"
    );

    let records = repo.list_by_task("task-1").expect("list records");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].verb, "add", "原行未被篡改");
}

#[test]
fn list_by_task_orders_by_time_and_scopes_to_task() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("audit.db"));
    seed_task(&conn, "task-1");
    seed_task(&conn, "task-2");
    let clock = fixed_clock();
    let repo = TaskRecordRepo::new(&conn, &clock);

    repo.append(&sample("task-1", "add", None, None))
        .expect("append first");
    let later_clock = FixedClock(clock.0 + chrono::Duration::seconds(60));
    let repo_later = TaskRecordRepo::new(&conn, &later_clock);
    repo_later
        .append(&sample("task-2", "add", None, None))
        .expect("append other task");
    repo_later
        .append(&sample(
            "task-1",
            "claimTask",
            Some("pending"),
            Some("in_progress"),
        ))
        .expect("append second");

    let records = repo.list_by_task("task-1").expect("list records");
    assert_eq!(records.len(), 2, "不串任务");
    assert_eq!(records[0].verb, "add");
    assert_eq!(records[1].verb, "claimTask");
}

#[test]
fn actor_vocabulary_maps_to_check_constraint_values() {
    assert_eq!(AuditActor::PluginTool.as_str(), "plugin-tool");
    assert_eq!(AuditActor::Ui.as_str(), "ui");
    assert_eq!(AuditActor::Core.as_str(), "core");
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("audit.db"));
    seed_task(&conn, "task-1");
    let clock = fixed_clock();
    let repo = TaskRecordRepo::new(&conn, &clock);
    repo.append(&AuditAppend {
        actor: AuditActor::Core,
        ..sample(
            "task-1",
            "pauseTask",
            Some("in_progress"),
            Some("suspended"),
        )
    })
    .expect("append core actor");
    let actor: String = conn
        .query_row(
            "SELECT actor FROM task_records WHERE task_id = ?1",
            params!["task-1"],
            |row| row.get(0),
        )
        .expect("actor column");
    assert_eq!(actor, "core");
}
