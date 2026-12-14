//! 目标 3（状态机）internal-api 切片：任务状态按程序面、工具面、人工面边表校验写入。
//!
//! 夹具经 add_tasks 公开写径产生（建卡自带一行 verb='add' 审计行），其余状态
//! 经程序面 / 工具面的合法转移到达，不手工改状态列；行数断言按基线差值取增量。

mod support;

use forge_task::add::AddTaskResult;
use forge_task::audit::{AuditActor, TaskRecordRepo};
use forge_task::errors::TaskError;
use forge_task::machines::{TaskAction, TaskStatus};
use forge_task::transition::{
    RequeueInput, TransitionInput, TransitionOutcome, revise_and_requeue, transition_human,
    transition_programmatic, transition_via_tool,
};
use support::{
    FixedClock, add_fixture_task, appended_records, brief_of, fixed_clock, open_task_db,
    record_count, status_of,
};

const PROJECT_KEY: &str = "test-project";
const SLUG: &str = "trans-spec";

fn fixture(conn: &rusqlite::Connection, clock: &FixedClock) -> AddTaskResult {
    add_fixture_task(conn, clock, SLUG, &[])
}

fn input<'a>(task_id: &'a str, to: TaskStatus, reason: &'a str) -> TransitionInput<'a> {
    TransitionInput {
        project_key: PROJECT_KEY,
        task_id,
        to_status: to,
        reason,
    }
}

#[cfg(test)]
fn tool(conn: &rusqlite::Connection, clock: &FixedClock, task_id: &str, to: TaskStatus) {
    transition_via_tool(conn, clock, &input(task_id, to, "人工纠偏")).expect("tool transition");
}

fn tool_with_reason(
    conn: &rusqlite::Connection,
    clock: &FixedClock,
    task_id: &str,
    to: TaskStatus,
    reason: &str,
) -> Result<TransitionOutcome, TaskError> {
    transition_via_tool(conn, clock, &input(task_id, to, reason))
}

#[cfg(test)]
fn reach_completed(conn: &rusqlite::Connection, clock: &FixedClock, task_id: &str) {
    transition_programmatic(
        conn,
        clock,
        &input(task_id, TaskStatus::InProgress, "领取"),
        TaskAction::ClaimTask,
    )
    .expect("claim to in_progress");
    transition_programmatic(
        conn,
        clock,
        &input(task_id, TaskStatus::Completed, "结算"),
        TaskAction::SubmitTask,
    )
    .expect("submit to completed");
}

#[test]
fn program_face_legal_edge_with_registered_action_writes() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();
    let repo = TaskRecordRepo::new(&conn, &clock);
    let before = repo.list_by_task(task_id).expect("baseline records");

    transition_programmatic(
        &conn,
        &clock,
        &input(task_id, TaskStatus::InProgress, "领取"),
        TaskAction::ClaimTask,
    )
    .expect("program transition");

    assert_eq!(status_of(&conn, task_id), "in_progress");
    let records = repo.list_by_task(task_id).expect("records");
    let fresh = appended_records(&before, &records);
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].verb, "transition");
    assert_eq!(fresh[0].from_status.as_deref(), Some("pending"));
    assert_eq!(fresh[0].to_status.as_deref(), Some("in_progress"));
    assert_eq!(fresh[0].actor, "core");
    assert_eq!(fresh[0].note.as_deref(), Some("领取"));
}

#[test]
fn program_face_illegal_edge_is_rejected_and_zero_written() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();
    let baseline = record_count(&conn, task_id);

    let error = transition_programmatic(
        &conn,
        &clock,
        &input(task_id, TaskStatus::Skipped, "跳过"),
        TaskAction::ClaimTask,
    )
    .expect_err("pending -> skipped has no program edge");

    assert_eq!(error.code(), "ERR_INVALID_TRANSITION");
    assert_eq!(status_of(&conn, task_id), "pending");
    assert_eq!(record_count(&conn, task_id), baseline);
}

#[test]
fn program_face_edge_without_registered_action_is_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();
    let baseline = record_count(&conn, task_id);

    let error = transition_programmatic(
        &conn,
        &clock,
        &input(task_id, TaskStatus::Blocked, "自动阻塞"),
        TaskAction::ClaimTask,
    )
    .expect_err("claimTask is not registered on pending -> blocked");

    assert_eq!(error.code(), "ERR_ACTION_NOT_ALLOWED");
    assert_eq!(status_of(&conn, task_id), "pending");
    assert_eq!(record_count(&conn, task_id), baseline);
}

#[test]
fn tool_face_legal_edge_writes_with_plugin_tool_actor() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();
    let repo = TaskRecordRepo::new(&conn, &clock);
    let before = repo.list_by_task(task_id).expect("baseline records");

    tool(&conn, &clock, task_id, TaskStatus::Blocked);

    assert_eq!(status_of(&conn, task_id), "blocked");
    let records = repo.list_by_task(task_id).expect("records");
    let fresh = appended_records(&before, &records);
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].actor, "plugin-tool");
    assert_eq!(fresh[0].note.as_deref(), Some("人工纠偏"));
}

#[test]
fn tool_face_human_only_direction_is_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();
    let baseline = record_count(&conn, task_id);

    let error = tool_with_reason(&conn, &clock, task_id, TaskStatus::InProgress, "人工纠偏")
        .expect_err("pending -> in_progress is not a tool edge");

    assert_eq!(error.code(), "ERR_INVALID_TRANSITION");
    assert_eq!(status_of(&conn, task_id), "pending");
    assert_eq!(record_count(&conn, task_id), baseline);
}

#[test]
fn tool_face_missing_reason_is_rejected_before_validation() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();
    let baseline = record_count(&conn, task_id);

    let error = tool_with_reason(&conn, &clock, task_id, TaskStatus::Blocked, "   ")
        .expect_err("blank reason");

    assert_eq!(error.code(), "ERR_REASON_REQUIRED");
    assert_eq!(status_of(&conn, task_id), "pending");
    assert_eq!(record_count(&conn, task_id), baseline);
}

#[test]
fn tool_face_rejects_unknown_task_without_writing() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();

    let error = tool_with_reason(&conn, &clock, "missing", TaskStatus::Blocked, "人工纠偏")
        .expect_err("unknown task");

    assert_eq!(error.code(), "ERR_TASK_NOT_FOUND");
    assert_eq!(record_count(&conn, "missing"), 0);
}

#[test]
fn human_face_allows_any_state_minus_self() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let first = fixture(&conn, &clock);
    let second = fixture(&conn, &clock);
    let first_id = first.task_id.as_str();
    let second_id = second.task_id.as_str();

    transition_human(
        &conn,
        &clock,
        &input(first_id, TaskStatus::InProgress, "人工放行"),
        AuditActor::Ui,
    )
    .expect("human face pending -> in_progress");

    reach_completed(&conn, &clock, second_id);
    transition_human(
        &conn,
        &clock,
        &input(second_id, TaskStatus::Pending, "人工重开"),
        AuditActor::Ui,
    )
    .expect("human face completed -> pending");

    assert_eq!(status_of(&conn, first_id), "in_progress");
    assert_eq!(status_of(&conn, second_id), "pending");
}

#[test]
fn human_face_rejects_self_transition() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();
    let baseline = record_count(&conn, task_id);

    let error = transition_human(
        &conn,
        &clock,
        &input(task_id, TaskStatus::Pending, "原地"),
        AuditActor::Ui,
    )
    .expect_err("human face excludes self");

    assert_eq!(error.code(), "ERR_INVALID_TRANSITION");
    assert_eq!(status_of(&conn, task_id), "pending");
    assert_eq!(record_count(&conn, task_id), baseline);
}

#[test]
fn program_face_rejects_missing_reason_on_every_face() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();
    let baseline = record_count(&conn, task_id);

    let program_error = transition_programmatic(
        &conn,
        &clock,
        &input(task_id, TaskStatus::InProgress, "  "),
        TaskAction::ClaimTask,
    )
    .expect_err("blank reason");
    assert_eq!(program_error.code(), "ERR_REASON_REQUIRED", "program face");

    let human_error = transition_human(
        &conn,
        &clock,
        &input(task_id, TaskStatus::InProgress, " "),
        AuditActor::Ui,
    )
    .expect_err("blank reason");
    assert_eq!(human_error.code(), "ERR_REASON_REQUIRED", "human face");

    assert_eq!(status_of(&conn, task_id), "pending");
    assert_eq!(record_count(&conn, task_id), baseline);
}

#[test]
fn program_face_completed_to_interrupted_keeps_both_repair_edges_legal() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let first = fixture(&conn, &clock);
    let second = fixture(&conn, &clock);
    let first_id = first.task_id.as_str();
    let second_id = second.task_id.as_str();
    let repo = TaskRecordRepo::new(&conn, &clock);
    let first_before = repo.list_by_task(first_id).expect("baseline records");
    let second_before = repo.list_by_task(second_id).expect("baseline records");
    reach_completed(&conn, &clock, first_id);
    reach_completed(&conn, &clock, second_id);

    for (task_id, action, baseline) in [
        (first_id, TaskAction::RejectLanding, &first_before),
        (second_id, TaskAction::ReviewTaskAc, &second_before),
    ] {
        transition_programmatic(
            &conn,
            &clock,
            &input(task_id, TaskStatus::Interrupted, "核验失败"),
            action,
        )
        .unwrap_or_else(|error| panic!("{action:?} transition must stay legal: {error}"));

        assert_eq!(status_of(&conn, task_id), "interrupted");
        let records = repo.list_by_task(task_id).expect("records");
        let fresh = appended_records(baseline, &records);
        assert_eq!(fresh.len(), 3);
        let repair_row = fresh
            .iter()
            .find(|row| row.to_status.as_deref() == Some("interrupted"))
            .expect("repair transition row");
        assert_eq!(repair_row.from_status.as_deref(), Some("completed"));
        assert_eq!(repair_row.note.as_deref(), Some("核验失败"));
    }
}

#[test]
fn program_face_unblock_moves_blocked_back_to_pending() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();
    let repo = TaskRecordRepo::new(&conn, &clock);
    let before = repo.list_by_task(task_id).expect("baseline records");
    tool(&conn, &clock, task_id, TaskStatus::Blocked);

    transition_programmatic(
        &conn,
        &clock,
        &input(task_id, TaskStatus::Pending, "解除阻塞"),
        TaskAction::UnblockTask,
    )
    .expect("unblock transition");

    assert_eq!(status_of(&conn, task_id), "pending");
    let records = repo.list_by_task(task_id).expect("records");
    let fresh = appended_records(&before, &records);
    assert_eq!(fresh.len(), 2);
    let unblock_row = fresh
        .iter()
        .find(|row| row.from_status.as_deref() == Some("blocked"))
        .expect("unblock transition row");
    assert_eq!(unblock_row.to_status.as_deref(), Some("pending"));
    assert_eq!(unblock_row.note.as_deref(), Some("解除阻塞"));
}

#[test]
fn status_update_and_audit_record_commit_and_rollback_together() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();
    let baseline = record_count(&conn, task_id);
    conn.execute(
        "CREATE TRIGGER test_abort_records BEFORE INSERT ON task_records
         BEGIN SELECT RAISE(ABORT, 'test: audit insert fails'); END",
        [],
    )
    .expect("install fault-injection trigger");

    let error = transition_programmatic(
        &conn,
        &clock,
        &input(task_id, TaskStatus::InProgress, "领取"),
        TaskAction::ClaimTask,
    )
    .expect_err("audit insert aborted");

    assert_eq!(error.code(), "ERR_DB_ERROR");
    assert_eq!(status_of(&conn, task_id), "pending");
    assert_eq!(record_count(&conn, task_id), baseline);

    conn.execute("DROP TRIGGER test_abort_records", [])
        .expect("remove fault-injection trigger");
    transition_programmatic(
        &conn,
        &clock,
        &input(task_id, TaskStatus::InProgress, "领取"),
        TaskAction::ClaimTask,
    )
    .expect("transition after trigger removal");
    assert_eq!(status_of(&conn, task_id), "in_progress");
    assert_eq!(record_count(&conn, task_id), baseline + 1);
}

fn requeue_input<'a>(task_id: &'a str, brief: &'a str, reason: &'a str) -> RequeueInput<'a> {
    RequeueInput {
        project_key: PROJECT_KEY,
        task_id,
        brief,
        reason,
    }
}

#[test]
fn requeue_moves_in_progress_back_to_pending_with_revised_brief() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();
    let repo = TaskRecordRepo::new(&conn, &clock);
    let before = repo.list_by_task(task_id).expect("baseline records");
    transition_programmatic(
        &conn,
        &clock,
        &input(task_id, TaskStatus::InProgress, "领取"),
        TaskAction::ClaimTask,
    )
    .expect("claim");

    let no_occupancy = |conn: &rusqlite::Connection| -> Result<bool, TaskError> {
        let _ = conn;
        Ok(false)
    };
    revise_and_requeue(
        &conn,
        &clock,
        &requeue_input(task_id, "修订后的简报", "worker 死了，纠偏重排"),
        &no_occupancy,
    )
    .expect("requeue in_progress");

    assert_eq!(status_of(&conn, task_id), "pending");
    assert_eq!(brief_of(&conn, task_id).as_deref(), Some("修订后的简报"));
    let records = repo.list_by_task(task_id).expect("records");
    let fresh = appended_records(&before, &records);
    assert_eq!(fresh.len(), 2);
    let requeue_row = fresh
        .iter()
        .find(|row| row.to_status.as_deref() == Some("pending"))
        .expect("requeue transition row");
    assert_eq!(requeue_row.verb, "transition");
    assert_eq!(requeue_row.from_status.as_deref(), Some("in_progress"));
    assert_eq!(requeue_row.to_status.as_deref(), Some("pending"));
    assert_eq!(requeue_row.note.as_deref(), Some("worker 死了，纠偏重排"));
    assert_eq!(requeue_row.actor, "plugin-tool");
}

#[test]
fn requeue_moves_interrupted_back_to_pending_with_revised_brief() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();
    let repo = TaskRecordRepo::new(&conn, &clock);
    let before = repo.list_by_task(task_id).expect("baseline records");
    transition_programmatic(
        &conn,
        &clock,
        &input(task_id, TaskStatus::InProgress, "领取"),
        TaskAction::ClaimTask,
    )
    .expect("claim");
    tool(&conn, &clock, task_id, TaskStatus::Interrupted);

    let no_occupancy = |_conn: &rusqlite::Connection| Ok(false);
    revise_and_requeue(
        &conn,
        &clock,
        &requeue_input(task_id, "重排简报", "中断纠偏"),
        &no_occupancy,
    )
    .expect("requeue interrupted");

    assert_eq!(status_of(&conn, task_id), "pending");
    assert_eq!(brief_of(&conn, task_id).as_deref(), Some("重排简报"));
    let records = repo.list_by_task(task_id).expect("records");
    let fresh = appended_records(&before, &records);
    assert_eq!(fresh.len(), 3);
    let requeue_row = fresh
        .iter()
        .find(|row| row.from_status.as_deref() == Some("interrupted"))
        .expect("requeue transition row");
    assert_eq!(requeue_row.to_status.as_deref(), Some("pending"));
    assert_eq!(requeue_row.actor, "plugin-tool");
}

#[test]
fn requeue_is_rejected_while_in_flight_and_state_is_unchanged() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();
    transition_programmatic(
        &conn,
        &clock,
        &input(task_id, TaskStatus::InProgress, "领取"),
        TaskAction::ClaimTask,
    )
    .expect("claim");
    let baseline = record_count(&conn, task_id);

    let in_flight = |_conn: &rusqlite::Connection| Ok(true);
    let error = revise_and_requeue(
        &conn,
        &clock,
        &requeue_input(task_id, "新简报", "纠偏"),
        &in_flight,
    )
    .expect_err("task has an in-flight worker");

    assert_eq!(error.code(), "ERR_TASK_IN_FLIGHT");
    assert_eq!(status_of(&conn, task_id), "in_progress");
    assert_eq!(brief_of(&conn, task_id).as_deref(), Some("切片简报"));
    assert_eq!(record_count(&conn, task_id), baseline);
}

#[test]
fn requeue_rejects_non_requeueable_status_without_writing() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let first = fixture(&conn, &clock);
    let second = fixture(&conn, &clock);
    let first_id = first.task_id.as_str();
    let second_id = second.task_id.as_str();

    let no_occupancy = |_conn: &rusqlite::Connection| Ok(false);
    let error = revise_and_requeue(
        &conn,
        &clock,
        &requeue_input(first_id, "新简报", "纠偏"),
        &no_occupancy,
    )
    .expect_err("pending is not requeueable");

    assert_eq!(error.code(), "ERR_TASK_LOCKED");
    assert_eq!(status_of(&conn, first_id), "pending");
    assert_eq!(brief_of(&conn, first_id).as_deref(), Some("切片简报"));

    reach_completed(&conn, &clock, second_id);
    let baseline = record_count(&conn, second_id);
    let error = revise_and_requeue(
        &conn,
        &clock,
        &requeue_input(second_id, "新简报", "纠偏"),
        &no_occupancy,
    )
    .expect_err("completed is not requeueable");

    assert_eq!(error.code(), "ERR_TASK_LOCKED");
    assert_eq!(status_of(&conn, second_id), "completed");
    assert_eq!(record_count(&conn, second_id), baseline);
}

#[test]
fn requeue_rejects_blank_reason_and_unknown_task_without_writing() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();
    let baseline = record_count(&conn, task_id);

    let no_occupancy = |_conn: &rusqlite::Connection| Ok(false);
    let error = revise_and_requeue(
        &conn,
        &clock,
        &requeue_input(task_id, "新简报", "   "),
        &no_occupancy,
    )
    .expect_err("blank reason");
    assert_eq!(error.code(), "ERR_REASON_REQUIRED");

    let error = revise_and_requeue(
        &conn,
        &clock,
        &requeue_input("missing", "新简报", "纠偏"),
        &no_occupancy,
    )
    .expect_err("unknown task");
    assert_eq!(error.code(), "ERR_TASK_NOT_FOUND");

    assert_eq!(status_of(&conn, task_id), "pending");
    assert_eq!(record_count(&conn, task_id), baseline);
}

/// WAL 下 deferred 写事务先建快照后升级写锁：并发写者在快照建立后提交，
/// 升级即撞 BUSY_SNAPSHOT（busy_timeout 救不了）。写事务必须在 BEGIN 处取写锁。
/// 事件同步：阻塞方先持写锁，worker 卡上 BEGIN 时经 busy_handler 发信号，阻塞方
/// 收到后再提交；deferred 升级竞争不回调 busy_handler（SQLite 升级路径不重试），
/// 故 deferred 实现下 worker 先行报错收场，测试必红，无固定 sleep。
#[test]
fn transition_write_tx_takes_the_write_lock_at_begin() {
    enum WorkerSignal {
        BlockedOnLock,
        Finished,
    }

    let root = tempfile::tempdir().expect("tempdir");
    let db_path = root.path().join("t.db");
    let conn = open_task_db(&db_path);
    let mut conn_b = open_task_db(&db_path);
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();

    let blocker = conn_b
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .expect("begin immediate blocker tx");
    blocker
        .execute(
            "UPDATE task_tasks SET brief = brief WHERE id = ?1",
            rusqlite::params![task_id],
        )
        .expect("blocker holds the write lock");

    let (signal_tx, signal_rx) = std::sync::mpsc::channel::<WorkerSignal>();
    let mut conn = conn;
    conn.busy_handler(Some({
        let signal_tx = signal_tx.clone();
        move |attempts| {
            if attempts == 0 {
                let _ = signal_tx.send(WorkerSignal::BlockedOnLock);
            }
            attempts < 1_000
        }
    }))
    .expect("install busy handler");

    let (result, conn) = std::thread::scope(|scope| {
        let worker = scope.spawn(move || {
            let result = transition_programmatic(
                &conn,
                &clock,
                &input(task_id, TaskStatus::InProgress, "并发领取"),
                TaskAction::ClaimTask,
            );
            let _ = signal_tx.send(WorkerSignal::Finished);
            (result, conn)
        });
        match signal_rx.recv().expect("worker signal") {
            WorkerSignal::BlockedOnLock => blocker
                .commit()
                .expect("blocker commits while worker waits on the write lock"),
            WorkerSignal::Finished => blocker.commit().expect("release blocker tx"),
        }
        worker.join().expect("worker thread")
    });

    result.expect("transition must succeed after a concurrent commit, not fail with BUSY_SNAPSHOT");
    assert_eq!(status_of(&conn, task_id), "in_progress");
}

#[test]
fn program_face_rejects_terminal_source() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();
    reach_completed(&conn, &clock, task_id);

    let error = transition_programmatic(
        &conn,
        &clock,
        &input(task_id, TaskStatus::InProgress, "重领"),
        TaskAction::ClaimTask,
    )
    .expect_err("completed is terminal on the program face");

    assert_eq!(error.code(), "ERR_INVALID_TRANSITION");
    assert_eq!(status_of(&conn, task_id), "completed");
}

#[test]
fn tool_transition_returns_the_from_status_that_landed_in_the_db() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();

    let outcome = transition_via_tool(&conn, &clock, &input(task_id, TaskStatus::Blocked, "纠偏"))
        .expect("tool transition");

    assert_eq!(outcome.from_status, TaskStatus::Pending);
    assert_eq!(status_of(&conn, task_id), "blocked");
}

#[test]
fn requeue_returns_the_from_status_that_landed_in_the_db() {
    let root = tempfile::tempdir().expect("tempdir");
    let conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = fixture(&conn, &clock);
    let task_id = task.task_id.as_str();
    transition_programmatic(
        &conn,
        &clock,
        &input(task_id, TaskStatus::InProgress, "领取"),
        TaskAction::ClaimTask,
    )
    .expect("claim");

    let no_occupancy = |_conn: &rusqlite::Connection| Ok(false);
    let outcome = revise_and_requeue(
        &conn,
        &clock,
        &requeue_input(task_id, "重排简报", "纠偏重排"),
        &no_occupancy,
    )
    .expect("requeue");

    assert_eq!(outcome.from_status, TaskStatus::InProgress);
    assert_eq!(status_of(&conn, task_id), "pending");
}
