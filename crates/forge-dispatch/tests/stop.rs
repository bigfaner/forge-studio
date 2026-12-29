//! 目标 4 切片（hook stop 内核）：stop 直接领下一张并原样回执、未绑定 / 无会话号 /
//! 并发满 / 处置进行中放行、`no_claimable_tasks` 收尾拦停一次、`awaiting_human` /
//! `schedule_blocked` 单次通报与 8 次自兜底、领取后超时未启动告警。夹具经公开写径产生。
#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]
#![expect(clippy::panic, reason = "集成测试断言失败以 panic 表达")]

mod support;

use std::path::PathBuf;
use std::sync::Arc;

use forge_dispatch::claim::{ClaimReceipt, ClaimStepInput, claim_step};
use forge_dispatch::escalations::{
    BLOCKED_KINDS, EscalationOpenInput, open_escalation, resolve_open_kinds,
};
use forge_dispatch::schedule::{ScheduleLog, ScheduleUpdate};
use forge_dispatch::settle::{SettleContext, settle_hook};
use forge_dispatch::stop::{
    StopBlock, StopDecision, StopSession, hook_stop, hook_stop_with_diagnostics,
};
use forge_task::add::AddTaskInput;
use forge_task::machines::{TaskAction, TaskStatus};
use forge_task::submit::{SubmitInput, SubmitResult, submit_with_hook};
use forge_task::transition::{TransitionInput, transition_programmatic, transition_via_tool};
use rusqlite::params;
use support::{FixedClock, PROJECT_KEY, fixed_clock, open_forge_db};

const SLUG: &str = "stop-spec";
const SESSION: &str = "claude-code:session-stop";
const AGY_SESSION: &str = "agy:conv-main";
const OTHER_SESSION: &str = "claude-code:session-other";

struct FailingRunner;

impl forge_infra::ports::CommandRunner for FailingRunner {
    fn run(
        &self,
        _program: &str,
        _args: &[&str],
        _cwd: Option<&std::path::Path>,
    ) -> Result<forge_infra::ports::RunOutput, forge_infra::ports::RunError> {
        Ok(forge_infra::ports::RunOutput {
            stdout: String::new(),
            stderr: "not a git repository (test runner)".to_owned(),
            code: 128,
        })
    }
}

fn clock_at(rfc3339: &str) -> FixedClock {
    FixedClock(
        chrono::DateTime::parse_from_rfc3339(rfc3339)
            .expect("fixed instant")
            .with_timezone(&chrono::Utc),
    )
}

fn lock(shared: &forge_db::SharedConn) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
    shared.lock().expect("conn lock")
}

struct Fixture {
    shared: forge_db::SharedConn,
    db_path: PathBuf,
}

fn fixture() -> Fixture {
    let dir = std::env::temp_dir().join(format!("forge-stop-fx-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(dir.join("project")).expect("project root");
    let db_path = dir.join("forge.db");
    let shared = open_forge_db(&db_path);
    Fixture { shared, db_path }
}

fn add_task(conn: &rusqlite::Connection, clock: &FixedClock) -> forge_task::add::AddTaskResult {
    forge_task::add::add_task(
        conn,
        clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title: "stop 切片任务",
            brief: Some("stop 切片简报正文"),
            acceptance_criteria_json: Some(r#"["判据一"]"#),
            priority: Some("P0"),
            tiers_json: Some(r#"["internal-api"]"#),
            scope_json: Some(r#"{"created":["a.rs"],"modified":[]}"#),
            context_json: Some(r#"{"DOMAIN":"stop-spec"}"#),
            depends_on: &[],
            source_task: None,
            block_source: false,
        },
    )
    .expect("add fixture task")
}

fn add_tasks(fx: &Fixture, clock: &FixedClock, count: usize) {
    let guard = lock(&fx.shared);
    for _ in 0..count {
        add_task(&guard, clock);
    }
}

fn claim_step_of(fx: &Fixture, clock: &FixedClock, session: &str) -> ClaimReceipt {
    let mut guard = lock(&fx.shared);
    claim_step(
        &mut guard,
        clock,
        &ClaimStepInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            session_id: session,
            worktree: None,
        },
    )
    .expect("claim step")
}

fn claim(fx: &Fixture, clock: &FixedClock, session: &str) -> forge_dispatch::claim::ClaimedReceipt {
    match claim_step_of(fx, clock, session) {
        ClaimReceipt::Claimed(claimed) => claimed,
        other => panic!("expected Claimed, got {other:?}"),
    }
}

fn stop(fx: &Fixture, clock: &FixedClock, session: &str) -> StopDecision {
    stop_as(fx, clock, session, false)
}

fn stop_as(fx: &Fixture, clock: &FixedClock, session: &str, is_worker: bool) -> StopDecision {
    let mut guard = lock(&fx.shared);
    hook_stop(
        &mut guard,
        clock,
        &StopSession {
            session_id: session,
            agent_id: session,
            agent: if session.starts_with("agy:") {
                "agy"
            } else {
                "claude-code"
            },
            is_worker,
            paths: None,
            transcript_path: None,
        },
    )
    .expect("hook stop")
}

fn settle(fx: &Fixture, clock: &FixedClock, session: &str, local_id: &str) {
    let project_root = fx.db_path.parent().expect("db dir").join("project");
    std::fs::write(project_root.join("evidence.log"), "evidence").expect("evidence file");
    let mut guard = lock(&fx.shared);
    let hook = settle_hook(SettleContext::with_clock_and_runner(
        Arc::new(FixedClock(clock.0)),
        Arc::new(FailingRunner),
        PROJECT_KEY.to_owned(),
        SLUG.to_owned(),
        local_id.to_owned(),
        SubmitResult::Success,
        None,
        Vec::new(),
        None,
        None,
        project_root.clone(),
        forge_dispatch::settle::shared_conn_factory(fx.db_path.clone()),
    ));
    let ac_results_json =
        Some(serde_json::json!([{ "criterion": "判据一", "met": true }]).to_string());
    submit_with_hook(
        &mut guard,
        clock,
        &SubmitInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            local_id,
            result: SubmitResult::Success,
            summary: Some("stop 切片结算"),
            blocked: None,
            ac_results_json: ac_results_json.as_deref(),
            commit_hash: None,
            files: None,
            file_groups: None,
            gates: None,
            evidence: Some(forge_task::submit::RuntimeEvidence {
                face: "public-api",
                artifacts: &["evidence.log"],
                integration: &["evidence.log"],
                unit: &[],
                note: None,
            }),
            evidence_debt: None,
            checkout_root: Some(project_root.to_string_lossy().as_ref()),
            session_id: Some(session),
            key_decisions: &[],
            notes: None,
        },
        Some(&hook),
    )
    .expect("submit with hook");
}

fn stop_worker(fx: &Fixture, clock: &FixedClock, session: &str, agent_id: &str) -> StopDecision {
    let mut guard = lock(&fx.shared);
    hook_stop(
        &mut guard,
        clock,
        &StopSession {
            session_id: session,
            agent_id,
            agent: "agy",
            is_worker: true,
            paths: None,
            transcript_path: None,
        },
    )
    .expect("worker hook stop")
}

fn task_status_by_id(conn: &rusqlite::Connection, task_id: &str) -> String {
    conn.query_row(
        "SELECT task_status FROM task_tasks WHERE project_key = ?1 AND id = ?2",
        params![PROJECT_KEY, task_id],
        |row| row.get(0),
    )
    .expect("status by id")
}

fn event_seqs(conn: &rusqlite::Connection, stream: &str, event_type: &str) -> Vec<i64> {
    let mut statement = conn
        .prepare(
            "SELECT seq FROM dispatch_events \
             WHERE project_key = ?1 AND stream = ?2 AND slug = ?3 AND event_type = ?4 ORDER BY seq",
        )
        .expect("prepare");
    let rows = statement
        .query_map(params![PROJECT_KEY, stream, SLUG, event_type], |row| {
            row.get::<_, i64>(0)
        })
        .expect("query");
    rows.collect::<Result<Vec<_>, _>>().expect("rows")
}

fn event_count(conn: &rusqlite::Connection, stream: &str, event_type: &str) -> usize {
    event_seqs(conn, stream, event_type).len()
}

fn payload_json(conn: &rusqlite::Connection, stream: &str, event_type: &str) -> Vec<String> {
    let mut statement = conn
        .prepare(
            "SELECT payload_json FROM dispatch_events \
             WHERE project_key = ?1 AND stream = ?2 AND slug = ?3 AND event_type = ?4 ORDER BY seq",
        )
        .expect("prepare");
    let rows = statement
        .query_map(params![PROJECT_KEY, stream, SLUG, event_type], |row| {
            row.get::<_, String>(0)
        })
        .expect("query");
    rows.collect::<Result<Vec<_>, _>>().expect("rows")
}

fn task_status_of(conn: &rusqlite::Connection, local_id: &str) -> String {
    conn.query_row(
        "SELECT task_status FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3",
        params![PROJECT_KEY, SLUG, local_id],
        |row| row.get(0),
    )
    .expect("status")
}

fn block_via_program(fx: &Fixture, clock: &FixedClock, task_id: &str) {
    let guard = lock(&fx.shared);
    transition_programmatic(
        &guard,
        clock,
        &TransitionInput {
            project_key: PROJECT_KEY,
            task_id,
            to_status: TaskStatus::Blocked,
            reason: "stop 切片受阻",
        },
        TaskAction::SubmitTask,
    )
    .expect("program block transition");
}

fn open_escalation_for(fx: &Fixture, task_id: &str) {
    let guard = lock(&fx.shared);
    open_escalation(
        &guard,
        &fixed_clock(),
        &EscalationOpenInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            kind: "escalated",
            task_id,
            local_id: "1.1",
            detail: "升级待裁决",
            session_id: None,
        },
    )
    .expect("open escalation");
}

#[test]
fn stop_claims_next_task_and_blocks_with_the_claim_receipt() {
    let fx = fixture();
    let clock = fixed_clock();
    add_tasks(&fx, &clock, 2);
    let first = claim(&fx, &clock, SESSION);
    eprintln!("T1 claimed {}", first.local_id);
    settle(&fx, &clock, SESSION, &first.local_id);
    let decision = stop(&fx, &clock, SESSION);
    let StopDecision::Block(StopBlock::Receipt(ClaimReceipt::Claimed(second))) = decision else {
        panic!("stop 应领出下一张并拦停：{decision:?}");
    };
    assert_ne!(second.local_id, first.local_id, "领取下一张");
    {
        let guard = lock(&fx.shared);
        assert_eq!(task_status_by_id(&guard, &second.task_id), "in_progress");
    }
    let decision = stop(&fx, &clock, SESSION);
    assert_eq!(decision, StopDecision::Allow, "新任务在途占满名额即放行");
    let guard = lock(&fx.shared);
    assert_eq!(
        event_count(&guard, "attempt", "attempt.claimed"),
        2,
        "不重复领取"
    );
}

#[test]
fn stop_passes_without_binding_or_session_and_after_detach_or_takeover() {
    let fx = fixture();
    let clock = fixed_clock();
    add_tasks(&fx, &clock, 1);
    assert_eq!(
        stop(&fx, &clock, SESSION),
        StopDecision::Allow,
        "未绑定放行"
    );
    assert_eq!(stop(&fx, &clock, ""), StopDecision::Allow, "无会话号放行");
    claim(&fx, &clock, SESSION);
    {
        let guard = lock(&fx.shared);
        forge_dispatch::runs::stop_task_loop(&guard, &clock, SESSION).expect("detach");
    }
    assert_eq!(
        stop(&fx, &clock, SESSION),
        StopDecision::Allow,
        "解绑后放行"
    );
    claim_step_of(&fx, &clock, OTHER_SESSION);
    assert_eq!(
        stop(&fx, &clock, SESSION),
        StopDecision::Allow,
        "他会话接管后原会话放行"
    );
}

#[test]
fn no_claimable_tasks_closes_run_and_blocks_once() {
    let fx = fixture();
    let clock = fixed_clock();
    add_tasks(&fx, &clock, 1);
    let claimed = claim(&fx, &clock, SESSION);
    settle(&fx, &clock, SESSION, &claimed.local_id);
    let decision = stop(&fx, &clock, SESSION);
    let StopDecision::Block(StopBlock::Receipt(ClaimReceipt::NoClaimableTasks {
        slug,
        review_pending,
    })) = decision
    else {
        panic!("池空应拦停一次送收尾指引：{decision:?}");
    };
    assert_eq!(slug, SLUG);
    assert_eq!(review_pending, ["1.1".to_owned()]);
    {
        let guard = lock(&fx.shared);
        assert_eq!(
            event_count(&guard, "run", "run.ended"),
            1,
            "写 run.ended 解绑"
        );
        assert_eq!(event_count(&guard, "run", "run.opened"), 1);
        let checkpoints: i64 = guard
            .query_row(
                "SELECT COUNT(*) FROM task_checkpoints \
                 WHERE project_key = ?1 AND slug = ?2 AND mark = 'first-pass-complete'",
                params![PROJECT_KEY, SLUG],
                |row| row.get(0),
            )
            .expect("checkpoints");
        assert_eq!(checkpoints, 1, "幂等记 first-pass-complete");
    }
    assert_eq!(
        stop(&fx, &clock, SESSION),
        StopDecision::Allow,
        "已解绑再停放行"
    );
    let guard = lock(&fx.shared);
    assert_eq!(
        event_count(&guard, "run", "run.ended"),
        1,
        "不重复写 run.ended"
    );
}

#[test]
fn awaiting_human_notifies_once_per_new_trigger() {
    let fx = fixture();
    let clock = fixed_clock();
    add_tasks(&fx, &clock, 1);
    let claimed = claim(&fx, &clock, SESSION);
    block_via_program(&fx, &clock, &claimed.task_id);
    open_escalation_for(&fx, &claimed.task_id);
    let decision = stop(&fx, &clock, SESSION);
    let StopDecision::Block(StopBlock::Receipt(ClaimReceipt::AwaitingHuman { items })) = decision
    else {
        panic!("新触发待裁决应拦停一次：{decision:?}");
    };
    assert_eq!(items.len(), 1);
    {
        let guard = lock(&fx.shared);
        let stops = payload_json(&guard, "run", "run.non_progress_stop");
        assert_eq!(stops.len(), 1, "{stops:?}");
        let payload: serde_json::Value = serde_json::from_str(&stops[0]).expect("json");
        assert_eq!(payload["reason_kind"], "awaiting_human");
        assert_eq!(payload["agent"], "claude-code");
    }
    assert_eq!(
        stop(&fx, &clock, SESSION),
        StopDecision::Allow,
        "已告知即放行"
    );
    {
        let guard = lock(&fx.shared);
        assert_eq!(
            event_count(&guard, "run", "run.non_progress_stop"),
            1,
            "未告知不重复记行"
        );
        resolve_open_kinds(
            &guard,
            &clock,
            PROJECT_KEY,
            SLUG,
            &claimed.task_id,
            &BLOCKED_KINDS,
            "测试解除",
        )
        .expect("resolve");
        transition_programmatic(
            &guard,
            &clock,
            &TransitionInput {
                project_key: PROJECT_KEY,
                task_id: &claimed.task_id,
                to_status: TaskStatus::Pending,
                reason: "人工解阻",
            },
            TaskAction::UnblockTask,
        )
        .expect("unblock");
    }
    let decision = stop(&fx, &clock, SESSION);
    let StopDecision::Block(StopBlock::Receipt(ClaimReceipt::Claimed(resumed))) = decision else {
        panic!("解阻后应重新领取并拦停：{decision:?}");
    };
    assert!(resumed.resumed, "续接已中断候选");
    block_via_program(&fx, &clock, &claimed.task_id);
    open_escalation_for(&fx, &claimed.task_id);
    let decision = stop(&fx, &clock, SESSION);
    assert!(
        matches!(
            decision,
            StopDecision::Block(StopBlock::Receipt(ClaimReceipt::AwaitingHuman { .. }))
        ),
        "新触发再次拦停一次：{decision:?}"
    );
    let guard = lock(&fx.shared);
    assert_eq!(event_count(&guard, "run", "run.non_progress_stop"), 2);
}

#[test]
fn schedule_blocked_counts_to_eight_then_resets_after_new_progress() {
    let fx = fixture();
    let clock = fixed_clock();
    add_tasks(&fx, &clock, 2);
    let first = claim(&fx, &clock, SESSION);
    settle(&fx, &clock, SESSION, &first.local_id);
    {
        let guard = lock(&fx.shared);
        ScheduleLog::new(&guard, &clock)
            .create_chain(PROJECT_KEY, &["chain-head".to_owned(), SLUG.to_owned()])
            .expect("create chain");
    }
    for round in 0..8 {
        {
            let guard = lock(&fx.shared);
            ScheduleLog::new(&guard, &clock)
                .update_chain(
                    PROJECT_KEY,
                    None,
                    &ScheduleUpdate {
                        append: vec![format!("extra-{round}")],
                        remove: vec![],
                    },
                )
                .expect("update chain");
        }
        let decision = stop(&fx, &clock, SESSION);
        assert!(
            matches!(
                decision,
                StopDecision::Block(StopBlock::Receipt(ClaimReceipt::ScheduleBlocked(_)))
            ),
            "第 {} 次新触发编排门应拦停：{decision:?}",
            round + 1
        );
    }
    {
        let guard = lock(&fx.shared);
        ScheduleLog::new(&guard, &clock)
            .update_chain(
                PROJECT_KEY,
                None,
                &ScheduleUpdate {
                    append: vec!["extra-9".to_owned()],
                    remove: vec![],
                },
            )
            .expect("update chain");
    }
    assert_eq!(
        stop(&fx, &clock, SESSION),
        StopDecision::Allow,
        "无新进展连续拦停达 8 次后强制放行"
    );
    {
        let guard = lock(&fx.shared);
        assert_eq!(event_count(&guard, "run", "run.non_progress_stop"), 8);
        ScheduleLog::new(&guard, &clock)
            .stop_chain(PROJECT_KEY, None, "测试开闸", false)
            .expect("stop chain");
    }
    let decision = stop(&fx, &clock, SESSION);
    let StopDecision::Block(StopBlock::Receipt(ClaimReceipt::Claimed(claimed))) = decision else {
        panic!("新领取推进后应恢复拦停：{decision:?}");
    };
    assert_ne!(claimed.local_id, first.local_id, "领取剩余任务");
    {
        let guard = lock(&fx.shared);
        ScheduleLog::new(&guard, &clock)
            .create_chain(PROJECT_KEY, &["chain-head".to_owned(), SLUG.to_owned()])
            .expect("re-create chain");
    }
    let decision = stop(&fx, &clock, SESSION);
    assert!(
        matches!(
            decision,
            StopDecision::Block(StopBlock::Receipt(ClaimReceipt::ScheduleBlocked(_)))
        ),
        "推进清零后新触发可再次拦停：{decision:?}"
    );
    let guard = lock(&fx.shared);
    let claimed_seqs = event_seqs(&guard, "attempt", "attempt.claimed");
    let stop_seqs = event_seqs(&guard, "run", "run.non_progress_stop");
    assert_eq!(stop_seqs.len(), 9);
    assert!(
        stop_seqs[8] > claimed_seqs[1],
        "跨流归并：新领取后的拦停计数从零起算"
    );
}

#[test]
fn dispatch_timeout_marks_stalled_then_release_and_reclaim() {
    let fx = fixture();
    let clock = fixed_clock();
    add_tasks(&fx, &clock, 1);
    claim(&fx, &clock, SESSION);
    let late = clock_at("2026-06-01T12:00:00.000Z");
    let decision = stop(&fx, &late, SESSION);
    let StopDecision::Block(StopBlock::Receipt(ClaimReceipt::Claimed(claimed))) = decision else {
        panic!("退回后应重新领出并拦停：{decision:?}");
    };
    assert_eq!(claimed.attempt_seq, 2, "退回后同任务第二次尝试");
    let guard = lock(&fx.shared);
    let stalled = payload_json(&guard, "attempt", "attempt.stalled");
    assert_eq!(stalled.len(), 1, "{stalled:?}");
    let payload: serde_json::Value = serde_json::from_str(&stalled[0]).expect("json");
    assert_eq!(payload["kind"], "dispatch_timeout");
    assert_eq!(event_count(&guard, "attempt", "attempt.released"), 1);
    assert_eq!(task_status_of(&guard, "1.1"), "in_progress");
}

#[test]
fn agy_session_keeps_stepping_across_tasks_despite_continuation() {
    let fx = fixture();
    let clock = fixed_clock();
    add_tasks(&fx, &clock, 3);
    let first = claim(&fx, &clock, AGY_SESSION);
    settle(&fx, &clock, AGY_SESSION, &first.local_id);
    for _ in 0..2 {
        let decision = stop(&fx, &clock, AGY_SESSION);
        let StopDecision::Block(StopBlock::Receipt(ClaimReceipt::Claimed(claimed))) = decision
        else {
            panic!("有新推进时续接不截断：{decision:?}");
        };
        let local_id = claimed.local_id.clone();
        settle(&fx, &clock, AGY_SESSION, &local_id);
    }
    let decision = stop(&fx, &clock, AGY_SESSION);
    assert!(
        matches!(
            decision,
            StopDecision::Block(StopBlock::Receipt(ClaimReceipt::NoClaimableTasks { .. }))
        ),
        "收尾拦停一次：{decision:?}"
    );
    assert_eq!(stop(&fx, &clock, AGY_SESSION), StopDecision::Allow);
    let guard = lock(&fx.shared);
    assert_eq!(event_count(&guard, "attempt", "attempt.claimed"), 3);
}

#[test]
fn agy_worker_session_stop_goes_through_worker_end_semantics() {
    let fx = fixture();
    let clock = fixed_clock();
    add_tasks(&fx, &clock, 1);
    let claimed = claim(&fx, &clock, AGY_SESSION);
    let worker_session = "agy:conv-worker";
    {
        let guard = lock(&fx.shared);
        forge_dispatch::hooks::worker_start(
            &guard,
            &clock,
            &forge_dispatch::hooks::WorkerStartInput {
                session_id: AGY_SESSION,
                agent_id: worker_session,
                agent_type: Some(forge_dispatch::brief::GENERIC_WORKER),
                worker_core: "恒定纪律",
            },
        )
        .expect("worker start");
    }
    let decision = stop_worker(&fx, &clock, AGY_SESSION, worker_session);
    let StopDecision::Block(StopBlock::Text(reason)) = decision else {
        panic!("worker 会话 Stop 走 worker 结束语义拦停一次：{decision:?}");
    };
    assert!(reason.contains("submit_task"), "{reason}");
    assert!(
        reason.contains(&format!("{SLUG}/{}", claimed.local_id)),
        "{reason}"
    );
    let decision = stop_worker(&fx, &clock, AGY_SESSION, worker_session);
    assert_eq!(decision, StopDecision::Allow, "第二次放行");
    let guard = lock(&fx.shared);
    assert_eq!(event_count(&guard, "attempt", "attempt.submit_reminded"), 1);
    let stopped = payload_json(&guard, "attempt", "attempt.worker_stopped");
    assert_eq!(stopped.len(), 1, "{stopped:?}");
    let payload: serde_json::Value = serde_json::from_str(&stopped[0]).expect("json");
    assert_eq!(payload["settled"], false);
    assert_eq!(payload["exited_without_submit"], true);
}

#[test]
fn agy_worker_without_root_conversation_id_is_blocked_via_transcript_task_id() {
    let fx = fixture();
    let clock = fixed_clock();
    add_tasks(&fx, &clock, 1);
    let claimed = claim(&fx, &clock, AGY_SESSION);
    let root = fx.db_path.parent().expect("db dir");
    let paths = forge_dispatch::hooks::DispatchPaths {
        project_key: PROJECT_KEY.to_owned(),
        project_root: root.join("project"),
        forge_home: root.join("forge-home"),
    };
    let worker_transcript = root.join("worker-transcript.jsonl");
    std::fs::write(
        &worker_transcript,
        format!(
            "{{\"step_index\":0,\"content\":\"- TASK_KEY: {SLUG}/{}\\n完成实现并提交\"}}\n",
            claimed.local_id
        ),
    )
    .expect("write worker transcript");
    let decision = {
        let mut guard = lock(&fx.shared);
        hook_stop(
            &mut guard,
            &clock,
            &StopSession {
                session_id: "agy:conv-child-no-root",
                agent_id: "agy:conv-child-no-root",
                agent: "agy",
                is_worker: false,
                paths: Some(&paths),
                transcript_path: Some(worker_transcript.to_str().expect("utf8 path")),
            },
        )
        .expect("hook stop")
    };
    let StopDecision::Block(StopBlock::Text(reason)) = decision else {
        panic!("无 rootConversationId 的 Agy worker 应经 transcript TASK_KEY 拦停：{decision:?}");
    };
    assert!(reason.contains("submit_task"), "{reason}");
    assert!(
        reason.contains(&format!("{SLUG}/{}", claimed.local_id)),
        "{reason}"
    );

    let normal_transcript = root.join("normal-transcript.jsonl");
    std::fs::write(
        &normal_transcript,
        "{\"step_index\":0,\"content\":\"普通对话，不含任务标识\"}\n",
    )
    .expect("write normal transcript");
    let normal_decision = {
        let mut guard = lock(&fx.shared);
        hook_stop(
            &mut guard,
            &clock,
            &StopSession {
                session_id: "agy:conv-normal",
                agent_id: "agy:conv-normal",
                agent: "agy",
                is_worker: false,
                paths: Some(&paths),
                transcript_path: Some(normal_transcript.to_str().expect("utf8 path")),
            },
        )
        .expect("normal hook stop")
    };
    assert_eq!(normal_decision, StopDecision::Allow, "普通对话应放行");
}

fn add_task_in(
    conn: &rusqlite::Connection,
    clock: &FixedClock,
    slug: &str,
) -> forge_task::add::AddTaskResult {
    forge_task::add::add_task(
        conn,
        clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug,
            title: "stop 切片任务",
            brief: Some("stop 切片简报正文"),
            acceptance_criteria_json: Some(r#"["判据一"]"#),
            priority: Some("P0"),
            tiers_json: Some(r#"["internal-api"]"#),
            scope_json: Some(r#"{"created":["a.rs"],"modified":[]}"#),
            context_json: Some(r#"{"DOMAIN":"stop-spec"}"#),
            depends_on: &[],
            source_task: None,
            block_source: false,
        },
    )
    .expect("add fixture task")
}

fn event_count_in(
    conn: &rusqlite::Connection,
    slug: &str,
    stream: &str,
    event_type: &str,
) -> usize {
    let mut statement = conn
        .prepare(
            "SELECT seq FROM dispatch_events \
             WHERE project_key = ?1 AND stream = ?2 AND slug = ?3 AND event_type = ?4 ORDER BY seq",
        )
        .expect("prepare");
    let rows = statement
        .query_map(params![PROJECT_KEY, stream, slug, event_type], |row| {
            row.get::<_, i64>(0)
        })
        .expect("query");
    rows.collect::<Result<Vec<_>, _>>().expect("rows").len()
}

#[test]
fn node_done_switches_to_chain_head_detaches_old_run_and_claims_next() {
    let fx = fixture();
    let clock = fixed_clock();
    let next_slug = "next-chain-head";
    {
        let guard = lock(&fx.shared);
        add_task_in(&guard, &clock, SLUG);
        add_task_in(&guard, &clock, next_slug);
        ScheduleLog::new(&guard, &clock)
            .create_chain(PROJECT_KEY, &[SLUG.to_owned(), next_slug.to_owned()])
            .expect("create chain");
    }
    let first = claim(&fx, &clock, SESSION);
    settle(&fx, &clock, SESSION, &first.local_id);
    {
        let guard = lock(&fx.shared);
        ScheduleLog::new(&guard, &clock)
            .mark_node_done(PROJECT_KEY, SLUG)
            .expect("mark node done");
    }

    let decision = stop(&fx, &clock, SESSION);
    let StopDecision::Block(StopBlock::Receipt(ClaimReceipt::Claimed(claimed))) = decision else {
        panic!("node_done 后应切至新链头并领出任务：{decision:?}");
    };
    assert_eq!(claimed.slug, next_slug);

    let guard = lock(&fx.shared);
    assert_eq!(
        event_count_in(&guard, SLUG, "run", "run.driver_detached"),
        1,
        "旧容器应写入 run.driver_detached 解除旧绑定"
    );
    let binding = forge_dispatch::runs::active_binding(&guard, &clock, SESSION)
        .expect("active binding")
        .expect("bound to next head");
    assert_eq!(binding.slug, next_slug);
}

#[test]
fn node_done_switches_to_unopened_chain_head_awaiting_human_and_dedups_by_head_slug() {
    let fx = fixture();
    let clock = fixed_clock();
    let next_slug = "next-awaiting-head";
    let next_task = {
        let guard = lock(&fx.shared);
        add_task_in(&guard, &clock, SLUG);
        let task = add_task_in(&guard, &clock, next_slug);
        ScheduleLog::new(&guard, &clock)
            .create_chain(PROJECT_KEY, &[SLUG.to_owned(), next_slug.to_owned()])
            .expect("create chain");
        task
    };
    let first = claim(&fx, &clock, SESSION);
    settle(&fx, &clock, SESSION, &first.local_id);
    {
        let guard = lock(&fx.shared);
        transition_via_tool(
            &guard,
            &clock,
            &TransitionInput {
                project_key: PROJECT_KEY,
                task_id: &next_task.task_id,
                to_status: TaskStatus::Blocked,
                reason: "新链头受阻",
            },
        )
        .expect("block next task");
        open_escalation(
            &guard,
            &clock,
            &EscalationOpenInput {
                project_key: PROJECT_KEY,
                slug: next_slug,
                kind: "escalated",
                task_id: &next_task.task_id,
                local_id: &next_task.local_id,
                detail: "新链头待裁决",
                session_id: None,
            },
        )
        .expect("open escalation on next head");
        ScheduleLog::new(&guard, &clock)
            .mark_node_done(PROJECT_KEY, SLUG)
            .expect("mark node done");
    }

    let decision = stop(&fx, &clock, SESSION);
    let StopDecision::Block(StopBlock::Receipt(ClaimReceipt::AwaitingHuman { items })) = decision
    else {
        panic!("未开 run 的新链头存在待裁决时应首次通报拦停：{decision:?}");
    };
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0].task_key,
        format!("{next_slug}/{}", next_task.local_id)
    );
    {
        let guard = lock(&fx.shared);
        assert_eq!(
            event_count_in(&guard, SLUG, "run", "run.driver_detached"),
            1
        );
        assert_eq!(
            event_count_in(&guard, next_slug, "run", "run.non_progress_stop"),
            1
        );
        assert_eq!(
            event_count_in(&guard, SLUG, "run", "run.non_progress_stop"),
            0
        );
    }
    assert_eq!(
        stop(&fx, &clock, SESSION),
        StopDecision::Allow,
        "已通报后再次停止应放行"
    );
}

#[test]
fn node_done_with_empty_chain_head_allows_with_diagnostic_and_skips_claim() {
    let fx = fixture();
    let clock = fixed_clock();
    let empty_head = "empty-chain-head";
    {
        let guard = lock(&fx.shared);
        add_task_in(&guard, &clock, SLUG);
        ScheduleLog::new(&guard, &clock)
            .create_chain(PROJECT_KEY, &[SLUG.to_owned(), empty_head.to_owned()])
            .expect("create chain");
    }
    let first = claim(&fx, &clock, SESSION);
    settle(&fx, &clock, SESSION, &first.local_id);
    {
        let guard = lock(&fx.shared);
        ScheduleLog::new(&guard, &clock)
            .mark_node_done(PROJECT_KEY, SLUG)
            .expect("mark node done");
    }

    let outcome = {
        let mut guard = lock(&fx.shared);
        hook_stop_with_diagnostics(
            &mut guard,
            &clock,
            &StopSession {
                session_id: SESSION,
                agent_id: SESSION,
                agent: "claude-code",
                is_worker: false,
                paths: None,
                transcript_path: None,
            },
        )
        .expect("hook stop with diagnostics")
    };
    assert_eq!(outcome.decision, StopDecision::Allow);
    assert_eq!(
        outcome.diagnostics,
        vec![format!("链头 {empty_head} 未拆解")]
    );

    let guard = lock(&fx.shared);
    assert_eq!(
        event_count_in(&guard, SLUG, "run", "run.driver_detached"),
        1,
        "旧容器应写入 run.driver_detached 解除旧绑定"
    );
    assert_eq!(
        event_count_in(&guard, empty_head, "run", "run.opened"),
        0,
        "空链头不应调用 claim_step"
    );
    assert_eq!(
        event_count_in(&guard, empty_head, "run", "run.ended"),
        0,
        "空链头不应写入 run.ended"
    );
    assert!(
        forge_dispatch::runs::active_binding(&guard, &clock, SESSION)
            .expect("active binding")
            .is_none()
    );
}
