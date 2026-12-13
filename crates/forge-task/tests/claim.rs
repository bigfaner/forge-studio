//! 目标 4（领取决词）internal-api 切片：原子领取、前置守卫与并发。
//!
//! 夹具经 add_tasks 公开写径产生（依赖边同径写入），不手工插行；
//! 其余状态经工具面 / 程序面合法转移到达。并发验证用临时文件库与两个连接。

mod support;

use forge_task::claim::{ClaimInput, claim};
use forge_task::errors::TaskError;
use forge_task::machines::{TaskAction, TaskStatus};
use forge_task::transition::{TransitionInput, transition_programmatic, transition_via_tool};
use support::{add_fixture_task, fixed_clock, open_task_db, status_of};

const PROJECT_KEY: &str = "test-project";
const SLUG: &str = "claim-spec";

fn input(local_id: &str) -> ClaimInput<'_> {
    ClaimInput {
        project_key: PROJECT_KEY,
        slug: SLUG,
        local_id,
        predicate: None,
    }
}

fn always_true() -> bool {
    true
}

fn always_false() -> bool {
    false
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
    input.predicate = Some(&(always_false as fn() -> bool));

    let error = claim(&mut conn, &clock, &input).expect_err("false predicate must reject");

    assert_eq!(error.code(), "ERR_INVALID_TRANSITION");
    assert_eq!(status_of(&conn, &task.task_id), "pending");
}

#[test]
fn claim_succeeds_when_the_precondition_predicate_returns_true() {
    let root = tempfile::tempdir().expect("tempdir");
    let mut conn = open_task_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add_fixture_task(&conn, &clock, SLUG, &[]);
    let mut input = input(&task.local_id);
    input.predicate = Some(&(always_true as fn() -> bool));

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
