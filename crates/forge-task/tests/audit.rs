//! 目标 7（审计）internal-api 切片：每动作一行只追加记录。
//!
//! 夹具经 add_tasks 公开写径产生；建卡写径自带一行 verb='add' 审计行，
//! 断言一律按记录 id 差集取增量行，不依赖绝对行号。

mod support;

use forge_task::audit::{AuditActor, AuditAppend, AuditRecord, TaskRecordRepo};
use forge_task::errors::TaskError;
use support::{FixedClock, add_fixture_task, appended_records, fixed_clock, open_task_db};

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

#[cfg(test)]
fn fixture<'a>(
    conn: &'a rusqlite::Connection,
    clock: &'a FixedClock,
) -> (String, Vec<AuditRecord>, TaskRecordRepo<'a>) {
    let task = add_fixture_task(conn, clock, "audit-spec", &[]);
    let repo = TaskRecordRepo::new(conn, clock);
    let before = repo.list_by_task(&task.task_id).expect("baseline records");
    (task.task_id, before, repo)
}

#[test]
fn append_writes_one_row_per_action() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("audit.db"));
    let clock = fixed_clock();
    let (task_id, before, repo) = fixture(&conn, &clock);

    repo.append(&sample(&task_id, "add", None, None))
        .expect("append add");
    repo.append(&sample(
        &task_id,
        "claimTask",
        Some("pending"),
        Some("in_progress"),
    ))
    .expect("append claim");

    let records = repo.list_by_task(&task_id).expect("list records");
    let fresh = appended_records(&before, &records);
    assert_eq!(fresh.len(), 2);
    let mut verbs: Vec<&str> = fresh.iter().map(|r| r.verb.as_str()).collect();
    verbs.sort_unstable();
    assert_eq!(verbs, ["add", "claimTask"]);
}

#[test]
fn append_carries_statuses_reason_actor_session_and_time() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("audit.db"));
    let clock = fixed_clock();
    let (task_id, before, repo) = fixture(&conn, &clock);

    repo.append(&AuditAppend {
        task_id: &task_id,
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

    let records = repo.list_by_task(&task_id).expect("list records");
    let fresh = appended_records(&before, &records);
    assert_eq!(fresh.len(), 1);
    let record = fresh[0];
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
    let clock = fixed_clock();
    let (task_id, before, repo) = fixture(&conn, &clock);

    repo.append(&AuditAppend {
        task_id: &task_id,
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

    let records = repo.list_by_task(&task_id).expect("list records");
    let fresh = appended_records(&before, &records);
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].payload_json.as_deref(), Some(r#"{"brief":"b"}"#));
    assert_eq!(fresh[0].dispatch_digest.as_deref(), Some("digest-1"));
    assert!(fresh[0].loop_sourced);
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
    let clock = fixed_clock();
    let (task_id, before, repo) = fixture(&conn, &clock);
    repo.append(&sample(&task_id, "add", None, None))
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

    let records = repo.list_by_task(&task_id).expect("list records");
    assert_eq!(records.len(), before.len() + 1, "原行未被篡改");
    let fresh = appended_records(&before, &records);
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].verb, "add", "原行未被篡改");
}

#[test]
fn list_by_task_orders_by_time_and_scopes_to_task() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("audit.db"));
    let clock = fixed_clock();
    let (first, first_before, repo) = fixture(&conn, &clock);
    let second = add_fixture_task(&conn, &clock, "audit-spec", &[]);
    let second_id = second.task_id.as_str();
    let second_before = repo.list_by_task(second_id).expect("baseline records");

    repo.append(&sample(&first, "add", None, None))
        .expect("append first");
    let later_clock = FixedClock(clock.0 + chrono::Duration::seconds(60));
    let repo_later = TaskRecordRepo::new(&conn, &later_clock);
    repo_later
        .append(&sample(second_id, "add", None, None))
        .expect("append other task");
    repo_later
        .append(&sample(
            &first,
            "claimTask",
            Some("pending"),
            Some("in_progress"),
        ))
        .expect("append second");

    let records = repo.list_by_task(&first).expect("list records");
    let fresh = appended_records(&first_before, &records);
    assert_eq!(fresh.len(), 2, "不串任务");
    assert_eq!(fresh[0].verb, "add");
    assert_eq!(fresh[1].verb, "claimTask");

    let other = repo.list_by_task(second_id).expect("list other records");
    let fresh_other = appended_records(&second_before, &other);
    assert_eq!(fresh_other.len(), 1, "不串任务");
    assert_eq!(fresh_other[0].verb, "add");
}

#[test]
fn actor_vocabulary_maps_to_check_constraint_values() {
    assert_eq!(AuditActor::PluginTool.as_str(), "plugin-tool");
    assert_eq!(AuditActor::Ui.as_str(), "ui");
    assert_eq!(AuditActor::Core.as_str(), "core");
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("audit.db"));
    let clock = fixed_clock();
    let (task_id, before, repo) = fixture(&conn, &clock);
    repo.append(&AuditAppend {
        actor: AuditActor::Core,
        ..sample(
            &task_id,
            "pauseTask",
            Some("in_progress"),
            Some("suspended"),
        )
    })
    .expect("append core actor");
    let records = repo.list_by_task(&task_id).expect("list records");
    let fresh = appended_records(&before, &records);
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].actor, "core");
}
