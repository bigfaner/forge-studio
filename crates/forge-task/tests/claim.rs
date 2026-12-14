//! 目标 4（领取决词）internal-api 切片：原子领取、前置守卫与并发。
//!
//! 夹具经 add_tasks 公开写径产生（依赖边同径写入），不手工插行；
//! 其余状态经工具面 / 程序面合法转移到达。并发验证用临时文件库与两个连接。

mod support;

use chrono::{DateTime, Utc};
use forge_task::claim::{ClaimInput, ReleaseClaimInput, claim, release_claim};
use forge_task::errors::TaskError;
use forge_task::machines::{TaskAction, TaskStatus};
use forge_task::transition::{TransitionInput, transition_programmatic, transition_via_tool};
use support::{add_fixture_task, fixed_clock, open_task_db, status_of};

const PROJECT_KEY: &str = "test-project";
const SLUG: &str = "claim-spec";

const DISPATCH_SESSION: &str = "dispatch-session-4.4";

fn input(local_id: &str) -> ClaimInput<'_> {
    ClaimInput {
        project_key: PROJECT_KEY,
        slug: SLUG,
        local_id: Some(local_id),
        session_id: DISPATCH_SESSION,
        predicate: None,
    }
}

fn blind() -> ClaimInput<'static> {
    ClaimInput {
        project_key: PROJECT_KEY,
        slug: SLUG,
        local_id: None,
        session_id: DISPATCH_SESSION,
        predicate: None,
    }
}

#[cfg(test)]
fn clock_at(rfc3339: &str) -> support::FixedClock {
    support::FixedClock(
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("fixed instant")
            .with_timezone(&Utc),
    )
}

const T1: &str = "2026-06-01T09:00:00.000Z";
const T2: &str = "2026-06-01T10:00:00.000Z";

#[cfg(test)]
fn add_with_priority(
    conn: &rusqlite::Connection,
    clock: &support::FixedClock,
    slug: &str,
    priority: Option<&str>,
    depends_on: &[&str],
) -> forge_task::add::AddTaskResult {
    forge_task::add::add_task(
        conn,
        clock,
        &forge_task::add::AddTaskInput {
            project_key: PROJECT_KEY,
            slug,
            title: "切片任务",
            brief: Some("切片简报"),
            acceptance_criteria_json: None,
            priority,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on,
            source_task: None,
            block_source: false,
        },
    )
    .expect("add fixture task")
}

#[expect(clippy::unnecessary_wraps, reason = "谓词签名固定为可返错形状")]
fn always_true(conn: &rusqlite::Connection) -> Result<bool, TaskError> {
    let _ = conn;
    Ok(true)
}

#[expect(clippy::unnecessary_wraps, reason = "谓词签名固定为可返错形状")]
fn always_false(conn: &rusqlite::Connection) -> Result<bool, TaskError> {
    let _ = conn;
    Ok(false)
}

#[cfg(test)]
fn tool(conn: &rusqlite::Connection, clock: &support::FixedClock, task_id: &str, to: TaskStatus) {
    transition_via_tool(
        conn,
        clock,
        &TransitionInput {
            project_key: PROJECT_KEY,
            task_id,
            to_status: to,
            reason: "切片流转",
        },
    )
    .expect("tool transition");
}

#[cfg(test)]
fn program(
    conn: &rusqlite::Connection,
    clock: &support::FixedClock,
    task_id: &str,
    to: TaskStatus,
    action: TaskAction,
) {
    transition_programmatic(
        conn,
        clock,
        &TransitionInput {
            project_key: PROJECT_KEY,
            task_id,
            to_status: to,
            reason: "切片流转",
        },
        action,
    )
    .expect("program transition");
}

#[test]
fn claim_re_reads_status_in_tx_and_conditionally_updates() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let first = add_fixture_task(&conn, &clock, SLUG, &[]);

    let outcome = claim(&mut conn, &clock, &input(&first.local_id)).expect("claim pending task");

    assert_eq!(outcome.task_id, first.task_id);
    assert_eq!(outcome.from_status, TaskStatus::Pending);
    assert_eq!(status_of(&conn, &first.task_id), "in_progress");

    let error = claim(&mut conn, &clock, &input(&first.local_id))
        .expect_err("second claim on in_progress row must be rejected");

    assert_eq!(error.code(), "ERR_INVALID_TRANSITION");
    assert_eq!(status_of(&conn, &first.task_id), "in_progress");
}

#[test]
fn claim_rejects_unmet_prerequisites_and_reports_the_list() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let prereq = add_fixture_task(&conn, &clock, SLUG, &[]);
    let dependent = add_fixture_task(&conn, &clock, SLUG, &[&prereq.local_id]);

    let error = claim(&mut conn, &clock, &input(&dependent.local_id))
        .expect_err("prerequisite still pending");

    assert_eq!(error.code(), "ERR_DEPENDENCIES_UNMET");
    let TaskError::DependenciesUnmet { task_id, unmet } = error else {
        panic!("expected DependenciesUnmet");
    };
    assert_eq!(task_id, dependent.task_id);
    assert_eq!(unmet.len(), 1);
    assert_eq!(unmet[0].slug, SLUG);
    assert_eq!(unmet[0].local_id, prereq.local_id);
    assert_eq!(unmet[0].task_status, "pending");

    assert_eq!(status_of(&conn, &dependent.task_id), "pending");
}

#[test]
fn claim_succeeds_when_all_prerequisites_reach_completed_or_skipped() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let a = add_fixture_task(&conn, &clock, SLUG, &[]);
    let b = add_fixture_task(&conn, &clock, SLUG, &[]);
    let c = add_fixture_task(&conn, &clock, SLUG, &[&a.local_id, &b.local_id]);

    claim(&mut conn, &clock, &input(&a.local_id)).expect("claim a");
    program(
        &conn,
        &clock,
        &a.task_id,
        TaskStatus::Completed,
        TaskAction::SubmitTask,
    );
    tool(&conn, &clock, &b.task_id, TaskStatus::Skipped);

    let outcome = claim(&mut conn, &clock, &input(&c.local_id)).expect("claim c");

    assert_eq!(outcome.from_status, TaskStatus::Pending);
    assert_eq!(status_of(&conn, &c.task_id), "in_progress");
}

#[test]
fn claim_accepts_blocked_and_interrupted_rows() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let blocked = add_fixture_task(&conn, &clock, SLUG, &[]);
    tool(&conn, &clock, &blocked.task_id, TaskStatus::Blocked);
    claim(&mut conn, &clock, &input(&blocked.local_id)).expect("claim blocked");
    assert_eq!(status_of(&conn, &blocked.task_id), "in_progress");
    tool(&conn, &clock, &blocked.task_id, TaskStatus::Interrupted);

    let interrupted = add_fixture_task(&conn, &clock, SLUG, &[]);
    claim(&mut conn, &clock, &input(&interrupted.local_id)).expect("claim pending");
    tool(&conn, &clock, &interrupted.task_id, TaskStatus::Interrupted);
    claim(&mut conn, &clock, &input(&interrupted.local_id)).expect("claim interrupted");

    assert_eq!(status_of(&conn, &interrupted.task_id), "in_progress");
}

#[test]
fn claim_rejects_when_the_precondition_predicate_returns_false() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add_fixture_task(&conn, &clock, SLUG, &[]);
    let mut input = input(&task.local_id);
    input.predicate = Some(&(always_false as fn(&rusqlite::Connection) -> Result<bool, TaskError>));

    let error = claim(&mut conn, &clock, &input).expect_err("false predicate must reject");

    assert_eq!(error.code(), "ERR_CLAIM_PREDICATE_REJECTED");
    assert_eq!(status_of(&conn, &task.task_id), "pending");
}

#[test]
fn claim_succeeds_when_the_precondition_predicate_returns_true() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add_fixture_task(&conn, &clock, SLUG, &[]);
    let mut input = input(&task.local_id);
    input.predicate = Some(&(always_true as fn(&rusqlite::Connection) -> Result<bool, TaskError>));

    let outcome = claim(&mut conn, &clock, &input).expect("true predicate admits the claim");

    assert_eq!(outcome.task_id, task.task_id);
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
}

#[test]
fn concurrent_claims_of_one_task_admit_exactly_one_winner() {
    let root = tempfile::tempdir().expect("tempdir");
    let db_path = root.path().join("t.db");
    let mut conn_a = open_task_db(&db_path);
    let mut conn_b = open_task_db(&db_path);
    let clock = fixed_clock();
    let target = add_fixture_task(&conn_a, &clock, SLUG, &[]);

    let results = std::thread::scope(|scope| {
        let first = scope.spawn(|| claim(&mut conn_a, &fixed_clock(), &input(&target.local_id)));
        let second = scope.spawn(|| claim(&mut conn_b, &fixed_clock(), &input(&target.local_id)));
        (
            first.join().expect("thread a"),
            second.join().expect("thread b"),
        )
    });

    let winners = [&results.0, &results.1]
        .into_iter()
        .filter(|result| result.is_ok())
        .count();
    assert_eq!(winners, 1, "exactly one concurrent claim may win");
    for result in [&results.0, &results.1] {
        if let Err(error) = result {
            assert_eq!(error.code(), "ERR_INVALID_TRANSITION");
        }
    }
    assert_eq!(status_of(&conn_a, &target.task_id), "in_progress");
    assert_eq!(status_of(&conn_b, &target.task_id), "in_progress");
}

#[test]
fn claim_rejects_unknown_task_without_writing() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();

    let error = claim(&mut conn, &clock, &input("99")).expect_err("unknown task");

    assert_eq!(error.code(), "ERR_TASK_NOT_FOUND");
}

#[test]
fn blind_claim_picks_the_earliest_interrupted_task() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let first = add_fixture_task(&conn, &clock, SLUG, &[]);
    let second = add_fixture_task(&conn, &clock, SLUG, &[]);
    claim(&mut conn, &clock, &input(&first.local_id)).expect("claim first");
    claim(&mut conn, &clock, &input(&second.local_id)).expect("claim second");
    tool(
        &conn,
        &clock_at(T1),
        &first.task_id,
        TaskStatus::Interrupted,
    );
    tool(
        &conn,
        &clock_at(T2),
        &second.task_id,
        TaskStatus::Interrupted,
    );

    let outcome = claim(&mut conn, &clock, &blind()).expect("claim earliest interrupted");

    assert_eq!(outcome.local_id, first.local_id);
    assert_eq!(status_of(&conn, &first.task_id), "in_progress");
}

#[test]
fn blind_claim_prefers_interrupted_over_the_ready_pool() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let pending = add_fixture_task(&conn, &clock, SLUG, &[]);
    let interrupted = add_fixture_task(&conn, &clock, SLUG, &[]);
    claim(&mut conn, &clock, &input(&interrupted.local_id)).expect("claim interrupted");
    tool(
        &conn,
        &clock_at(T1),
        &interrupted.task_id,
        TaskStatus::Interrupted,
    );

    let outcome = claim(&mut conn, &clock, &blind()).expect("claim interrupted first");

    assert_eq!(outcome.local_id, interrupted.local_id);
    assert_eq!(status_of(&conn, &pending.task_id), "pending");
}

#[test]
fn blind_claim_picks_the_ready_successor_of_the_latest_terminal_task() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let a = add_fixture_task(&conn, &clock, SLUG, &[]);
    let b = add_fixture_task(&conn, &clock, SLUG, &[]);
    let c = add_fixture_task(&conn, &clock, SLUG, &[&a.local_id]);
    let d = add_fixture_task(&conn, &clock, SLUG, &[&b.local_id]);

    claim(&mut conn, &clock, &input(&a.local_id)).expect("claim a");
    program(
        &conn,
        &clock_at(T1),
        &a.task_id,
        TaskStatus::Completed,
        TaskAction::SubmitTask,
    );
    claim(&mut conn, &clock, &input(&b.local_id)).expect("claim b");
    program(
        &conn,
        &clock_at(T2),
        &b.task_id,
        TaskStatus::Completed,
        TaskAction::SubmitTask,
    );

    let outcome = claim(&mut conn, &clock, &blind()).expect("claim successor of b");

    assert_eq!(outcome.local_id, d.local_id);
    assert_eq!(status_of(&conn, &c.task_id), "pending");
}

#[test]
fn blind_claim_ready_pool_orders_fix_first_priority_then_created() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let p1 = add_with_priority(&conn, &clock, SLUG, Some("P1"), &[]);
    let p2 = add_with_priority(&conn, &clock, SLUG, Some("P2"), &[]);
    let fix = forge_task::add::add_task(
        &conn,
        &clock,
        &forge_task::add::AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title: "商议修复卡",
            brief: Some("商议简报"),
            acceptance_criteria_json: None,
            priority: Some("P2"),
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: Some(&p1.local_id),
            block_source: false,
        },
    )
    .expect("add disc fix card");

    let outcome = claim(&mut conn, &clock, &blind()).expect("fix card first despite priority");
    assert_eq!(outcome.local_id, fix.local_id);

    let outcome = claim(&mut conn, &clock, &blind()).expect("P1 beats P2");
    assert_eq!(outcome.local_id, p1.local_id);

    let outcome = claim(&mut conn, &clock, &blind()).expect("P2 last by priority");
    assert_eq!(outcome.local_id, p2.local_id);
}

#[test]
fn blind_claim_reports_no_claimable_task_when_the_pool_is_empty() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add_fixture_task(&conn, &clock, SLUG, &[]);
    claim(&mut conn, &clock, &input(&task.local_id)).expect("claim the only task");

    let error = claim(&mut conn, &clock, &blind()).expect_err("no claimable task left");

    assert_eq!(error.code(), "ERR_NO_CLAIMABLE_TASK");
    assert_eq!(status_of(&conn, &task.task_id), "in_progress");
}

#[test]
fn claim_writes_the_claim_record_with_plugin_tool_actor_and_zero_loop_source() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add_fixture_task(&conn, &clock, SLUG, &[]);

    claim(&mut conn, &clock, &input(&task.local_id)).expect("claim pending task");

    let records = forge_task::audit::TaskRecordRepo::new(&conn, &clock)
        .list_by_task(&task.task_id)
        .expect("list claim records");
    let claim_records: Vec<_> = records
        .iter()
        .filter(|record| record.verb == "claim")
        .collect();
    assert_eq!(claim_records.len(), 1, "exactly one claim record per claim");
    let record = claim_records[0];
    assert_eq!(record.actor, "plugin-tool");
    assert!(!record.loop_sourced, "studio claim loop source is always 0");
    assert_eq!(record.session_id.as_deref(), Some(DISPATCH_SESSION));
    assert_eq!(record.from_status.as_deref(), Some("pending"));
    assert_eq!(record.to_status.as_deref(), Some("in_progress"));
}

#[test]
fn release_claim_returns_an_in_progress_row_to_pending() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add_fixture_task(&conn, &clock, SLUG, &[]);
    claim(&mut conn, &clock, &input(&task.local_id)).expect("claim pending task");

    let released = release_claim(
        &mut conn,
        &clock,
        &ReleaseClaimInput {
            project_key: PROJECT_KEY,
            task_id: &task.task_id,
            reason: "worker 未启动",
            session_id: DISPATCH_SESSION,
        },
    )
    .expect("release claimed task");

    assert!(released, "in_progress row must be releasable");
    assert_eq!(status_of(&conn, &task.task_id), "pending");

    let records = forge_task::audit::TaskRecordRepo::new(&conn, &clock)
        .list_by_task(&task.task_id)
        .expect("list release records");
    let release = records
        .iter()
        .find(|record| {
            record.verb == "transition" && record.to_status.as_deref() == Some("pending")
        })
        .expect("release must write a transition record");
    assert_eq!(release.from_status.as_deref(), Some("in_progress"));
    assert_eq!(release.session_id.as_deref(), Some(DISPATCH_SESSION));
}

#[test]
fn release_claim_is_a_noop_for_rows_no_longer_in_progress() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add_fixture_task(&conn, &clock, SLUG, &[]);
    claim(&mut conn, &clock, &input(&task.local_id)).expect("claim pending task");
    tool(&conn, &clock, &task.task_id, TaskStatus::Interrupted);
    let records_before = forge_task::audit::TaskRecordRepo::new(&conn, &clock)
        .list_by_task(&task.task_id)
        .expect("list records before release")
        .len();

    let released = release_claim(
        &mut conn,
        &clock,
        &ReleaseClaimInput {
            project_key: PROJECT_KEY,
            task_id: &task.task_id,
            reason: "worker 未启动",
            session_id: DISPATCH_SESSION,
        },
    )
    .expect("release is a no-op, not an error");

    assert!(!released, "only in_progress rows may be released");
    assert_eq!(status_of(&conn, &task.task_id), "interrupted");
    let records_after = forge_task::audit::TaskRecordRepo::new(&conn, &clock)
        .list_by_task(&task.task_id)
        .expect("list records after release");
    assert_eq!(
        records_after.len(),
        records_before,
        "no-op release must write zero records"
    );
}

#[test]
fn release_claim_rejects_unknown_task_without_writing() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();

    let error = release_claim(
        &mut conn,
        &clock,
        &ReleaseClaimInput {
            project_key: PROJECT_KEY,
            task_id: "missing-task",
            reason: "worker 未启动",
            session_id: DISPATCH_SESSION,
        },
    )
    .expect_err("unknown task");

    assert_eq!(error.code(), "ERR_TASK_NOT_FOUND");
}
