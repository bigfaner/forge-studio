//! 目标 2（调度状态、会话绑定与运行状态）internal-api 切片：首次绑定、拒绝零写、
//! 解绑重连（裁决 53）、`stop_task_loop`、运行状态推导与同会话多容器切换。
//!
//! 夹具经 forge-task 公开写径与 claim_step / stop_task_loop 公开写径产生；
//! 待裁决事件经 `escalation.opened` 公开追加径种入（与生产写径同形）。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]
#![expect(clippy::panic, reason = "集成测试断言失败以 panic 表达")]

mod support;

use chrono::{DateTime, Utc};
use forge_dispatch::claim::{ClaimReceipt, ClaimStepInput, claim_step};
use forge_dispatch::events::{DispatchAppend, EventLog, EventType, Stream};
use forge_dispatch::runs::{RunStatus, SessionBinding, active_binding, fold, stop_task_loop};
use forge_dispatch::schedule::ScheduleLog;
use forge_task::add::AddTaskInput;
use forge_task::machines::{TaskAction, TaskStatus};
use forge_task::transition::{TransitionInput, transition_programmatic, transition_via_tool};
use rusqlite::params;
use support::{PROJECT_KEY, fixed_clock, open_forge_db};

const SLUG_A: &str = "bind-spec-a";
const SLUG_B: &str = "bind-spec-b";
const S1: &str = "claude-code:session-a";
const S2: &str = "agy:session-b";

const T1: &str = "2026-06-01T10:00:00.000Z";
const T2: &str = "2026-06-01T11:00:00.000Z";

fn clock_at(rfc3339: &str) -> support::FixedClock {
    support::FixedClock(
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("fixed instant")
            .with_timezone(&Utc),
    )
}

fn lock(shared: &forge_db::SharedConn) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
    shared.lock().expect("conn lock")
}

fn add(
    shared: &forge_db::SharedConn,
    clock: &support::FixedClock,
    slug: &str,
) -> forge_task::add::AddTaskResult {
    forge_task::add::add_task(
        &lock(shared),
        clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug,
            title: "绑定切片任务",
            brief: Some("绑定切片简报"),
            acceptance_criteria_json: None,
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: None,
            block_source: false,
        },
    )
    .expect("add fixture task")
}

fn step_in(
    shared: &forge_db::SharedConn,
    clock: &support::FixedClock,
    slug: &str,
    session_id: &str,
) -> Result<ClaimReceipt, forge_dispatch::errors::DispatchError> {
    let mut guard = lock(shared);
    claim_step(
        &mut guard,
        clock,
        &ClaimStepInput {
            project_key: PROJECT_KEY,
            slug,
            session_id,
            worktree: None,
        },
    )
}

fn expect_claimed(receipt: ClaimReceipt) -> forge_dispatch::claim::ClaimedReceipt {
    let ClaimReceipt::Claimed(claimed) = receipt else {
        panic!("expected Claimed, got {receipt:?}");
    };
    claimed
}

fn tool(shared: &forge_db::SharedConn, clock: &support::FixedClock, task_id: &str, to: TaskStatus) {
    transition_via_tool(
        &lock(shared),
        clock,
        &TransitionInput {
            project_key: PROJECT_KEY,
            task_id,
            to_status: to,
            reason: "绑定切片流转",
        },
    )
    .expect("tool transition");
}

fn program(shared: &forge_db::SharedConn, clock: &support::FixedClock, task_id: &str) {
    transition_programmatic(
        &lock(shared),
        clock,
        &TransitionInput {
            project_key: PROJECT_KEY,
            task_id,
            to_status: TaskStatus::Completed,
            reason: "绑定切片结算",
        },
        TaskAction::SubmitTask,
    )
    .expect("program transition");
}

fn kernel_claim_as(
    shared: &forge_db::SharedConn,
    clock: &support::FixedClock,
    slug: &str,
    local_id: &str,
    session_id: &str,
) {
    let mut guard = lock(shared);
    forge_task::claim::claim(
        &mut guard,
        clock,
        &forge_task::claim::ClaimInput {
            project_key: PROJECT_KEY,
            slug,
            local_id: Some(local_id),
            session_id,
            predicate: None,
        },
    )
    .expect("kernel claim");
}

fn run_events(
    shared: &forge_db::SharedConn,
    slug: &str,
) -> Vec<forge_dispatch::events::DispatchEvent> {
    EventLog::new(&lock(shared), &fixed_clock())
        .list_by_scope(PROJECT_KEY, Stream::Run, Some(slug))
        .expect("run stream")
}

fn append_escalation_opened(shared: &forge_db::SharedConn, task_id: &str, local_id: &str) {
    EventLog::new(&lock(shared), &fixed_clock())
        .append(&DispatchAppend {
            project_key: PROJECT_KEY.to_owned(),
            slug: Some(SLUG_A.to_owned()),
            event_type: EventType::EscalationOpened,
            entity_id: Some(format!("escalated:{task_id}")),
            session_id: None,
            payload: serde_json::json!({
                "kind": "escalated",
                "task_id": task_id,
                "local_id": local_id,
                "detail": "绑定切片待裁决"
            }),
        })
        .expect("append escalation.opened");
}

fn create_chain(shared: &forge_db::SharedConn, slugs: &[&str]) {
    let guard = lock(shared);
    ScheduleLog::new(&guard, &fixed_clock())
        .create_chain(
            PROJECT_KEY,
            &slugs
                .iter()
                .map(|slug| (*slug).to_owned())
                .collect::<Vec<_>>(),
        )
        .expect("create chain");
}

fn status_of(shared: &forge_db::SharedConn, task_id: &str) -> String {
    lock(shared)
        .query_row(
            "SELECT task_status FROM task_tasks WHERE project_key = ?1 AND id = ?2",
            params![PROJECT_KEY, task_id],
            |row| row.get::<_, String>(0),
        )
        .expect("task status")
}

fn run_status_of(shared: &forge_db::SharedConn, slug: &str) -> RunStatus {
    forge_dispatch::runs::run_status(&lock(shared), &fixed_clock(), PROJECT_KEY, slug)
        .expect("run status")
}

fn bind_of(shared: &forge_db::SharedConn, session_id: &str) -> Option<SessionBinding> {
    active_binding(&lock(shared), &fixed_clock(), session_id).expect("active binding")
}

fn expect_not_bound(result: Result<SessionBinding, forge_dispatch::errors::DispatchError>) {
    match result {
        Err(forge_dispatch::errors::DispatchError::NotBound) => {}
        other => panic!("expected NotBound, got {other:?}"),
    }
}

#[test]
fn rejections_and_foreign_concurrency_leave_the_run_stream_untouched() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let foreign = add(&shared, &clock, SLUG_A);
    let blocked = add(&shared, &clock_at(T1), SLUG_A);
    tool(
        &shared,
        &clock_at(T1),
        &blocked.task_id,
        TaskStatus::Blocked,
    );

    append_escalation_opened(&shared, &blocked.task_id, &blocked.local_id);
    assert!(matches!(
        step_in(&shared, &clock_at(T2), SLUG_A, S1).expect("awaiting human"),
        ClaimReceipt::AwaitingHuman { .. }
    ));
    assert!(run_events(&shared, SLUG_A).is_empty(), "待裁决不建绑定");

    tool(
        &shared,
        &clock_at(T2),
        &blocked.task_id,
        TaskStatus::Pending,
    );
    create_chain(&shared, &["other-spec", SLUG_A]);
    assert!(matches!(
        step_in(&shared, &clock_at(T2), SLUG_A, S1).expect("schedule blocked"),
        ClaimReceipt::ScheduleBlocked(_)
    ));
    assert!(run_events(&shared, SLUG_A).is_empty(), "编排门拒不建绑定");

    {
        let guard = lock(&shared);
        ScheduleLog::new(&guard, &clock_at(T2))
            .stop_chain(PROJECT_KEY, None, "unblock", false)
            .expect("stop chain");
    }
    create_chain(&shared, &[SLUG_A]);
    kernel_claim_as(&shared, &clock_at(T2), SLUG_A, &foreign.local_id, S2);
    assert!(matches!(
        step_in(&shared, &clock_at(T2), SLUG_A, S1).expect("foreign concurrency"),
        ClaimReceipt::ConcurrencyLimitReached { .. }
    ));
    assert!(
        run_events(&shared, SLUG_A).is_empty(),
        "他人占满名额不建绑定"
    );

    program(&shared, &clock_at(T2), &foreign.task_id);
    let claimed =
        expect_claimed(step_in(&shared, &clock_at(T2), SLUG_A, S1).expect("successful entry"));
    assert_eq!(claimed.task_id, blocked.task_id);
    let runs = run_events(&shared, SLUG_A);
    assert_eq!(runs.len(), 1, "成功进入调度才写 run.opened");
    assert_eq!(runs[0].event_type, EventType::RunOpened);
    assert_eq!(runs[0].session_id.as_deref(), Some(S1));
    assert_eq!(
        fold(&runs).driver.as_deref(),
        Some(S1),
        "活跃驱动绑定为首个成功进入的会话"
    );
}

#[test]
fn stop_task_loop_detaches_only_the_session_and_the_next_claim_rebinds() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let first = add(&shared, &clock, SLUG_A);
    let second = add(&shared, &clock_at(T1), SLUG_A);

    expect_claimed(step_in(&shared, &clock, SLUG_A, S1).expect("claim"));
    assert_eq!(run_events(&shared, SLUG_A).len(), 1);

    let binding = stop_task_loop(&lock(&shared), &clock, S1).expect("detach");
    assert_eq!(binding.slug, SLUG_A);
    let runs = run_events(&shared, SLUG_A);
    assert_eq!(runs.len(), 2, "run.opened 加 run.driver_detached");
    assert_eq!(runs[1].event_type, EventType::RunDriverDetached);
    let payload: serde_json::Value = serde_json::from_str(&runs[1].payload_json).expect("payload");
    assert_eq!(payload["agent"], "claude-code");
    assert_eq!(payload["reason"], "stop_task_loop");
    let state = fold(&runs);
    assert_eq!(
        state.run_id.as_deref(),
        Some(binding.run_id.as_str()),
        "运行不结束"
    );
    assert_eq!(state.driver, None, "只解除本会话绑定");
    assert_eq!(
        status_of(&shared, &first.task_id),
        "in_progress",
        "任务不动"
    );

    expect_not_bound(stop_task_loop(&lock(&shared), &clock, S1));
    expect_not_bound(stop_task_loop(&lock(&shared), &clock, S2));
    assert_eq!(run_events(&shared, SLUG_A).len(), 2, "无绑定时零写入");

    program(&shared, &clock_at(T1), &first.task_id);
    let claimed = expect_claimed(step_in(&shared, &clock_at(T1), SLUG_A, S1).expect("rebind"));
    assert_eq!(claimed.task_id, second.task_id);
    let runs = run_events(&shared, SLUG_A);
    assert_eq!(runs.len(), 3, "下一次领取写 run.driver_attached 重绑");
    assert_eq!(runs[2].event_type, EventType::RunDriverAttached);
    assert_eq!(runs[2].session_id.as_deref(), Some(S1));
    assert_eq!(fold(&runs).driver.as_deref(), Some(S1));
}

#[test]
fn a_detached_owner_rebinds_on_concurrency_limit_while_a_foreign_caller_does_not() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    add(&shared, &clock, SLUG_A);

    expect_claimed(step_in(&shared, &clock, SLUG_A, S1).expect("claim"));
    stop_task_loop(&lock(&shared), &clock, S1).expect("detach");

    assert!(matches!(
        step_in(&shared, &clock, SLUG_A, S2).expect("foreign caller"),
        ClaimReceipt::ConcurrencyLimitReached { .. }
    ));
    assert_eq!(
        run_events(&shared, SLUG_A).len(),
        2,
        "非原会话命中并发上限不重绑"
    );
    assert_eq!(fold(&run_events(&shared, SLUG_A)).driver, None);

    assert!(matches!(
        step_in(&shared, &clock, SLUG_A, S1).expect("owner caller"),
        ClaimReceipt::ConcurrencyLimitReached { .. }
    ));
    let runs = run_events(&shared, SLUG_A);
    assert_eq!(runs.len(), 3, "原会话命中自己未启动的尝试允许重绑");
    assert_eq!(runs[2].event_type, EventType::RunDriverAttached);
    assert_eq!(runs[2].session_id.as_deref(), Some(S1));
    assert_eq!(fold(&runs).driver.as_deref(), Some(S1));
}

#[test]
fn triage_in_progress_on_a_detached_container_rebinds_any_caller() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add(&shared, &clock, SLUG_A);
    tool(&shared, &clock, &task.task_id, TaskStatus::Blocked);

    assert!(matches!(
        step_in(&shared, &clock, SLUG_A, S1).expect("triage required"),
        ClaimReceipt::TriageRequired(_)
    ));
    assert_eq!(run_events(&shared, SLUG_A).len(), 1);

    assert!(matches!(
        step_in(&shared, &clock, SLUG_A, S2).expect("while still bound"),
        ClaimReceipt::TriageInProgress { .. }
    ));
    assert_eq!(
        run_events(&shared, SLUG_A).len(),
        1,
        "他会话活跃驱动下的处置待提交不窃取绑定"
    );
    assert_eq!(
        fold(&run_events(&shared, SLUG_A)).driver.as_deref(),
        Some(S1)
    );

    stop_task_loop(&lock(&shared), &clock, S1).expect("detach");
    assert!(matches!(
        step_in(&shared, &clock, SLUG_A, S2).expect("after detach"),
        ClaimReceipt::TriageInProgress { .. }
    ));
    let runs = run_events(&shared, SLUG_A);
    assert_eq!(runs.len(), 3, "已解绑容器命中处置待提交允许任意会话重绑");
    assert_eq!(runs[2].event_type, EventType::RunDriverAttached);
    assert_eq!(runs[2].session_id.as_deref(), Some(S2));
    assert_eq!(fold(&runs).driver.as_deref(), Some(S2));
}

#[test]
fn run_status_derives_running_awaiting_human_ended_and_reopen() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add(&shared, &clock, SLUG_A);
    add(&shared, &clock_at(T1), SLUG_B);

    assert_eq!(run_status_of(&shared, SLUG_B), RunStatus::NeverOpened);

    expect_claimed(step_in(&shared, &clock, SLUG_A, S1).expect("claim"));
    assert_eq!(run_status_of(&shared, SLUG_A), RunStatus::Running);

    let blocked = add(&shared, &clock_at(T1), SLUG_A);
    tool(
        &shared,
        &clock_at(T1),
        &blocked.task_id,
        TaskStatus::Blocked,
    );
    append_escalation_opened(&shared, &blocked.task_id, &blocked.local_id);
    assert_eq!(run_status_of(&shared, SLUG_A), RunStatus::AwaitingHuman);

    tool(
        &shared,
        &clock_at(T1),
        &blocked.task_id,
        TaskStatus::Pending,
    );
    assert_eq!(
        run_status_of(&shared, SLUG_A),
        RunStatus::Running,
        "任务转离受阻态解除待裁决"
    );

    kernel_claim_as(&shared, &clock_at(T1), SLUG_A, &blocked.local_id, S1);
    program(&shared, &clock_at(T1), &blocked.task_id);
    program(&shared, &clock_at(T1), &task.task_id);
    assert!(matches!(
        step_in(&shared, &clock_at(T1), SLUG_A, S1).expect("drain"),
        ClaimReceipt::NoClaimableTasks { .. }
    ));
    assert_eq!(
        run_status_of(&shared, SLUG_A),
        RunStatus::Ended,
        "有 run.ended 且其后无新开启即已结束"
    );

    let fix = forge_task::add::add_task(
        &lock(&shared),
        &clock_at(T1),
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG_A,
            title: "修复卡",
            brief: Some("修复简报"),
            acceptance_criteria_json: None,
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: Some(&task.local_id),
            block_source: false,
        },
    )
    .expect("add fix card");
    let claimed = expect_claimed(step_in(&shared, &clock_at(T1), SLUG_A, S1).expect("reopen"));
    assert_eq!(claimed.task_id, fix.task_id);
    assert_eq!(
        run_status_of(&shared, SLUG_A),
        RunStatus::Running,
        "重开后推导为运行中"
    );
}

#[test]
fn the_session_active_binding_moves_to_the_latest_container() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let a1 = add(&shared, &clock, SLUG_A);
    add(&shared, &clock_at(T1), SLUG_A);
    add(&shared, &clock_at(T1), SLUG_B);

    expect_claimed(step_in(&shared, &clock, SLUG_A, S1).expect("claim a"));
    let binding = bind_of(&shared, S1).expect("bound to a");
    assert_eq!(binding.slug, SLUG_A);

    expect_claimed(step_in(&shared, &clock_at(T1), SLUG_B, S1).expect("claim b"));
    let binding = bind_of(&shared, S1).expect("bound to b");
    assert_eq!(binding.slug, SLUG_B, "活跃绑定切到最新容器");

    program(&shared, &clock_at(T1), &a1.task_id);
    expect_claimed(step_in(&shared, &clock_at(T1), SLUG_A, S2).expect("session b takes over a"));
    let a_runs = run_events(&shared, SLUG_A);
    assert_eq!(a_runs.len(), 2, "驱动切换只追加旧事件不删");
    assert_eq!(a_runs[1].event_type, EventType::RunDriverAttached);
    assert_eq!(a_runs[1].session_id.as_deref(), Some(S2));
    assert_eq!(fold(&a_runs).driver.as_deref(), Some(S2));
    let takeover = bind_of(&shared, S2).expect("session b bound to a");
    assert_eq!(takeover.slug, SLUG_A);
    let still = bind_of(&shared, S1).expect("session a still bound to b");
    assert_eq!(still.slug, SLUG_B);

    let detached = stop_task_loop(&lock(&shared), &clock_at(T1), S1).expect("detach b");
    assert_eq!(detached.slug, SLUG_B);
    assert!(bind_of(&shared, S1).is_none(), "解绑后本会话无活跃绑定");
    assert_eq!(
        fold(&run_events(&shared, SLUG_B)).driver,
        None,
        "只解除本会话绑定，运行不动"
    );
}
