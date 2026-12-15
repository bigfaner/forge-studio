//! 目标 3/4 切片（hook 内核）：派发支路四重校验与首条 prompt 改写、worker-start 恒定
//! 纪律注入与尝试绑定、worker-stop 只拦一次、执行超时告警。夹具经公开写径产生。
#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]
#![expect(clippy::panic, reason = "集成测试断言失败以 panic 表达")]

mod support;

use std::path::PathBuf;
use std::sync::Arc;

use forge_dispatch::brief::GENERIC_WORKER;
use forge_dispatch::claim::{ClaimReceipt, ClaimStepInput, claim_step};
use forge_dispatch::hooks::{
    DispatchPaths, DispatchTool, PreToolUseDispatch, PreToolUseOutcome, WorkerStartInput,
    WorkerStartOutcome, WorkerStopInput, WorkerStopOutcome, pre_tool_use_dispatch, worker_start,
    worker_stop,
};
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
    let hook = forge_dispatch::settle::settle_hook(forge_dispatch::settle::SettleContext {
        project_key: PROJECT_KEY.to_owned(),
        slug: SLUG.to_owned(),
        local_id: local_id.to_owned(),
        result: SubmitResult::Success,
        commit_hash: None,
        files: Vec::new(),
        evidence_debt: None,
        report_paths: None,
        project_root: fx.paths.project_root.clone(),
        conn_factory: forge_dispatch::settle::shared_conn_factory(fx.db_path.clone()),
        clock: Arc::new(FixedClock(clock.0)),
        runner: Arc::new(FailingRunner),
    });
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
    let task_dir = fx.paths.task_dir(LOCAL_ID).expect("task dir");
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
    let outcome = start_worker(
        &fx,
        &clock,
        SESSION,
        "agent-t",
        Some(forge_dispatch::brief::TRIAGE_ANALYST),
    );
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
