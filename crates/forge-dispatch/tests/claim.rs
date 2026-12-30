//! 目标 1（步进领取）internal-api 切片：claim_step 领取主路径、并发上限与领取记录。
//!
//! 夹具经 forge-task 公开写径产生（add → claim → transition），其余状态经工具面 /
//! 程序面合法转移到达；并发验证用临时文件库双连接。固定时钟下同毫秒创建的任务按随机
//! id 决胜，凡断言具体选中哪张卡时错开创建时间或回读回执。

mod support;

use chrono::{DateTime, Utc};
use forge_dispatch::claim::{BusyTask, ClaimReceipt, ClaimStepInput, claim_step};
use forge_dispatch::events::{DispatchAppend, EventLog, EventType, ProgressScenario, Stream};
use forge_dispatch::schedule::ScheduleLog;
use forge_task::add::AddTaskInput;
use forge_task::checkpoints::{CheckpointMark, list_checkpoints};
use forge_task::machines::{TaskAction, TaskStatus};
use forge_task::submit::{BlockedInfo, SubmitInput, SubmitResult, submit};
use forge_task::transition::{TransitionInput, transition_programmatic, transition_via_tool};
use rusqlite::params;
use support::{FixedClock, PROJECT_KEY, fixed_clock, open_forge_db};

const SLUG: &str = "claim-step-spec";
const SESSION: &str = "claude-code:session-04";

const T1: &str = "2026-06-01T09:00:00.000Z";
const T2: &str = "2026-06-01T10:00:00.000Z";
const T3: &str = "2026-06-01T11:00:00.000Z";
const T4: &str = "2026-06-01T12:00:00.000Z";

#[cfg(test)]
fn clock_at(rfc3339: &str) -> FixedClock {
    FixedClock(
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("fixed instant")
            .with_timezone(&Utc),
    )
}

#[cfg(test)]
fn lock(shared: &forge_db::SharedConn) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
    shared.lock().expect("conn lock")
}

#[cfg(test)]
fn add(
    conn: &rusqlite::Connection,
    clock: &FixedClock,
    depends_on: &[&str],
) -> forge_task::add::AddTaskResult {
    forge_task::add::add_task(
        conn,
        clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title: "步进切片任务",
            brief: Some("步进切片简报"),
            acceptance_criteria_json: None,
            priority: None,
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

#[cfg(test)]
fn add_fix_card(
    conn: &rusqlite::Connection,
    clock: &FixedClock,
    source: &str,
) -> forge_task::add::AddTaskResult {
    forge_task::add::add_task(
        conn,
        clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title: "处置修复卡",
            brief: Some("处置简报"),
            acceptance_criteria_json: None,
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: Some(source),
            block_source: false,
        },
    )
    .expect("add fix card")
}

#[cfg(test)]
fn tool(conn: &rusqlite::Connection, clock: &FixedClock, task_id: &str, to: TaskStatus) {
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
fn program(conn: &rusqlite::Connection, clock: &FixedClock, task_id: &str, to: TaskStatus) {
    transition_programmatic(
        conn,
        clock,
        &TransitionInput {
            project_key: PROJECT_KEY,
            task_id,
            to_status: to,
            reason: "切片流转",
        },
        TaskAction::SubmitTask,
    )
    .expect("program transition");
}

/// 经内核显式自然键领取（构造前置状态用，不占调度步进的选取序）。
#[cfg(test)]
fn kernel_claim(shared: &forge_db::SharedConn, clock: &FixedClock, local_id: &str) {
    let mut guard = lock(shared);
    forge_task::claim::claim(
        &mut guard,
        clock,
        &forge_task::claim::ClaimInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            local_id: Some(local_id),
            session_id: SESSION,
            predicate: None,
        },
    )
    .expect("kernel claim");
}

#[cfg(test)]
fn step(
    shared: &forge_db::SharedConn,
    clock: &FixedClock,
) -> Result<ClaimReceipt, forge_dispatch::errors::DispatchError> {
    step_with_worktree(shared, clock, SLUG, None)
}

#[cfg(test)]
fn step_with_worktree(
    shared: &forge_db::SharedConn,
    clock: &FixedClock,
    slug: &str,
    worktree: Option<&str>,
) -> Result<ClaimReceipt, forge_dispatch::errors::DispatchError> {
    let mut guard = lock(shared);
    claim_step(
        &mut guard,
        clock,
        &ClaimStepInput {
            project_key: PROJECT_KEY,
            slug,
            session_id: SESSION,
            worktree,
        },
    )
}

#[cfg(test)]
fn status_of(conn: &rusqlite::Connection, task_id: &str) -> String {
    conn.query_row(
        "SELECT task_status FROM task_tasks WHERE project_key = ?1 AND id = ?2",
        params![PROJECT_KEY, task_id],
        |row| row.get::<_, String>(0),
    )
    .expect("task status")
}

#[cfg(test)]
fn in_progress_count(conn: &rusqlite::Connection) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM task_tasks WHERE project_key = ?1 AND slug = ?2 \
         AND task_status = 'in_progress'",
        params![PROJECT_KEY, SLUG],
        |row| row.get(0),
    )
    .expect("in_progress count")
}

#[cfg(test)]
fn attempt_events(shared: &forge_db::SharedConn) -> Vec<forge_dispatch::events::DispatchEvent> {
    EventLog::new(&lock(shared), &fixed_clock())
        .list_by_scope(PROJECT_KEY, Stream::Attempt, Some(SLUG))
        .expect("attempt stream")
}

#[cfg(test)]
fn progress_events(shared: &forge_db::SharedConn) -> Vec<forge_dispatch::events::DispatchEvent> {
    EventLog::new(&lock(shared), &fixed_clock())
        .list_by_scope(PROJECT_KEY, Stream::Progress, Some(SLUG))
        .expect("progress stream")
}

#[cfg(test)]
fn append_run_opened(shared: &forge_db::SharedConn, run_id: &str) {
    EventLog::new(&lock(shared), &fixed_clock())
        .append(&DispatchAppend {
            project_key: PROJECT_KEY.to_owned(),
            slug: Some(SLUG.to_owned()),
            event_type: EventType::RunOpened,
            entity_id: Some(run_id.to_owned()),
            session_id: Some(SESSION.to_owned()),
            payload: serde_json::json!({
                "agent": "claude-code",
                "reopen": false,
                "base_wave_seq": 0
            }),
        })
        .expect("append run.opened");
}

#[cfg(test)]
fn expect_claimed(receipt: ClaimReceipt) -> forge_dispatch::claim::ClaimedReceipt {
    let ClaimReceipt::Claimed(claimed) = receipt else {
        panic!("expected Claimed, got {receipt:?}");
    };
    claimed
}

#[test]
fn claim_step_claims_a_ready_task_and_opens_an_attempt() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let first = add(&lock(&shared), &clock, &[]);

    let claimed = expect_claimed(step(&shared, &clock).expect("claim step"));

    assert_eq!(claimed.task_id, first.task_id);
    assert_eq!(claimed.slug, SLUG);
    assert_eq!(claimed.local_id, first.local_id);
    assert_eq!(claimed.attempt_seq, 1);
    assert!(!claimed.resumed, "first attempt is not a resume");
    assert_eq!(status_of(&lock(&shared), &first.task_id), "in_progress");

    let events = attempt_events(&shared);
    assert_eq!(events.len(), 1, "one attempt.claimed per successful claim");
    assert_eq!(events[0].event_type, EventType::AttemptClaimed);
    assert_eq!(
        events[0].entity_id.as_deref(),
        Some(claimed.attempt_id.as_str())
    );
    assert_eq!(events[0].session_id.as_deref(), Some(SESSION));
    let payload: serde_json::Value =
        serde_json::from_str(&events[0].payload_json).expect("payload");
    assert_eq!(payload["task_id"], first.task_id);
    assert_eq!(payload["local_id"], first.local_id);
    assert_eq!(payload["attempt_seq"], 1);

    let progress = progress_events(&shared);
    assert_eq!(progress.len(), 1);
    assert_eq!(
        progress[0].event_type,
        EventType::Progress(ProgressScenario::ClaimNew)
    );
}

#[test]
fn claim_step_limits_concurrency_to_one_and_reports_busy_tasks_with_elapsed_time() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let first = add(&lock(&shared), &fixed_clock(), &[]);
    let second = add(&lock(&shared), &clock_at(T1), &[]);

    let claimed = expect_claimed(step(&shared, &fixed_clock()).expect("first claim"));
    let receipt = step(&shared, &clock_at(T2)).expect("second claim step");

    let ClaimReceipt::ConcurrencyLimitReached { busy } = receipt else {
        panic!("expected ConcurrencyLimitReached, got {receipt:?}");
    };
    assert_eq!(busy.len(), 1, "the claimed task occupies the only slot");
    let busy: &BusyTask = &busy[0];
    assert_eq!(busy.task_id, claimed.task_id);
    assert_eq!(busy.slug, SLUG);
    assert_eq!(busy.local_id.as_deref(), Some(claimed.local_id.as_str()));
    assert_eq!(busy.busy_secs, 5400, "elapsed since the claim instant");

    assert_eq!(in_progress_count(&lock(&shared)), 1);
    assert_eq!(status_of(&lock(&shared), &first.task_id), "in_progress");
    assert_eq!(status_of(&lock(&shared), &second.task_id), "pending");
}

#[test]
fn concurrent_claim_steps_of_one_container_stay_within_the_limit() {
    let root = tempfile::tempdir().expect("tempdir");
    let db_path = root.path().join("t.db");
    let shared_a = open_forge_db(&db_path);
    let shared_b = open_forge_db(&db_path);
    let clock = fixed_clock();
    let first = add(&lock(&shared_a), &clock, &[]);
    let _second = add(&lock(&shared_a), &clock_at(T1), &[]);

    let results = std::thread::scope(|scope| {
        let a = scope.spawn(|| step(&shared_a, &fixed_clock()));
        let b = scope.spawn(|| step(&shared_b, &fixed_clock()));
        (a.join().expect("thread a"), b.join().expect("thread b"))
    });

    let claimed = [&results.0, &results.1]
        .into_iter()
        .filter(|result| matches!(result, Ok(ClaimReceipt::Claimed(_))))
        .count();
    assert_eq!(claimed, 1, "exactly one concurrent claim step may win");
    for result in [&results.0, &results.1] {
        match result {
            Ok(
                ClaimReceipt::Claimed(_)
                | ClaimReceipt::NoClaimableTasks { .. }
                | ClaimReceipt::TriageRequired(_)
                | ClaimReceipt::TriageInProgress { .. }
                | ClaimReceipt::ScheduleBlocked(_)
                | ClaimReceipt::AwaitingHuman { .. },
            ) => {}
            Ok(ClaimReceipt::ConcurrencyLimitReached { busy }) => assert_eq!(busy.len(), 1),
            Err(error) => panic!("concurrent claim must not error: {error}"),
        }
    }
    assert_eq!(in_progress_count(&lock(&shared_a)), 1);
    assert!(matches!(
        status_of(&lock(&shared_a), &first.task_id).as_str(),
        "in_progress" | "pending"
    ));
}

#[test]
fn same_task_claimed_by_two_connections_admits_exactly_one_winner() {
    let root = tempfile::tempdir().expect("tempdir");
    let db_path = root.path().join("t.db");
    let shared_a = open_forge_db(&db_path);
    let shared_b = open_forge_db(&db_path);
    let clock = fixed_clock();
    let only = add(&lock(&shared_a), &clock, &[]);

    let results = std::thread::scope(|scope| {
        let a = scope.spawn(|| step(&shared_a, &fixed_clock()));
        let b = scope.spawn(|| step(&shared_b, &fixed_clock()));
        (a.join().expect("thread a"), b.join().expect("thread b"))
    });

    let claimed = [&results.0, &results.1]
        .into_iter()
        .filter(|result| matches!(result, Ok(ClaimReceipt::Claimed(_))))
        .count();
    assert_eq!(claimed, 1, "exactly one winner for the same task");
    assert_eq!(in_progress_count(&lock(&shared_a)), 1);
    assert_eq!(status_of(&lock(&shared_a), &only.task_id), "in_progress");
}

#[test]
fn claim_step_resumes_the_earliest_interrupted_task_with_the_resume_hint() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let first = add(&lock(&shared), &clock, &[]);
    let pending = add(&lock(&shared), &clock_at(T1), &[]);

    let claimed = expect_claimed(step(&shared, &clock).expect("first claim"));
    tool(
        &lock(&shared),
        &clock_at(T2),
        &claimed.task_id,
        TaskStatus::Interrupted,
    );

    let resumed = expect_claimed(step(&shared, &fixed_clock()).expect("resume claim"));

    assert_eq!(
        resumed.task_id, claimed.task_id,
        "the interrupted task resumes ahead of the ready pool"
    );
    assert_eq!(resumed.task_id, first.task_id);
    assert!(resumed.resumed, "resumed claim carries the resume hint");
    assert_eq!(resumed.attempt_seq, 2, "second attempt on the same task");
    assert_eq!(status_of(&lock(&shared), &pending.task_id), "pending");

    let events = attempt_events(&shared);
    assert_eq!(
        events.len(),
        3,
        "重领先封口旧尝试再追加新尝试（task_left_in_progress）"
    );
    assert_eq!(events[0].event_type, EventType::AttemptClaimed);
    let prior_id = events[0].entity_id.clone().expect("prior attempt id");
    assert_eq!(events[1].event_type, EventType::AttemptReleased);
    assert_eq!(events[1].entity_id.as_deref(), Some(prior_id.as_str()));
    let released_payload: serde_json::Value =
        serde_json::from_str(&events[1].payload_json).expect("payload");
    assert_eq!(released_payload["reason"], "task_left_in_progress");
    assert_eq!(events[2].event_type, EventType::AttemptClaimed);
    let payload: serde_json::Value =
        serde_json::from_str(&events[2].payload_json).expect("payload");
    assert_eq!(payload["task_id"], first.task_id);
    assert_eq!(payload["attempt_seq"], 2);

    let progress = progress_events(&shared);
    let last = progress.last().expect("progress events");
    assert_eq!(
        last.event_type,
        EventType::Progress(ProgressScenario::ClaimInterrupted)
    );
}

#[test]
fn claim_step_prefers_the_ready_successor_of_the_latest_terminal_task() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let a = add(&lock(&shared), &clock, &[]);
    let b = add(&lock(&shared), &clock_at(T1), &[]);
    let c = add(&lock(&shared), &clock_at(T2), &[&a.local_id]);
    let d = add(&lock(&shared), &clock_at(T3), &[&b.local_id]);

    kernel_claim(&shared, &clock_at(T1), &a.local_id);
    program(
        &lock(&shared),
        &clock_at(T1),
        &a.task_id,
        TaskStatus::Completed,
    );
    kernel_claim(&shared, &clock_at(T2), &b.local_id);
    program(
        &lock(&shared),
        &clock_at(T2),
        &b.task_id,
        TaskStatus::Completed,
    );

    let claimed = expect_claimed(step(&shared, &fixed_clock()).expect("claim step"));

    assert_eq!(
        claimed.task_id, d.task_id,
        "successor of the latest terminal task"
    );
    assert_eq!(status_of(&lock(&shared), &c.task_id), "pending");
}

#[test]
fn claim_step_picks_the_ready_pool_fix_card_first_then_by_creation_order() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let p1 = add(&lock(&shared), &clock, &[]);
    let p2 = add(&lock(&shared), &clock_at(T1), &[]);
    let fix = add_fix_card(&lock(&shared), &clock_at(T2), &p1.local_id);

    let claimed = expect_claimed(step(&shared, &clock).expect("claim step"));
    assert_eq!(
        claimed.task_id, fix.task_id,
        "fix card beats plain ready tasks"
    );

    program(&lock(&shared), &clock, &fix.task_id, TaskStatus::Completed);
    let claimed = expect_claimed(step(&shared, &clock).expect("claim step"));
    assert_eq!(
        claimed.task_id, p1.task_id,
        "then the ready pool in creation order"
    );
    assert_eq!(status_of(&lock(&shared), &p2.task_id), "pending");
}

#[test]
fn claim_step_reports_no_claimable_tasks_until_prerequisites_are_terminal() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let prereq = add(&lock(&shared), &clock, &[]);
    let dependent = add(&lock(&shared), &clock_at(T1), &[&prereq.local_id]);

    let claimed = expect_claimed(step(&shared, &clock).expect("claim step"));
    assert_eq!(
        claimed.task_id, prereq.task_id,
        "only the ready task is claimable"
    );

    let receipt = step(&shared, &clock).expect("claim step while worker in flight");
    let ClaimReceipt::ConcurrencyLimitReached { busy } = receipt else {
        panic!("expected ConcurrencyLimitReached while the only slot is occupied");
    };
    assert_eq!(busy.len(), 1, "the claimed task occupies the only slot");
    assert_eq!(status_of(&lock(&shared), &dependent.task_id), "pending");

    program(
        &lock(&shared),
        &clock,
        &prereq.task_id,
        TaskStatus::Completed,
    );
    let claimed = expect_claimed(step(&shared, &clock).expect("claim step after prereq terminal"));
    assert_eq!(claimed.task_id, dependent.task_id);
}

#[test]
fn no_claimable_tasks_receipt_carries_the_completed_criteria_bearing_tasks() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let with_ac = forge_task::add::add_task(
        &lock(&shared),
        &clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title: "带判据任务",
            brief: None,
            acceptance_criteria_json: Some(r#"["判据一"]"#),
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: None,
            block_source: false,
        },
    )
    .expect("add fixture task");
    let bare = add(&lock(&shared), &clock_at(T1), &[]);

    let claimed = expect_claimed(step(&shared, &clock).expect("claim step"));
    assert_eq!(claimed.task_id, with_ac.task_id);
    assert_eq!(claimed.title, "带判据任务");
    assert_eq!(claimed.expert, None, "未指定专家的卡缺 expert");
    program(
        &lock(&shared),
        &clock,
        &with_ac.task_id,
        TaskStatus::Completed,
    );
    kernel_claim(&shared, &clock_at(T1), &bare.local_id);
    program(
        &lock(&shared),
        &clock_at(T1),
        &bare.task_id,
        TaskStatus::Completed,
    );

    let receipt = step(&shared, &clock).expect("pool drained");
    let ClaimReceipt::NoClaimableTasks { review_pending, .. } = receipt else {
        panic!("expected NoClaimableTasks");
    };
    assert_eq!(
        review_pending,
        vec![with_ac.local_id],
        "只列已完成且带判据的卡"
    );
}

#[test]
fn claim_writes_the_kernel_record_with_plugin_tool_actor_zero_loop_and_prefixed_session() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add(&lock(&shared), &clock, &[]);

    step(&shared, &clock).expect("claim step");

    let guard = lock(&shared);
    let records = forge_task::audit::TaskRecordRepo::new(&guard, &clock)
        .list_by_task(&task.task_id)
        .expect("claim records");
    let claim_records: Vec<_> = records.iter().filter(|r| r.verb == "claim").collect();
    assert_eq!(claim_records.len(), 1);
    let record = claim_records[0];
    assert_eq!(record.actor, "plugin-tool");
    assert!(!record.loop_sourced);
    assert_eq!(record.session_id.as_deref(), Some(SESSION));
    assert_eq!(record.from_status.as_deref(), Some("pending"));
    assert_eq!(record.to_status.as_deref(), Some("in_progress"));
}

#[cfg(test)]
fn run_events(shared: &forge_db::SharedConn) -> Vec<forge_dispatch::events::DispatchEvent> {
    EventLog::new(&lock(shared), &fixed_clock())
        .list_by_scope(PROJECT_KEY, Stream::Run, Some(SLUG))
        .expect("run stream")
}

#[cfg(test)]
fn append_escalation_opened(
    shared: &forge_db::SharedConn,
    kind: &str,
    task_id: &str,
    local_id: &str,
) {
    EventLog::new(&lock(shared), &fixed_clock())
        .append(&DispatchAppend {
            project_key: PROJECT_KEY.to_owned(),
            slug: Some(SLUG.to_owned()),
            event_type: EventType::EscalationOpened,
            entity_id: Some(format!("{kind}:{task_id}")),
            session_id: None,
            payload: serde_json::json!({
                "kind": kind,
                "task_id": task_id,
                "local_id": local_id,
                "detail": "处置升级明细"
            }),
        })
        .expect("append escalation.opened");
}

#[cfg(test)]
fn create_chain(shared: &forge_db::SharedConn, slugs: &[&str]) -> String {
    let guard = lock(shared);
    ScheduleLog::new(&guard, &fixed_clock())
        .create_chain(
            PROJECT_KEY,
            &slugs
                .iter()
                .map(|slug| (*slug).to_owned())
                .collect::<Vec<_>>(),
        )
        .expect("create chain")
        .chain_id
}

#[cfg(test)]
fn node_done(shared: &forge_db::SharedConn, slug: &str) {
    let guard = lock(shared);
    ScheduleLog::new(&guard, &fixed_clock())
        .mark_node_done(PROJECT_KEY, slug)
        .expect("mark node done");
}

#[cfg(test)]
fn first_pass_checkpoint_count(shared: &forge_db::SharedConn) -> usize {
    list_checkpoints(&lock(shared), PROJECT_KEY, SLUG)
        .expect("checkpoints")
        .into_iter()
        .filter(|checkpoint| checkpoint.mark == CheckpointMark::FirstPassComplete)
        .count()
}

#[test]
fn schedule_gate_passes_without_open_chain_and_names_head_on_rejection() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add(&lock(&shared), &clock, &[]);

    let claimed = expect_claimed(step(&shared, &clock).expect("claim without a chain"));
    assert_eq!(claimed.task_id, task.task_id, "没有开链时编排门放行");
    program(&lock(&shared), &clock, &task.task_id, TaskStatus::Completed);

    let c1 = create_chain(&shared, &["prev-spec", SLUG]);
    let receipt = step(&shared, &clock).expect("gate check");
    let ClaimReceipt::ScheduleBlocked(blocked) = receipt else {
        panic!("expected ScheduleBlocked, got {receipt:?}");
    };
    assert_eq!(blocked.chain_id, c1);
    assert_eq!(blocked.reason_code, "prev_not_completed");
    assert_eq!(blocked.current_head, "prev-spec");
    assert!(blocked.reason.contains("prev-spec"), "回执指名上一节点");

    node_done(&shared, "prev-spec");
    let receipt = step(&shared, &clock).expect("gate check with the head reached");
    assert!(matches!(receipt, ClaimReceipt::NoClaimableTasks { .. }));

    node_done(&shared, SLUG);
    create_chain(&shared, &["other-a", "other-b", "other-c"]);

    let receipt = step(&shared, &clock).expect("off-chain free spec passes gate");
    assert!(matches!(receipt, ClaimReceipt::NoClaimableTasks { .. }));

    let c3 = create_chain(&shared, &["later-a", "later-b", "later-c", SLUG]);
    node_done(&shared, "later-a");
    let receipt = step(&shared, &clock).expect("gate check behind the head");
    let ClaimReceipt::ScheduleBlocked(blocked) = receipt else {
        panic!("expected ScheduleBlocked, got {receipt:?}");
    };
    assert_eq!(blocked.chain_id, c3);
    assert_eq!(blocked.reason_code, "not_head");
    assert_eq!(blocked.current_head, "later-b");
}

#[test]
fn claim_step_records_worktree_and_allows_parallel_chain_heads() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add(&lock(&shared), &clock, &[]);

    create_chain(&shared, &["other-head", "other-tail"]);
    create_chain(&shared, &[SLUG, "follow-up"]);

    let claimed = expect_claimed(
        step_with_worktree(&shared, &clock, SLUG, Some("  /tmp/wt-1  "))
            .expect("parallel chain head claims"),
    );
    assert_eq!(claimed.task_id, task.task_id);

    let events = attempt_events(&shared);
    let claimed_event = events
        .iter()
        .find(|e| e.event_type == EventType::AttemptClaimed)
        .expect("attempt.claimed");
    let payload: serde_json::Value =
        serde_json::from_str(&claimed_event.payload_json).expect("json");
    assert_eq!(payload["worktree"], "/tmp/wt-1");
}

#[test]
fn no_claimable_tasks_ends_the_open_run_unbinds_and_records_first_pass_once() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add(&lock(&shared), &clock, &[]);

    expect_claimed(step(&shared, &clock).expect("claim opens the run"));
    program(&lock(&shared), &clock, &task.task_id, TaskStatus::Completed);

    let receipt = step(&shared, &clock).expect("pool drained");
    let ClaimReceipt::NoClaimableTasks { slug, .. } = receipt else {
        panic!("expected NoClaimableTasks, got {receipt:?}");
    };
    assert_eq!(slug, SLUG);
    assert_eq!(
        status_of(&lock(&shared), &task.task_id),
        "completed",
        "不改任何任务状态"
    );

    let runs = run_events(&shared);
    assert_eq!(runs.len(), 2, "run.opened 加 run.ended");
    assert_eq!(runs[1].event_type, EventType::RunEnded);
    let payload: serde_json::Value = serde_json::from_str(&runs[1].payload_json).expect("payload");
    assert_eq!(payload["reason"], "no_claimable_tasks");
    assert!(
        forge_dispatch::runs::fold(&runs).driver.is_none(),
        "解除活跃会话绑定"
    );

    assert_eq!(first_pass_checkpoint_count(&shared), 1);

    let receipt = step(&shared, &clock).expect("repeat drain");
    assert!(matches!(receipt, ClaimReceipt::NoClaimableTasks { .. }));
    assert_eq!(run_events(&shared).len(), 2, "重复收尾不重复写 run.ended");
    assert_eq!(
        first_pass_checkpoint_count(&shared),
        1,
        "重复收尾不重复记检查点"
    );
}

#[test]
fn a_container_that_never_opened_a_run_writes_no_orphan_run_ended() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add(&lock(&shared), &clock, &[]);
    kernel_claim(&shared, &clock, &task.local_id);
    program(&lock(&shared), &clock, &task.task_id, TaskStatus::Completed);

    let receipt = step(&shared, &clock).expect("drain without a run");
    assert!(matches!(receipt, ClaimReceipt::NoClaimableTasks { .. }));
    assert!(run_events(&shared).is_empty(), "不写孤立 run.ended");
    assert_eq!(
        first_pass_checkpoint_count(&shared),
        1,
        "容器有任务仍记检查点"
    );
}

#[test]
fn a_fix_card_is_claimable_again_reopening_the_run_and_rebinding_the_session() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add(&lock(&shared), &clock, &[]);

    expect_claimed(step(&shared, &clock).expect("first claim"));
    program(&lock(&shared), &clock, &task.task_id, TaskStatus::Completed);
    let receipt = step(&shared, &clock).expect("pool drained");
    assert!(matches!(receipt, ClaimReceipt::NoClaimableTasks { .. }));

    let fix = add_fix_card(&lock(&shared), &clock_at(T1), &task.local_id);
    let claimed = expect_claimed(step(&shared, &clock_at(T1)).expect("fix card claim"));

    assert_eq!(claimed.task_id, fix.task_id);
    let runs = run_events(&shared);
    assert_eq!(runs.len(), 3, "run.opened → run.ended → run.opened(reopen)");
    assert_eq!(runs[2].event_type, EventType::RunOpened);
    assert_eq!(runs[2].session_id.as_deref(), Some(SESSION), "重新绑定会话");
    let payload: serde_json::Value = serde_json::from_str(&runs[2].payload_json).expect("payload");
    assert_eq!(payload["reopen"], true);
    let state = forge_dispatch::runs::fold(&runs);
    assert_eq!(state.driver.as_deref(), Some(SESSION));
}

#[test]
fn a_timed_out_unstarted_attempt_is_released_on_the_next_step() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add(&lock(&shared), &clock, &[]);

    let claimed = expect_claimed(step(&shared, &clock_at(T1)).expect("claim"));
    let receipt = step(&shared, &clock_at(T2)).expect("step within the threshold");
    let ClaimReceipt::ConcurrencyLimitReached { busy } = receipt else {
        panic!("expected ConcurrencyLimitReached within the threshold, got {receipt:?}");
    };
    assert_eq!(busy.len(), 1, "阈值内不退回，名额仍被占");

    let claimed_again = expect_claimed(step(&shared, &clock_at(T4)).expect("release + reclaim"));
    assert_eq!(
        claimed_again.task_id, claimed.task_id,
        "退回后同任务被重新领取"
    );
    assert_eq!(claimed_again.attempt_seq, 2);
    assert_eq!(status_of(&lock(&shared), &task.task_id), "in_progress");
    assert_eq!(
        in_progress_count(&lock(&shared)),
        1,
        "并发名额随退回释放后复用"
    );

    let events = attempt_events(&shared);
    let released = events
        .iter()
        .find(|event| event.event_type == EventType::AttemptReleased)
        .expect("attempt.released recorded");
    assert_eq!(
        released.entity_id.as_deref(),
        Some(claimed.attempt_id.as_str())
    );
    let payload: serde_json::Value = serde_json::from_str(&released.payload_json).expect("payload");
    assert_eq!(payload["task_id"], task.task_id);
    assert_eq!(payload["reason"], "dispatch_timeout");
}

#[test]
fn an_open_escalation_returns_awaiting_human_and_releases_when_resolved() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    let task = add(&lock(&shared), &clock, &[]);
    tool(&lock(&shared), &clock, &task.task_id, TaskStatus::Blocked);

    append_escalation_opened(&shared, "escalated", &task.task_id, &task.local_id);
    let receipt = step(&shared, &clock).expect("step with an open escalation");
    let ClaimReceipt::AwaitingHuman { items } = receipt else {
        panic!("expected AwaitingHuman, got {receipt:?}");
    };
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind, "escalated");
    assert_eq!(items[0].task_key, format!("{SLUG}/{}", task.local_id));
    assert_eq!(
        status_of(&lock(&shared), &task.task_id),
        "blocked",
        "待裁决不领取"
    );

    tool(&lock(&shared), &clock, &task.task_id, TaskStatus::Pending);
    let claimed = expect_claimed(step(&shared, &clock).expect("step after resolution"));
    assert_eq!(
        claimed.task_id, task.task_id,
        "转离受阻态后解除待裁决并恢复领取"
    );
}

#[test]
fn attempt_claimed_payload_carries_the_open_run_id() {
    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("t.db"));
    let clock = fixed_clock();
    add(&lock(&shared), &clock, &[]);
    append_run_opened(&shared, "run-04");

    step(&shared, &clock).expect("claim step");

    let events = attempt_events(&shared);
    assert_eq!(events.len(), 1);
    let payload: serde_json::Value =
        serde_json::from_str(&events[0].payload_json).expect("payload");
    assert_eq!(payload["run_id"], "run-04");
}

#[test]
fn claim_step_returns_direct_triage_for_scope_mismatch_and_env_blocked_without_fix_card() {
    for (idx, kind) in ["scope-mismatch", "env-blocked"].iter().enumerate() {
        let root = tempfile::tempdir().expect("tempdir");
        let shared = open_forge_db(&root.path().join(format!("t-{idx}.db")));
        let clock = fixed_clock();
        let added = add(&lock(&shared), &clock, &[]);
        step(&shared, &clock).expect("initial claim");
        {
            let mut conn = lock(&shared);
            submit(
                &mut conn,
                &clock,
                &SubmitInput {
                    project_key: PROJECT_KEY,
                    slug: SLUG,
                    local_id: &added.local_id,
                    result: SubmitResult::Blocked,
                    summary: None,
                    blocked: Some(BlockedInfo {
                        reason: &format!("blocked by {kind}"),
                        kind: Some(kind),
                        recurrence_of: None,
                    }),
                    gates: None,
                    files: None,
                    file_groups: None,
                    commit_hash: None,
                    ac_results_json: Some("[]"),
                    evidence: None,
                    evidence_debt: None,
                    checkout_root: None,
                    key_decisions: &[],
                    notes: None,
                    session_id: Some(SESSION),
                },
            )
            .expect("submit blocked");
            let fix_count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM task_tasks WHERE fix_of_task_id = ?1",
                    params![added.task_id],
                    |row| row.get(0),
                )
                .expect("fix count");
            assert_eq!(fix_count, 0, "{kind} must skip auto fix card");
        }
        let receipt = step(&shared, &clock).expect("triage_required step");
        match receipt {
            ClaimReceipt::TriageRequired(triage) => {
                assert!(triage.direct_triage, "{kind} must set direct_triage=true");
                assert_eq!(triage.local_id, added.local_id);
            }
            other => panic!("expected TriageRequired for {kind}, got {other:?}"),
        }
    }

    let root = tempfile::tempdir().expect("tempdir");
    let shared = open_forge_db(&root.path().join("new-problem.db"));
    let clock = fixed_clock();
    let added = add(&lock(&shared), &clock, &[]);
    step(&shared, &clock).expect("initial claim");
    {
        let mut conn = lock(&shared);
        submit(
            &mut conn,
            &clock,
            &SubmitInput {
                project_key: PROJECT_KEY,
                slug: SLUG,
                local_id: &added.local_id,
                result: SubmitResult::Blocked,
                summary: None,
                blocked: Some(BlockedInfo {
                    reason: "code defect",
                    kind: Some("new-problem"),
                    recurrence_of: None,
                }),
                gates: None,
                files: None,
                file_groups: None,
                commit_hash: None,
                ac_results_json: Some("[]"),
                evidence: None,
                evidence_debt: None,
                checkout_root: None,
                key_decisions: &[],
                notes: None,
                session_id: Some(SESSION),
            },
        )
        .expect("submit new-problem");
    }
    let claimed_fix = expect_claimed(step(&shared, &clock).expect("claim auto fix card"));
    assert!(
        claimed_fix.local_id.starts_with("fix-"),
        "new-problem must still auto-derive and claim fix card: {}",
        claimed_fix.local_id
    );
}
