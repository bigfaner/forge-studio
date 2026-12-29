//! 目标 3/4 切片（hook 内核）：派发支路四重校验与首条 prompt 改写、worker-start 恒定
//! 纪律注入与尝试绑定、worker-stop 只拦一次、执行超时告警。夹具经公开写径产生。
#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]
#![expect(clippy::panic, reason = "集成测试断言失败以 panic 表达")]

mod support;

use std::path::PathBuf;
use std::sync::Arc;

use forge_dispatch::brief::{GENERIC_WORKER, TRIAGE_ANALYST};
use forge_dispatch::claim::{ClaimReceipt, ClaimStepInput, claim_step};
use forge_dispatch::events::{DispatchAppend, EventLog, EventType};
use forge_dispatch::hooks::{
    DISPATCH_BRIEF_FILE_NAME, DispatchPaths, DispatchTool, MERGED_CONTEXT_INLINE_LIMIT,
    MergedWorkerStartInput, PreToolUseDispatch, PreToolUseOutcome, TRIAGE_PROMPT_FILE_NAME,
    WorkerStartInput, WorkerStartOutcome, WorkerStopInput, WorkerStopOutcome,
    pre_tool_use_dispatch, worker_start, worker_start_merged, worker_stop,
};
use forge_dispatch::stop::{StopDecision, StopSession, hook_stop};
use forge_task::add::AddTaskInput;
use forge_task::machines::TaskAction;
use forge_task::submit::{SubmitInput, SubmitResult, submit_with_hook};
use forge_task::transition::{TransitionInput, transition_programmatic};
use rusqlite::params;
use support::{FixedClock, PROJECT_KEY, fixed_clock, open_forge_db};

const SLUG: &str = "hook-spec";
const SESSION: &str = "claude-code:session-09";
const OTHER_SESSION: &str = "claude-code:session-other";
const LOCAL_ID: &str = "1.1";

const WORKER_CORE: &str = "## 核心纪律\n\n### 1. 执行骨架\nsubmit_task 收尾义务（测试常量正文）";

/// 失败执行器替身（design 测试缝：git 经命令执行器接口注入）：分支校验按校验失败收敛，
/// 测试进程内不起真实 git 子进程。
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
    paths: DispatchPaths,
}

fn fixture() -> Fixture {
    let dir =
        std::env::temp_dir().join(format!("forge-hooks-fx-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(dir.join("project")).expect("project root");
    std::fs::create_dir_all(dir.join("forge-home")).expect("forge home");
    let db_path = dir.join("forge.db");
    let shared = open_forge_db(&db_path);
    Fixture {
        paths: DispatchPaths {
            project_key: PROJECT_KEY.to_owned(),
            project_root: dir.join("project"),
            forge_home: dir.join("forge-home"),
        },
        db_path,
        shared,
    }
}

fn add_task(conn: &rusqlite::Connection, clock: &FixedClock) -> forge_task::add::AddTaskResult {
    forge_task::add::add_task(
        conn,
        clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title: "hook 切片任务",
            brief: Some("hook 切片简报正文"),
            acceptance_criteria_json: Some(r#"["判据一"]"#),
            priority: Some("P0"),
            tiers_json: Some(r#"["internal-api"]"#),
            scope_json: Some(r#"{"created":["a.rs"],"modified":[]}"#),
            context_json: Some(r#"{"DOMAIN":"hook-spec"}"#),
            depends_on: &[],
            source_task: None,
            block_source: false,
        },
    )
    .expect("add fixture task")
}

/// 步进领取：处置待提交等非领取回执也允许（triage 场景夹具），断言回执种类由用例自定。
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

fn claimed(
    fx: &Fixture,
    clock: &FixedClock,
    session: &str,
) -> forge_dispatch::claim::ClaimedReceipt {
    match claim_step_of(fx, clock, session) {
        ClaimReceipt::Claimed(claimed) => claimed,
        other => panic!("expected Claimed, got {other:?}"),
    }
}

/// 程序面受阻转移（SubmitTask 动作面；无修复卡派生，到达处置待提交候选态）。
fn block_via_program(fx: &Fixture, clock: &FixedClock, task_id: &str) {
    let guard = lock(&fx.shared);
    transition_programmatic(
        &guard,
        clock,
        &TransitionInput {
            project_key: PROJECT_KEY,
            task_id,
            to_status: forge_task::machines::TaskStatus::Blocked,
            reason: "hook 切片受阻",
        },
        TaskAction::SubmitTask,
    )
    .expect("program block transition");
}

/// 成功结算走 dispatch SettleHook 正式写径（`attempt.settled` 由它落）。
fn settle(fx: &Fixture, clock: &FixedClock, local_id: &str) {
    std::fs::write(fx.paths.project_root.join("evidence.log"), "evidence").expect("evidence file");
    let mut guard = lock(&fx.shared);
    let hook = forge_dispatch::settle::settle_hook(
        forge_dispatch::settle::SettleContext::with_clock_and_runner(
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
            fx.paths.project_root.clone(),
            forge_dispatch::settle::shared_conn_factory(fx.db_path.clone()),
        ),
    );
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
            summary: Some("hook 切片结算"),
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
            checkout_root: Some(fx.paths.project_root.to_string_lossy().as_ref()),
            session_id: Some(SESSION),
            key_decisions: &[],
            notes: None,
        },
        Some(&hook),
    )
    .expect("submit with hook");
}

fn payloads(conn: &rusqlite::Connection, stream: &str, event_type: &str) -> Vec<String> {
    let mut statement = conn
        .prepare("SELECT payload_json FROM dispatch_events WHERE project_key = ?1 AND stream = ?2 AND slug = ?3 AND event_type = ?4 ORDER BY seq")
        .expect("prepare");
    let rows = statement
        .query_map(params![PROJECT_KEY, stream, SLUG, event_type], |row| {
            row.get::<_, String>(0)
        })
        .expect("query");
    rows.collect::<Result<Vec<_>, _>>().expect("rows")
}

fn claude_tool(prompt: &str, subagent_type: &str) -> DispatchTool {
    DispatchTool::Claude {
        input: serde_json::json!({
            "prompt": prompt,
            "description": "派发 worker",
            "subagent_type": subagent_type,
            "run_in_background": false,
        })
        .as_object()
        .expect("object")
        .clone(),
    }
}

fn dispatch(
    fx: &Fixture,
    clock: &FixedClock,
    session: &str,
    from_main: bool,
    tool: DispatchTool,
) -> Result<PreToolUseOutcome, forge_dispatch::errors::DispatchError> {
    let guard = lock(&fx.shared);
    pre_tool_use_dispatch(
        &guard,
        clock,
        &PreToolUseDispatch {
            session_id: session,
            from_main_session: from_main,
            paths: &fx.paths,
            validity_domain: "head-sha",
            tool,
        },
    )
}

fn start_worker(
    fx: &Fixture,
    clock: &FixedClock,
    session: &str,
    agent_id: &str,
    agent_type: Option<&str>,
) -> WorkerStartOutcome {
    let guard = lock(&fx.shared);
    worker_start(
        &guard,
        clock,
        &WorkerStartInput {
            session_id: session,
            agent_id,
            agent_type,
            worker_core: WORKER_CORE,
        },
    )
    .expect("worker start")
}

fn stop_worker(
    fx: &Fixture,
    clock: &FixedClock,
    session: &str,
    agent_id: &str,
    transcript_path: Option<&str>,
) -> WorkerStopOutcome {
    let guard = lock(&fx.shared);
    worker_stop(
        &guard,
        clock,
        &WorkerStopInput {
            session_id: session,
            agent_id,
            paths: Some(&fx.paths),
            transcript_path,
        },
    )
    .expect("worker stop")
}

const PLACEHOLDER: &str = "forge-dispatch: kind=task; slug=hook-spec; local_id=1.1";

#[test]
fn claude_task_dispatch_rewrites_prompt_and_keeps_unchanged_fields() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    let claimed = claimed(&fx, &clock, SESSION);
    let outcome = dispatch(
        &fx,
        &clock,
        SESSION,
        true,
        claude_tool(PLACEHOLDER, GENERIC_WORKER),
    )
    .expect("dispatch");
    let PreToolUseOutcome::Rewrite(updated) = outcome else {
        panic!("应改写首条 prompt：{outcome:?}");
    };
    assert_eq!(updated["subagent_type"], GENERIC_WORKER);
    assert_eq!(updated["run_in_background"], false, "未改字段保留");
    assert_eq!(updated["description"], "派发 worker");
    let prompt = updated["prompt"].as_str().expect("prompt");
    assert!(
        prompt.contains(&format!("TASK_KEY: {SLUG}/{LOCAL_ID}")),
        "{prompt}"
    );
    assert!(
        !prompt.contains(&claimed.task_id),
        "task_id 是内部键，不进简报"
    );
    assert!(
        prompt.contains(fx.paths.project_root.to_string_lossy().as_ref()),
        "PROJECT_ROOT 绝对路径：{prompt}"
    );
    assert!(prompt.contains("hook 切片简报正文"), "{prompt}");
    assert!(prompt.contains("- 判据一"), "{prompt}");
    assert!(prompt.contains("## 质量门禁"), "{prompt}");
    assert!(
        prompt.contains("受影响包的类型检查"),
        "中档共用门禁：{prompt}"
    );
    assert!(!prompt.contains('{'), "零占位变量：{prompt}");
    let task_dir = fx.paths.task_dir(SLUG, LOCAL_ID).expect("task dir");
    assert!(
        prompt.contains(task_dir.to_string_lossy().as_ref()),
        "TASK_DIR 绝对路径：{prompt}"
    );
}

#[test]
fn dispatch_without_placeholder_or_from_subagent_passes_through() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    claimed(&fx, &clock, SESSION);
    let outcome = dispatch(
        &fx,
        &clock,
        SESSION,
        true,
        claude_tool("探索一下规格", "Explore"),
    )
    .expect("dispatch");
    assert_eq!(outcome, PreToolUseOutcome::Pass);
    let outcome = dispatch(
        &fx,
        &clock,
        SESSION,
        false,
        claude_tool(PLACEHOLDER, GENERIC_WORKER),
    )
    .expect("dispatch");
    assert_eq!(outcome, PreToolUseOutcome::Pass, "子代理嵌套派发放行");
    let guard = lock(&fx.shared);
    assert!(
        payloads(&guard, "attempt", "attempt.expected_type").is_empty(),
        "未携带占位不落 expected_type"
    );
}

#[test]
fn prefixed_dispatch_with_reconciliation_or_type_failure_is_denied() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    claimed(&fx, &clock, SESSION);
    let outcome = dispatch(
        &fx,
        &clock,
        OTHER_SESSION,
        true,
        claude_tool(PLACEHOLDER, GENERIC_WORKER),
    )
    .expect("dispatch");
    let PreToolUseOutcome::Deny(reason) = outcome else {
        panic!("越会话派发应拒绝：{outcome:?}");
    };
    assert!(reason.contains("活跃驱动"), "{reason}");
    let outcome = dispatch(
        &fx,
        &clock,
        SESSION,
        true,
        claude_tool(PLACEHOLDER, "not-the-expert"),
    )
    .expect("dispatch");
    let PreToolUseOutcome::Deny(reason) = outcome else {
        panic!("类型不匹配应拒绝：{outcome:?}");
    };
    assert!(reason.contains("专家"), "{reason}");
    let guard = lock(&fx.shared);
    assert!(
        payloads(&guard, "attempt", "attempt.expected_type").is_empty(),
        "拒绝路径零落事件"
    );
    assert!(
        payloads(&guard, "triage", "triage.analyst_dispatched").is_empty(),
        "拒绝路径零落事件"
    );
}

#[test]
fn worker_start_injects_constant_discipline_and_binds_once() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    claimed(&fx, &clock, SESSION);
    let first = start_worker(&fx, &clock, SESSION, "agent-a", Some(GENERIC_WORKER));
    assert_eq!(first.inject.as_deref(), Some(WORKER_CORE), "注入恒定纪律");
    assert_eq!(first.diagnostics, [] as [String; 0]);
    {
        let guard = lock(&fx.shared);
        let started = payloads(&guard, "attempt", "attempt.worker_started");
        assert_eq!(started.len(), 1, "{started:?}");
        let payload: serde_json::Value = serde_json::from_str(&started[0]).expect("json");
        assert_eq!(payload["worker_agent_id"], "agent-a");
        assert_eq!(payload["agent_type"], GENERIC_WORKER);
        assert_eq!(payload["matched_generic"], true);
    }
    let second = start_worker(&fx, &clock, SESSION, "agent-a", Some(GENERIC_WORKER));
    assert_eq!(
        second.inject.as_deref(),
        Some(WORKER_CORE),
        "同一尝试两次启动返回相同注入内容"
    );
    let guard = lock(&fx.shared);
    assert_eq!(
        payloads(&guard, "attempt", "attempt.worker_started").len(),
        1,
        "重复启动幂等不重复落事件"
    );
}

#[test]
fn worker_start_mismatch_records_deviation_and_triage_analyst_passes() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    let claimed = claimed(&fx, &clock, SESSION);
    let outcome = start_worker(&fx, &clock, SESSION, "agent-x", Some("someone-else"));
    assert_eq!(outcome.inject, None, "类型不匹配不注入纪律");
    {
        let guard = lock(&fx.shared);
        let mismatches = payloads(&guard, "attempt", "attempt.agent_type_mismatch");
        assert_eq!(mismatches.len(), 1, "{mismatches:?}");
        let payload: serde_json::Value = serde_json::from_str(&mismatches[0]).expect("json");
        assert_eq!(payload["task_id"], claimed.task_id);
        assert_eq!(payload["actual_agent_type"], "someone-else");
    }

    block_via_program(&fx, &clock, &claimed.task_id);
    claim_step_of(&fx, &clock, SESSION);
    let outcome = start_worker(&fx, &clock, SESSION, "agent-t", Some(TRIAGE_ANALYST));
    assert_eq!(outcome.inject, None);
    let guard = lock(&fx.shared);
    assert_eq!(
        payloads(&guard, "attempt", "attempt.agent_type_mismatch").len(),
        1,
        "处置待提交时启动 triage-analyst 直接放行、不记偏差"
    );
}

#[test]
fn worker_start_falls_back_to_attempt_stream_without_active_binding() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    claimed(&fx, &clock, SESSION);
    let first = start_worker(&fx, &clock, SESSION, "agent-b", Some(GENERIC_WORKER));
    assert_eq!(first.inject.as_deref(), Some(WORKER_CORE), "绑定态启动注入");
    {
        let guard = lock(&fx.shared);
        forge_dispatch::runs::stop_task_loop(&guard, &clock, SESSION).expect("detach");
    }
    let outcome = start_worker(&fx, &clock, SESSION, "agent-b", Some(GENERIC_WORKER));
    assert_eq!(
        outcome.inject.as_deref(),
        Some(WORKER_CORE),
        "解绑后压缩重注不丢（(session_id, agent_id) 回落 attempt 流）"
    );
}

#[test]
fn worker_stop_blocks_once_then_records_unsettled_exit() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    claimed(&fx, &clock, SESSION);
    start_worker(&fx, &clock, SESSION, "agent-c", Some(GENERIC_WORKER));
    let first = stop_worker(&fx, &clock, SESSION, "agent-c", None);
    let WorkerStopOutcome::Block(reason) = first else {
        panic!("首次未结算停止应拦停：{first:?}");
    };
    assert!(reason.contains(&format!("{SLUG}/{LOCAL_ID}")), "{reason}");
    assert!(reason.contains("submit_task"), "{reason}");
    let second = stop_worker(&fx, &clock, SESSION, "agent-c", None);
    assert_eq!(second, WorkerStopOutcome::Pass, "第二次放行");
    let guard = lock(&fx.shared);
    let stopped = payloads(&guard, "attempt", "attempt.worker_stopped");
    assert_eq!(stopped.len(), 1, "{stopped:?}");
    let payload: serde_json::Value = serde_json::from_str(&stopped[0]).expect("json");
    assert_eq!(payload["settled"], false);
    assert_eq!(payload["exited_without_submit"], true);
    assert_eq!(
        payloads(&guard, "attempt", "attempt.submit_reminded").len(),
        1
    );
}

#[test]
fn worker_stop_settled_passes_and_foreign_worker_returns_empty() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    claimed(&fx, &clock, SESSION);
    start_worker(&fx, &clock, SESSION, "agent-d", Some(GENERIC_WORKER));
    settle(&fx, &clock, LOCAL_ID);
    let outcome = stop_worker(&fx, &clock, SESSION, "agent-d", None);
    assert_eq!(outcome, WorkerStopOutcome::Pass, "已结算放行");
    {
        let guard = lock(&fx.shared);
        let stopped = payloads(&guard, "attempt", "attempt.worker_stopped");
        assert_eq!(stopped.len(), 1, "{stopped:?}");
        let payload: serde_json::Value = serde_json::from_str(&stopped[0]).expect("json");
        assert_eq!(payload["settled"], true);
        assert_eq!(payload["exited_without_submit"], false);
    }
    let outcome = stop_worker(&fx, &clock, SESSION, "agent-unknown", None);
    assert_eq!(outcome, WorkerStopOutcome::Pass, "不属于任何尝试返回空");
}

#[test]
fn worker_stop_locates_via_transcript_task_id() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    claimed(&fx, &clock, SESSION);
    start_worker(&fx, &clock, OTHER_SESSION, "agent-e", Some(GENERIC_WORKER));
    let transcript = fx.paths.project_root.join("t.jsonl");
    std::fs::write(
        &transcript,
        concat!(
            r##"{"type":"user","message":{"content":[{"type":"text","text":"# hook 内核：TASK_KEY: hook-spec/1.1\n## 验收条件"}]}}"##,
            "\n"
        ),
    )
    .expect("transcript");
    let outcome = stop_worker(
        &fx,
        &clock,
        OTHER_SESSION,
        "agent-e",
        Some(transcript.to_string_lossy().as_ref()),
    );
    let WorkerStopOutcome::Block(reason) = outcome else {
        panic!("transcript 反查命中应拦停：{outcome:?}");
    };
    assert!(reason.contains(&format!("{SLUG}/{LOCAL_ID}")), "{reason}");
}

#[test]
fn execution_over_threshold_marks_stalled_without_changing_task_status() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    claimed(&fx, &clock, SESSION);
    start_worker(&fx, &clock, SESSION, "agent-f", Some(GENERIC_WORKER));
    let late = clock_at("2026-06-01T13:30:00.000Z");
    start_worker(&fx, &late, SESSION, "agent-f", Some(GENERIC_WORKER));
    let guard = lock(&fx.shared);
    let stalled = payloads(&guard, "attempt", "attempt.stalled");
    assert_eq!(stalled.len(), 1, "{stalled:?}");
    let payload: serde_json::Value = serde_json::from_str(&stalled[0]).expect("json");
    assert_eq!(payload["kind"], "execution_timeout");
    let status: String = guard
        .query_row(
            "SELECT task_status FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3",
            params![PROJECT_KEY, SLUG, LOCAL_ID],
            |row| row.get(0),
        )
        .expect("status");
    assert_eq!(status, "in_progress", "超时告警不改任务状态");
}

#[test]
fn agy_dispatch_records_expected_type_and_rewrites_prompt() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    claimed(&fx, &clock, SESSION);
    let tool = DispatchTool::Agy {
        input: serde_json::json!({
            "Prompt": PLACEHOLDER,
            "Role": "worker",
            "TypeName": GENERIC_WORKER,
            "Workspace": "inherit"
        })
        .as_object()
        .expect("object")
        .clone(),
    };
    let outcome = dispatch(&fx, &clock, SESSION, true, tool).expect("dispatch");
    let PreToolUseOutcome::Rewrite(overwrite) = outcome else {
        panic!("应改写：{outcome:?}");
    };
    assert_eq!(overwrite.len(), 1, "顶层浅合并只覆写 Prompt：{overwrite:?}");
    let prompt = overwrite["Prompt"].as_str().expect("prompt");
    assert!(
        !prompt.contains("## 核心纪律"),
        "Agy 首条 Prompt 保持纯任务简报"
    );
    assert!(prompt.contains("TASK_KEY: "), "Prompt 改写为任务简报");
    let guard = lock(&fx.shared);
    let expected = payloads(&guard, "attempt", "attempt.expected_type");
    assert_eq!(expected.len(), 1, "恰记一行期望类型：{expected:?}");
    let payload: serde_json::Value = serde_json::from_str(&expected[0]).expect("json");
    assert_eq!(payload["expected_types"][0], GENERIC_WORKER);
    drop(guard);

    let started = start_worker(&fx, &clock, SESSION, "agy:child-1", None);
    assert_eq!(
        started.inject.as_deref(),
        Some(WORKER_CORE),
        "Agy SessionStart 无 TypeName 时凭 expected_type 绑定并注入 WORKER_CORE"
    );
    let unrelated = start_worker(&fx, &clock, SESSION, "agy:child-unrelated", None);
    assert_eq!(
        unrelated.inject, None,
        "无待启动 expected_type 尝试的非任务子代理不注入纪律"
    );
    let guard = lock(&fx.shared);
    let ws = payloads(&guard, "attempt", "attempt.worker_started");
    assert_eq!(ws.len(), 1, "恰绑一次 worker_started：{ws:?}");
    let ws_payload: serde_json::Value = serde_json::from_str(&ws[0]).expect("json");
    assert_eq!(ws_payload["worker_agent_id"], "agy:child-1");
    assert_eq!(ws_payload["agent_type"], GENERIC_WORKER);
    assert_eq!(
        payloads(&guard, "attempt", "attempt.agent_type_mismatch").len(),
        0,
        "非任务子代理不应误记类型偏离"
    );
}

#[test]
fn agy_dispatch_supports_subagents_array_batch_shape() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    claimed(&fx, &clock, SESSION);
    let tool = DispatchTool::Agy {
        input: serde_json::json!({
            "Subagents": [
                { "Prompt": PLACEHOLDER, "Role": "worker", "TypeName": GENERIC_WORKER, "Workspace": "w" },
                { "Prompt": "普通说明", "Role": "reviewer", "TypeName": "reviewer" }
            ]
        })
        .as_object()
        .expect("object")
        .clone(),
    };
    let outcome = dispatch(&fx, &clock, SESSION, true, tool).expect("dispatch");
    let PreToolUseOutcome::Rewrite(overwrite) = outcome else {
        panic!("应改写：{outcome:?}");
    };
    let subagents = overwrite["Subagents"].as_array().expect("array");
    assert_eq!(subagents.len(), 2, "保留数组内每项未改字段");
    assert_eq!(subagents[0]["TypeName"], GENERIC_WORKER);
    assert_eq!(subagents[0]["Workspace"], "w");
    assert!(
        subagents[0]["Prompt"]
            .as_str()
            .expect("prompt")
            .contains("TASK_KEY: "),
        "首条 Prompt 改写为任务简报"
    );
    assert_eq!(subagents[1]["Prompt"], "普通说明", "无占位项原样保留");
}

#[test]
fn triage_dispatch_composes_prompt_and_records_analyst_dispatched_idempotently() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    {
        let claimed = claimed(&fx, &clock, SESSION);
        block_via_program(&fx, &clock, &claimed.task_id);
    }
    claim_step_of(&fx, &clock, SESSION);
    let placeholder = "forge-dispatch: kind=triage; slug=hook-spec; local_id=1.1";
    let tool = DispatchTool::Claude {
        input: serde_json::json!({
            "prompt": placeholder,
            "subagent_type": "triage-analyst",
        })
        .as_object()
        .expect("object")
        .clone(),
    };
    let outcome = dispatch(&fx, &clock, SESSION, true, tool.clone()).expect("dispatch");
    let PreToolUseOutcome::Rewrite(updated) = outcome else {
        panic!("处置派发应改写首条 prompt：{outcome:?}");
    };
    let prompt = updated["prompt"].as_str().expect("prompt");
    assert!(prompt.contains("决策规则"), "{prompt}");
    assert!(prompt.contains("hook 切片简报正文"), "{prompt}");
    assert!(prompt.contains("fix 链深"), "{prompt}");
    {
        let guard = lock(&fx.shared);
        assert_eq!(
            payloads(&guard, "triage", "triage.analyst_dispatched").len(),
            1,
            "同一次处置只记一行"
        );
    }
    let outcome = dispatch(&fx, &clock, SESSION, true, tool.clone()).expect("dispatch again");
    assert!(matches!(outcome, PreToolUseOutcome::Rewrite(_)));
    let guard = lock(&fx.shared);
    assert_eq!(
        payloads(&guard, "triage", "triage.analyst_dispatched").len(),
        1,
        "analyst_dispatched 幂等"
    );
}

#[test]
fn triage_dispatch_with_wrong_type_is_denied_without_writing() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    {
        let claimed = claimed(&fx, &clock, SESSION);
        block_via_program(&fx, &clock, &claimed.task_id);
    }
    claim_step_of(&fx, &clock, SESSION);
    let tool = DispatchTool::Claude {
        input: serde_json::json!({
            "prompt": "forge-dispatch: kind=triage; slug=hook-spec; local_id=1.1",
            "subagent_type": GENERIC_WORKER,
        })
        .as_object()
        .expect("object")
        .clone(),
    };
    let outcome = dispatch(&fx, &clock, SESSION, true, tool.clone()).expect("dispatch");
    let PreToolUseOutcome::Deny(reason) = outcome else {
        panic!("非 triage-analyst 应拒绝：{outcome:?}");
    };
    assert!(reason.contains("triage-analyst"), "{reason}");
    let guard = lock(&fx.shared);
    assert_eq!(
        payloads(&guard, "triage", "triage.analyst_dispatched"),
        [] as [String; 0]
    );
}

#[test]
fn reclaim_after_unsettled_exit_seals_stale_attempt_and_reconciles_exactly_one() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    let first = claimed(&fx, &clock, SESSION);
    start_worker(&fx, &clock, SESSION, "agent-x", Some(GENERIC_WORKER));
    let WorkerStopOutcome::Block(_) = stop_worker(&fx, &clock, SESSION, "agent-x", None) else {
        panic!("未结算首次应拦停");
    };
    assert_eq!(
        stop_worker(&fx, &clock, SESSION, "agent-x", None),
        WorkerStopOutcome::Pass,
        "第二次放行并标 exited_without_submit"
    );
    {
        let guard = lock(&fx.shared);
        transition_programmatic(
            &guard,
            &clock,
            &TransitionInput {
                project_key: PROJECT_KEY,
                task_id: &first.task_id,
                to_status: forge_task::machines::TaskStatus::Pending,
                reason: "worker 未结算退出，requeue 回 pending",
            },
            TaskAction::ReviseAndRequeue,
        )
        .expect("requeue transition");
    }
    let second = claimed(&fx, &clock, SESSION);
    assert_eq!(second.task_id, first.task_id, "同任务续接");
    assert_eq!(second.attempt_seq, 2);
    {
        let guard = lock(&fx.shared);
        let released = payloads(&guard, "attempt", "attempt.released");
        assert_eq!(released.len(), 1, "旧尝试恰封口一行：{released:?}");
        let payload: serde_json::Value = serde_json::from_str(&released[0]).expect("json");
        assert_eq!(payload["task_id"], first.task_id);
        assert_eq!(payload["reason"], "task_left_in_progress");
    }
    let outcome = dispatch(
        &fx,
        &clock,
        SESSION,
        true,
        claude_tool(PLACEHOLDER, GENERIC_WORKER),
    )
    .expect("重领后派发对账应恰命中一条在途尝试");
    assert!(
        matches!(outcome, PreToolUseOutcome::Rewrite(_)),
        "{outcome:?}"
    );
}

const CODEX_SESSION: &str = "codex:session-01";

#[cfg(test)]
fn add_task_with_brief(
    conn: &rusqlite::Connection,
    clock: &FixedClock,
    title: &str,
    brief: &str,
) -> forge_task::add::AddTaskResult {
    forge_task::add::add_task(
        conn,
        clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            title,
            brief: Some(brief),
            acceptance_criteria_json: Some(r#"["判据一"]"#),
            priority: Some("P0"),
            tiers_json: Some(r#"["internal-api"]"#),
            scope_json: Some(r#"{"created":["a.rs"],"modified":[]}"#),
            context_json: Some(r#"{"DOMAIN":"hook-spec"}"#),
            depends_on: &[],
            source_task: None,
            block_source: false,
        },
    )
    .expect("add task with brief")
}

#[cfg(test)]
fn start_merged(
    fx: &Fixture,
    clock: &FixedClock,
    session: &str,
    agent_id: &str,
    agent_type: Option<&str>,
    paths: Option<&DispatchPaths>,
) -> WorkerStartOutcome {
    let guard = lock(&fx.shared);
    worker_start_merged(
        &guard,
        clock,
        &MergedWorkerStartInput {
            session_id: session,
            agent_id,
            agent_type,
            worker_core: WORKER_CORE,
            paths,
            validity_domain: "test-sha",
        },
    )
    .expect("worker_start_merged")
}

#[cfg(test)]
fn claim_second_in_flight(fx: &Fixture, clock: &FixedClock, session: &str) {
    let mut guard = lock(&fx.shared);
    let pred = forge_dispatch::concurrency::concurrency_predicate(
        PROJECT_KEY.to_owned(),
        SLUG.to_owned(),
        2,
    );
    let claimed = forge_task::claim::claim(
        &mut guard,
        clock,
        &forge_task::claim::ClaimInput {
            project_key: PROJECT_KEY,
            slug: SLUG,
            local_id: None,
            session_id: session,
            predicate: Some(&pred),
        },
    )
    .expect("claim second");
    let run_id = forge_dispatch::runs::active_binding(&guard, clock, session)
        .expect("active binding")
        .expect("binding exists")
        .run_id;
    EventLog::new(&guard, clock)
        .append(&DispatchAppend {
            project_key: PROJECT_KEY.to_owned(),
            slug: Some(SLUG.to_owned()),
            event_type: EventType::AttemptClaimed,
            entity_id: Some(format!("attempt-{}", uuid::Uuid::new_v4().simple())),
            session_id: Some(session.to_owned()),
            payload: serde_json::json!({
                "run_id": run_id,
                "task_id": claimed.task_id,
                "local_id": claimed.local_id,
                "attempt_seq": 1,
                "expert": Option::<String>::None,
            }),
        })
        .expect("append second attempt");
}

#[cfg(test)]
fn has_tmp_files(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
}

#[test]
fn merged_start_8000_chars_inlines_and_8001_chars_writes_atomic_brief_file() {
    let clock = fixed_clock();
    let fx_base = fixture();
    {
        let guard = lock(&fx_base.shared);
        add_task_with_brief(&guard, &clock, "边界基准", "BASE");
    }
    claimed(&fx_base, &clock, CODEX_SESSION);
    let base_outcome = start_merged(
        &fx_base,
        &clock,
        CODEX_SESSION,
        "agent-base",
        Some(GENERIC_WORKER),
        Some(&fx_base.paths),
    );
    let Some(base_text) = base_outcome.inject else {
        panic!("基准合并正文应注入");
    };
    let delta = MERGED_CONTEXT_INLINE_LIMIT - base_text.chars().count();

    let fx_exact = fixture();
    let exact_brief = format!("BASE{}", "汉".repeat(delta));
    {
        let guard = lock(&fx_exact.shared);
        add_task_with_brief(&guard, &clock, "边界基准", &exact_brief);
    }
    let claimed_exact = claimed(&fx_exact, &clock, CODEX_SESSION);
    let exact_outcome = start_merged(
        &fx_exact,
        &clock,
        CODEX_SESSION,
        "agent-exact",
        Some(GENERIC_WORKER),
        Some(&fx_exact.paths),
    );
    assert_eq!(exact_outcome.diagnostics, [] as [String; 0]);
    let Some(exact_text) = exact_outcome.inject else {
        panic!("恰好 8,000 字符应内联注入");
    };
    assert_eq!(exact_text.chars().count(), MERGED_CONTEXT_INLINE_LIMIT);
    assert!(exact_text.len() > 12_000, "多字节中文应使字节数远超 8,000");
    assert!(exact_text.contains(WORKER_CORE));
    assert!(exact_text.contains(&exact_brief));
    let exact_task_dir = fx_exact
        .paths
        .task_dir(SLUG, &claimed_exact.local_id)
        .expect("task dir");
    assert!(!exact_task_dir.join(DISPATCH_BRIEF_FILE_NAME).exists());
    {
        let guard = lock(&fx_exact.shared);
        assert_eq!(
            payloads(&guard, "attempt", "attempt.worker_started").len(),
            1
        );
    }

    let fx_over = fixture();
    let over_brief = format!(
        "BASE_HEAD_SENTINEL_{}_MID_SENTINEL_{}_TAIL_SENTINEL",
        "汉".repeat(delta),
        "字".repeat(40)
    );
    {
        let guard = lock(&fx_over.shared);
        add_task_with_brief(&guard, &clock, "边界基准", &over_brief);
    }
    let claimed_over = claimed(&fx_over, &clock, CODEX_SESSION);
    let over_outcome = start_merged(
        &fx_over,
        &clock,
        CODEX_SESSION,
        "agent-over",
        Some(GENERIC_WORKER),
        Some(&fx_over.paths),
    );
    assert_eq!(over_outcome.diagnostics, [] as [String; 0]);
    let Some(over_text) = over_outcome.inject else {
        panic!("超 8,000 字符应注入纪律与绝对路径指令");
    };
    assert!(over_text.chars().count() <= MERGED_CONTEXT_INLINE_LIMIT);
    assert!(over_text.contains(WORKER_CORE));
    assert!(!over_text.contains("MID_SENTINEL"));
    assert!(!over_text.contains("TAIL_SENTINEL"));

    let over_task_dir = fx_over
        .paths
        .task_dir(SLUG, &claimed_over.local_id)
        .expect("over task dir");
    let brief_file = over_task_dir.join(DISPATCH_BRIEF_FILE_NAME);
    assert!(brief_file.starts_with(&fx_over.paths.forge_home));
    assert!(!brief_file.starts_with(&fx_over.paths.project_root));
    assert!(over_text.contains(&brief_file.display().to_string()));
    assert!(!has_tmp_files(&over_task_dir));
    let disk_brief = std::fs::read_to_string(&brief_file).expect("read brief file");
    assert!(disk_brief.contains("BASE_HEAD_SENTINEL_"));
    assert!(disk_brief.contains("MID_SENTINEL"));
    assert!(disk_brief.contains("TAIL_SENTINEL"));
}

#[test]
fn merged_start_is_idempotent_and_falls_back_after_driver_detached() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    claimed(&fx, &clock, CODEX_SESSION);
    let first = start_merged(
        &fx,
        &clock,
        CODEX_SESSION,
        "agent-1",
        Some(GENERIC_WORKER),
        Some(&fx.paths),
    );
    let second = start_merged(
        &fx,
        &clock,
        CODEX_SESSION,
        "agent-1",
        Some(GENERIC_WORKER),
        Some(&fx.paths),
    );
    let Some(first_text) = first.inject.as_deref() else {
        panic!("首次启动应注入");
    };
    assert!(first_text.contains(WORKER_CORE));
    assert_eq!(first.inject, second.inject);
    {
        let guard = lock(&fx.shared);
        assert_eq!(
            payloads(&guard, "attempt", "attempt.worker_started").len(),
            1
        );
        forge_dispatch::runs::stop_task_loop(&guard, &clock, CODEX_SESSION).expect("detach");
    }
    let after_detach = start_merged(
        &fx,
        &clock,
        CODEX_SESSION,
        "agent-1",
        Some(GENERIC_WORKER),
        Some(&fx.paths),
    );
    assert_eq!(after_detach.inject, first.inject);
    let guard = lock(&fx.shared);
    assert_eq!(
        payloads(&guard, "attempt", "attempt.worker_started").len(),
        1
    );
}

#[test]
fn merged_start_reconciles_cwd_project_key() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    claimed(&fx, &clock, CODEX_SESSION);
    let wrong_paths = DispatchPaths {
        project_key: "other-project-key".to_owned(),
        project_root: fx.paths.project_root.clone(),
        forge_home: fx.paths.forge_home.clone(),
    };
    let wrong_outcome = start_merged(
        &fx,
        &clock,
        CODEX_SESSION,
        "agent-1",
        Some(GENERIC_WORKER),
        Some(&wrong_paths),
    );
    assert_eq!(wrong_outcome.inject, None);
    assert_eq!(wrong_outcome.diagnostics.len(), 1);

    let missing_outcome = start_merged(
        &fx,
        &clock,
        CODEX_SESSION,
        "agent-1",
        Some(GENERIC_WORKER),
        None,
    );
    assert_eq!(missing_outcome.inject, None);
    assert_eq!(missing_outcome.diagnostics.len(), 1);

    let guard = lock(&fx.shared);
    assert_eq!(
        payloads(&guard, "attempt", "attempt.worker_started"),
        [] as [String; 0]
    );
    assert!(
        !fx.paths
            .task_dir(SLUG, LOCAL_ID)
            .expect("task dir")
            .exists()
    );
}

#[test]
fn merged_start_triage_analyst_injects_idempotently_and_overflows_to_file() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
    }
    let claimed_task = claimed(&fx, &clock, CODEX_SESSION);
    block_via_program(&fx, &clock, &claimed_task.task_id);
    claim_step_of(&fx, &clock, CODEX_SESSION);

    let first = start_merged(
        &fx,
        &clock,
        CODEX_SESSION,
        "triage-1",
        Some(TRIAGE_ANALYST),
        Some(&fx.paths),
    );
    let second = start_merged(
        &fx,
        &clock,
        CODEX_SESSION,
        "triage-2",
        Some(TRIAGE_ANALYST),
        Some(&fx.paths),
    );
    let Some(prompt) = first.inject else {
        panic!("triage-analyst 应注入完整处置提示词");
    };
    assert_eq!(Some(prompt.clone()), second.inject);
    assert!(!prompt.contains(WORKER_CORE));
    assert!(prompt.contains("hook-spec/1.1"));
    {
        let guard = lock(&fx.shared);
        assert_eq!(
            payloads(&guard, "triage", "triage.analyst_dispatched").len(),
            1
        );
        assert_eq!(
            payloads(&guard, "attempt", "attempt.agent_type_mismatch"),
            [] as [String; 0]
        );
    }

    let fx_over = fixture();
    let long_brief = format!("TRIAGE_HEAD_{}_TRIAGE_TAIL", "汉".repeat(8_200));
    {
        let guard = lock(&fx_over.shared);
        add_task_with_brief(&guard, &clock, "超长处置", &long_brief);
    }
    let over_claimed = claimed(&fx_over, &clock, CODEX_SESSION);
    block_via_program(&fx_over, &clock, &over_claimed.task_id);
    claim_step_of(&fx_over, &clock, CODEX_SESSION);

    let over_outcome = start_merged(
        &fx_over,
        &clock,
        CODEX_SESSION,
        "triage-over",
        Some(TRIAGE_ANALYST),
        Some(&fx_over.paths),
    );
    let Some(over_text) = over_outcome.inject else {
        panic!("超长处置提示词应注入绝对路径指令");
    };
    assert!(over_text.chars().count() <= MERGED_CONTEXT_INLINE_LIMIT);
    assert!(!over_text.contains(WORKER_CORE));
    assert!(!over_text.contains("TRIAGE_TAIL"));
    let over_task_dir = fx_over
        .paths
        .task_dir(SLUG, &over_claimed.local_id)
        .expect("over task dir");
    let triage_file = over_task_dir.join(TRIAGE_PROMPT_FILE_NAME);
    assert!(over_text.contains(&triage_file.display().to_string()));
    assert!(!has_tmp_files(&over_task_dir));
    let disk_prompt = std::fs::read_to_string(&triage_file).expect("read triage file");
    assert!(disk_prompt.contains("TRIAGE_HEAD_"));
    assert!(disk_prompt.contains("TRIAGE_TAIL"));
}

#[test]
fn merged_start_mismatch_records_single_and_diagnoses_multiple() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
        add_task(&guard, &clock);
    }
    claimed(&fx, &clock, CODEX_SESSION);

    let single = start_merged(
        &fx,
        &clock,
        CODEX_SESSION,
        "explorer-1",
        Some("explorer"),
        Some(&fx.paths),
    );
    assert_eq!(single.inject, None);
    assert_eq!(single.diagnostics, [] as [String; 0]);
    {
        let guard = lock(&fx.shared);
        assert_eq!(
            payloads(&guard, "attempt", "attempt.agent_type_mismatch").len(),
            1
        );
    }

    claim_second_in_flight(&fx, &clock, CODEX_SESSION);
    let multi = start_merged(
        &fx,
        &clock,
        CODEX_SESSION,
        "explorer-2",
        Some("explorer"),
        Some(&fx.paths),
    );
    assert_eq!(multi.inject, None);
    assert_eq!(multi.diagnostics.len(), 1);
    let guard = lock(&fx.shared);
    assert_eq!(
        payloads(&guard, "attempt", "attempt.agent_type_mismatch").len(),
        1
    );
}

#[test]
fn worker_stop_falls_back_to_single_unstarted_attempt_and_diagnoses_multiple() {
    let fx = fixture();
    let clock = fixed_clock();
    {
        let guard = lock(&fx.shared);
        add_task(&guard, &clock);
        add_task(&guard, &clock);
    }
    let claimed_task = claimed(&fx, &clock, CODEX_SESSION);

    let first = stop_worker(&fx, &clock, CODEX_SESSION, "agent-unknown", None);
    let WorkerStopOutcome::Block(reason) = first else {
        panic!("单尝试未绑定首次应拦停：{first:?}");
    };
    assert!(
        reason.contains(&format!("hook-spec/{}", claimed_task.local_id)),
        "{reason}"
    );
    assert!(reason.contains("submit_task"), "{reason}");
    {
        let guard = lock(&fx.shared);
        assert_eq!(
            payloads(&guard, "attempt", "attempt.submit_reminded").len(),
            1
        );
    }

    let second = stop_worker(&fx, &clock, CODEX_SESSION, "agent-unknown", None);
    assert_eq!(second, WorkerStopOutcome::Pass);
    {
        let guard = lock(&fx.shared);
        let stopped = payloads(&guard, "attempt", "attempt.worker_stopped");
        assert_eq!(stopped.len(), 1);
        let payload: serde_json::Value = serde_json::from_str(&stopped[0]).expect("json");
        assert_eq!(payload["settled"], false);
        assert_eq!(payload["exited_without_submit"], true);
    }

    let fx2 = fixture();
    {
        let guard = lock(&fx2.shared);
        add_task(&guard, &clock);
        add_task(&guard, &clock);
    }
    claimed(&fx2, &clock, CODEX_SESSION);
    claim_second_in_flight(&fx2, &clock, CODEX_SESSION);
    let ambiguous = stop_worker(&fx2, &clock, CODEX_SESSION, "agent-unknown-2", None);
    let WorkerStopOutcome::Diagnostics(diags) = ambiguous else {
        panic!("多尝试未绑定应返回 Diagnostics：{ambiguous:?}");
    };
    assert_eq!(diags.len(), 1);

    let mut guard = lock(&fx2.shared);
    let stop_decision = hook_stop(
        &mut guard,
        &clock,
        &StopSession {
            session_id: CODEX_SESSION,
            agent_id: "agent-unknown-2",
            agent: "codex",
            is_worker: true,
            paths: Some(&fx2.paths),
            transcript_path: None,
        },
    )
    .expect("hook_stop");
    assert_eq!(stop_decision, StopDecision::Allow);
}

fn add_and_claim_in_container(
    fx: &Fixture,
    clock: &FixedClock,
    slug: &str,
    session: &str,
    brief: &str,
) -> forge_dispatch::claim::ClaimedReceipt {
    {
        let guard = lock(&fx.shared);
        forge_task::add::add_task(
            &guard,
            clock,
            &AddTaskInput {
                project_key: PROJECT_KEY,
                slug,
                title: "隔离任务",
                brief: Some(brief),
                acceptance_criteria_json: Some(r#"["判据一"]"#),
                priority: Some("P0"),
                tiers_json: Some(r#"["internal-api"]"#),
                scope_json: None,
                context_json: None,
                depends_on: &[],
                source_task: None,
                block_source: false,
            },
        )
        .expect("add container task");
    }
    let mut guard = lock(&fx.shared);
    match claim_step(
        &mut guard,
        clock,
        &ClaimStepInput {
            project_key: PROJECT_KEY,
            slug,
            session_id: session,
            worktree: None,
        },
    )
    .expect("claim container task")
    {
        ClaimReceipt::Claimed(claimed) => claimed,
        other => panic!("expected Claimed for {slug}, got {other:?}"),
    }
}

#[test]
fn task_dir_isolates_same_local_id_across_containers() {
    let fx = fixture();
    let clock = fixed_clock();
    let long_brief_a = format!("ALPHA_BRIEF_{}", "甲".repeat(8_200));
    let long_brief_b = format!("BETA_BRIEF_{}", "乙".repeat(8_200));
    let claimed_a = add_and_claim_in_container(
        &fx,
        &clock,
        "container-a",
        "claude-code:session-a",
        &long_brief_a,
    );
    let claimed_b = add_and_claim_in_container(
        &fx,
        &clock,
        "container-b",
        "claude-code:session-b",
        &long_brief_b,
    );
    assert_eq!(claimed_a.local_id, claimed_b.local_id);

    let dir_a = fx
        .paths
        .task_dir("container-a", &claimed_a.local_id)
        .expect("dir a");
    let dir_b = fx
        .paths
        .task_dir("container-b", &claimed_b.local_id)
        .expect("dir b");
    assert_ne!(dir_a, dir_b);
    assert!(dir_a.ends_with(format!("task-dispatch/container-a/{}", claimed_a.local_id)));
    assert!(dir_b.ends_with(format!("task-dispatch/container-b/{}", claimed_b.local_id)));

    std::fs::create_dir_all(&dir_a).expect("create dir a");
    std::fs::create_dir_all(&dir_b).expect("create dir b");
    std::fs::write(dir_a.join("resume.md"), "resume-a").expect("write resume a");
    std::fs::write(dir_b.join("resume.md"), "resume-b").expect("write resume b");

    let dispatch_prompt = |slug: &str, session: &str, local_id: &str| {
        let out = dispatch(
            &fx,
            &clock,
            session,
            true,
            claude_tool(
                &format!("forge-dispatch: kind=task; slug={slug}; local_id={local_id}"),
                GENERIC_WORKER,
            ),
        )
        .expect("dispatch");
        let PreToolUseOutcome::Rewrite(map) = out else {
            panic!("expected Rewrite for {slug}");
        };
        map["prompt"].as_str().expect("prompt").to_owned()
    };
    let prompt_a = dispatch_prompt("container-a", "claude-code:session-a", &claimed_a.local_id);
    let prompt_b = dispatch_prompt("container-b", "claude-code:session-b", &claimed_b.local_id);
    assert!(prompt_a.contains(dir_a.to_string_lossy().as_ref()));
    assert!(!prompt_a.contains(dir_b.to_string_lossy().as_ref()));
    assert!(prompt_b.contains(dir_b.to_string_lossy().as_ref()));
    assert!(!prompt_b.contains(dir_a.to_string_lossy().as_ref()));

    start_merged(
        &fx,
        &clock,
        "claude-code:session-a",
        "agent-a",
        Some(GENERIC_WORKER),
        Some(&fx.paths),
    );
    start_merged(
        &fx,
        &clock,
        "claude-code:session-b",
        "agent-b",
        Some(GENERIC_WORKER),
        Some(&fx.paths),
    );

    assert_eq!(
        std::fs::read_to_string(dir_a.join("resume.md")).expect("read resume a"),
        "resume-a"
    );
    assert_eq!(
        std::fs::read_to_string(dir_b.join("resume.md")).expect("read resume b"),
        "resume-b"
    );
    let disk_brief_a =
        std::fs::read_to_string(dir_a.join(DISPATCH_BRIEF_FILE_NAME)).expect("read brief a");
    let disk_brief_b =
        std::fs::read_to_string(dir_b.join(DISPATCH_BRIEF_FILE_NAME)).expect("read brief b");
    assert!(disk_brief_a.contains("ALPHA_BRIEF_"));
    assert!(!disk_brief_a.contains("BETA_BRIEF_"));
    assert!(disk_brief_b.contains("BETA_BRIEF_"));
    assert!(!disk_brief_b.contains("ALPHA_BRIEF_"));
}

#[test]
fn non_loop_subagent_identity_recording_is_idempotent() {
    let fx = fixture();
    let clock = fixed_clock();

    assert_eq!(
        start_worker(&fx, &clock, SESSION, "review-1", Some("ac-auditor")),
        WorkerStartOutcome::default()
    );
    assert_eq!(
        start_worker(&fx, &clock, SESSION, "review-1", Some("ac-auditor")),
        WorkerStartOutcome::default()
    );
    assert_eq!(
        start_merged(
            &fx,
            &clock,
            CODEX_SESSION,
            "triage-1",
            Some(TRIAGE_ANALYST),
            Some(&fx.paths),
        ),
        WorkerStartOutcome::default()
    );
    assert_eq!(
        start_merged(
            &fx,
            &clock,
            CODEX_SESSION,
            "triage-1",
            Some(TRIAGE_ANALYST),
            Some(&fx.paths),
        ),
        WorkerStartOutcome::default()
    );

    let guard = lock(&fx.shared);
    assert_eq!(
        forge_dispatch::hooks::lookup_worker_agent_type(&guard, &clock, SESSION, "review-1")
            .expect("lookup claude"),
        Some("ac-auditor".to_owned())
    );
    assert_eq!(
        forge_dispatch::hooks::lookup_worker_agent_type(&guard, &clock, CODEX_SESSION, "triage-1")
            .expect("lookup codex"),
        Some(TRIAGE_ANALYST.to_owned())
    );
    let claude_events = EventLog::new(&guard, &clock)
        .list_by_session(SESSION, forge_dispatch::events::Stream::Attempt)
        .expect("claude events");
    assert_eq!(claude_events.len(), 1);
    let codex_events = EventLog::new(&guard, &clock)
        .list_by_session(CODEX_SESSION, forge_dispatch::events::Stream::Attempt)
        .expect("codex events");
    assert_eq!(codex_events.len(), 1);
}
