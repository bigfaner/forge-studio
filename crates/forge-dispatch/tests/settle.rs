//! 目标 5（结算后处理与跨域联动）internal-api 切片：SettleHook 五步、修正波
//! `base_wave_seq` 去重与收尾期归属、报告回收、欠账派生与 Spec 联动。
//!
//! git 经假执行器注入（分支/HEAD/改动文件，含游离 HEAD 与故障变体）；时钟固定；
//! 报告回收用真实临时目录；夹具一律经公开写径（create_spec → add_task →
//! claim_step → submit_with_hook）产生，唯一的例外是目标链式收口夹具里 goal
//! 的 completed 终态——goal 到 completed 是人工专边，没有程序面公开写径。

#![expect(clippy::expect_used, reason = "集成测试夹具：expect 失败即测试失败")]
#![expect(clippy::panic, reason = "集成测试断言失败以 panic 表达")]
#![expect(
    clippy::too_many_lines,
    reason = "结算后处理用例是连续的装配序列，拆小反而丢上下文"
)]

mod support;

use chrono::{DateTime, Utc};
use forge_dispatch::claim::{ClaimReceipt, ClaimStepInput, claim_step};
use forge_dispatch::settle::{self, DebtDeclaration, ReportRecoveryPaths, SettleContext};
use forge_infra::ports::{CommandRunner, RunOutput};
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::machines::SpecStatus;
use forge_spec::specs::{
    CreateSpecInput, GoalInput, SpecService, TransitionActor, TransitionSpecInput,
};
use forge_task::add::{AddTaskInput, add_task};
use forge_task::checkpoints::{CheckpointMark, list_checkpoints};
use forge_task::submit::{SubmitInput, SubmitOutcome, SubmitResult};
use rusqlite::params;
use std::path::PathBuf;
use std::sync::Arc;
use support::{FIXED_NOW, FixedClock, PROJECT_KEY, fixed_clock, open_forge_db};

const SESSION: &str = "claude-code:session-09";

const T1: &str = "2026-06-01T09:00:00.000Z";
const T2: &str = "2026-06-01T10:00:00.000Z";
const T3: &str = "2026-06-01T11:00:00.000Z";
const T4: &str = "2026-06-01T12:00:00.000Z";
const T5: &str = "2026-06-01T13:00:00.000Z";

fn clock_at(rfc3339: &str) -> FixedClock {
    FixedClock(
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("fixed instant")
            .with_timezone(&Utc),
    )
}

fn lock(shared: &forge_db::SharedConn) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
    shared.lock().expect("conn lock")
}

/// 假 git 执行器：按调用形态回固定输出（检出分支 / 提交可达分支 / HEAD）。
struct FakeGit {
    branch: &'static str,
    containing: Vec<&'static str>,
}

impl CommandRunner for FakeGit {
    fn run(
        &self,
        program: &str,
        args: &[&str],
        _cwd: Option<&std::path::Path>,
    ) -> Result<RunOutput, forge_infra::ports::RunError> {
        assert_eq!(program, "git", "分支校验只调 git");
        let stdout = if args.contains(&"--show-current") {
            self.branch.to_owned()
        } else if args.contains(&"--contains") {
            self.containing.join("\n")
        } else {
            "0000000000000000000000000000000000000000".to_owned()
        };
        Ok(RunOutput {
            stdout,
            stderr: String::new(),
            code: 0,
        })
    }
}

fn git_runner(branch: &'static str, containing: Vec<&'static str>) -> Arc<dyn CommandRunner> {
    Arc::new(FakeGit { branch, containing })
}

#[derive(Clone)]
struct Fixture {
    _root: Arc<tempfile::TempDir>,
    shared: forge_db::SharedConn,
    project_root: PathBuf,
    db_path: PathBuf,
}

fn fixture() -> Fixture {
    let root = tempfile::tempdir().expect("tempdir");
    let project_root = root.path().to_path_buf();
    let db_path = project_root.join("t.db");
    let shared = open_forge_db(&db_path);
    Fixture {
        _root: Arc::new(root),
        shared,
        project_root,
        db_path,
    }
}

fn create_spec(fx: &Fixture, slug: &str, goals: Vec<GoalInput>) {
    use forge_infra::ports::Clock as _;
    let guard = lock(&fx.shared);
    let writer = FsDocWriter {
        project_root: fx.project_root.clone(),
    };
    let service = SpecService::new(&guard, &writer);
    let now = clock_at(FIXED_NOW).now();
    service
        .create_spec(
            &CreateSpecInput {
                project_key: PROJECT_KEY.to_owned(),
                slug: slug.to_owned(),
                title: "切片规格".to_owned(),
                tiers: None,
                goals,
                doc_rel_path: None,
                doc_content: None,
                milestone_id: None,
            },
            now,
        )
        .expect("create spec");
    for to in [SpecStatus::AwaitingApproval, SpecStatus::Approved] {
        service
            .transition_spec(
                &TransitionSpecInput {
                    project_key: PROJECT_KEY.to_owned(),
                    slug: slug.to_owned(),
                    to,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                now,
            )
            .expect("approve spec");
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "建卡夹具参数与 AddTaskInput 同形，逐项传参最直白"
)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "ac_json 就地拼串后仅借用一次，值传参让各调用点书写一致"
)]
fn add(
    conn: &rusqlite::Connection,
    clock: &FixedClock,
    slug: &str,
    local_title: &str,
    ac_json: Option<String>,
    depends_on: &[&str],
    fix_source: Option<&str>,
    block_source: bool,
) -> forge_task::add::AddTaskResult {
    add_task(
        conn,
        clock,
        &AddTaskInput {
            project_key: PROJECT_KEY,
            slug,
            title: local_title,
            brief: Some("切片简报"),
            acceptance_criteria_json: ac_json.as_deref(),
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on,
            source_task: fix_source,
            block_source,
        },
    )
    .expect("add fixture task")
}

fn step(
    fx: &Fixture,
    clock: &FixedClock,
    slug: &str,
) -> Result<ClaimReceipt, forge_dispatch::errors::DispatchError> {
    let mut guard = lock(&fx.shared);
    claim_step(
        &mut guard,
        clock,
        &ClaimStepInput {
            project_key: PROJECT_KEY,
            slug,
            session_id: SESSION,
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

struct SubmitFixture<'a> {
    files: Vec<String>,
    commit_hash: Option<&'a str>,
    debt: Option<DebtDeclaration>,
    report_paths: Option<ReportRecoveryPaths>,
    summary: &'a str,
    blocked_reason: &'a str,
}

fn submit(
    fx: &Fixture,
    clock: &FixedClock,
    runner: Arc<dyn CommandRunner>,
    slug: &str,
    local_id: &str,
    result: SubmitResult,
    payload: SubmitFixture<'_>,
) -> Result<SubmitOutcome, forge_task::errors::TaskError> {
    let guard = lock(&fx.shared);
    let mut guard = guard;
    let ac_results_json = match result {
        SubmitResult::Success => {
            let json: String = guard
                .query_row(
                    "SELECT IFNULL(ac_json, '[]') FROM task_tasks \
                     WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3",
                    params![PROJECT_KEY, slug, local_id],
                    |row| row.get(0),
                )
                .expect("task ac_json");
            let criteria: Vec<String> = serde_json::from_str(&json).expect("ac_json shape");
            Some(
                serde_json::json!(
                    criteria
                        .iter()
                        .map(|criterion| serde_json::json!({"criterion": criterion, "met": true}))
                        .collect::<Vec<_>>()
                )
                .to_string(),
            )
        }
        SubmitResult::Blocked => None,
    };
    let ctx = SettleContext::with_clock_and_runner(
        Arc::new(FixedClock(clock.0)),
        runner,
        PROJECT_KEY.to_owned(),
        slug.to_owned(),
        local_id.to_owned(),
        result,
        payload.commit_hash.map(str::to_owned),
        payload.files,
        payload.debt,
        payload.report_paths,
        fx.project_root.clone(),
        settle::shared_conn_factory(fx.db_path.clone()),
    );
    let hook = settle::settle_hook(ctx);
    forge_task::submit::submit_with_hook(
        &mut guard,
        clock,
        &SubmitInput {
            project_key: PROJECT_KEY,
            slug,
            local_id,
            result,
            summary: Some(payload.summary),
            blocked: match result {
                SubmitResult::Success => None,
                SubmitResult::Blocked => Some(forge_task::submit::BlockedInfo {
                    reason: payload.blocked_reason,
                    kind: Some("new-problem"),
                    recurrence_of: None,
                }),
            },
            ac_results_json: ac_results_json.as_deref(),
            commit_hash: payload.commit_hash,
            files: None,
            file_groups: None,
            gates: None,
            evidence: None,
            evidence_debt: None,
            checkout_root: Some(fx.project_root.to_string_lossy().as_ref()),
            session_id: Some(SESSION),
            key_decisions: &[],
            notes: None,
        },
        Some(&hook),
    )
}

fn status_of(conn: &rusqlite::Connection, task_id: &str) -> String {
    conn.query_row(
        "SELECT task_status FROM task_tasks WHERE project_key = ?1 AND id = ?2",
        params![PROJECT_KEY, task_id],
        |row| row.get::<_, String>(0),
    )
    .expect("task status")
}

fn spec_status_of(conn: &rusqlite::Connection, slug: &str) -> String {
    conn.query_row(
        "SELECT spec_status FROM spec_specs WHERE project_key = ?1 AND slug = ?2",
        params![PROJECT_KEY, slug],
        |row| row.get::<_, String>(0),
    )
    .expect("spec status")
}

fn goal_statuses(conn: &rusqlite::Connection, slug: &str) -> Vec<String> {
    let mut statement = conn
        .prepare(
            "SELECT g.goal_status FROM spec_goals g JOIN spec_specs s ON s.id = g.spec_id \
             WHERE s.project_key = ?1 AND s.slug = ?2 ORDER BY g.sort_key",
        )
        .expect("goals query");
    statement
        .query_map(params![PROJECT_KEY, slug], |row| row.get::<_, String>(0))
        .expect("goal rows")
        .collect::<Result<Vec<_>, _>>()
        .expect("goal statuses")
}

fn wave_seqs(conn: &rusqlite::Connection, slug: &str) -> Vec<Option<u32>> {
    list_checkpoints(conn, PROJECT_KEY, slug)
        .expect("checkpoints")
        .into_iter()
        .filter(|checkpoint| checkpoint.mark == CheckpointMark::ReviewWaveN)
        .map(|checkpoint| checkpoint.wave_seq)
        .collect()
}

#[test]
fn commit_on_the_checked_out_branch_settles_without_diagnostics() {
    let fx = fixture();
    let clock = fixed_clock();
    let task = add(
        &lock(&fx.shared),
        &clock,
        "settle-spec",
        "分支校验正例",
        None,
        &[],
        None,
        false,
    );
    let claimed = expect_claimed(step(&fx, &clock, "settle-spec").expect("claim"));
    assert!(claimed.diagnostics.is_empty(), "{:?}", claimed.diagnostics);

    let outcome = submit(
        &fx,
        &clock,
        git_runner("work/feature", vec!["main", "work/feature"]),
        "settle-spec",
        &task.local_id,
        SubmitResult::Success,
        SubmitFixture {
            files: vec!["crates/x/src/lib.rs".to_owned()],
            commit_hash: Some("abc123"),
            debt: None,
            report_paths: None,
            summary: "完成",
            blocked_reason: "",
        },
    )
    .expect("settle");
    assert!(
        outcome.hook_diagnostics.is_empty(),
        "{:?}",
        outcome.hook_diagnostics
    );
    assert_eq!(status_of(&lock(&fx.shared), &task.task_id), "completed");
}

#[test]
fn detached_head_fails_the_branch_check_and_interrupts_the_task() {
    let fx = fixture();
    let clock = fixed_clock();
    let task = add(
        &lock(&fx.shared),
        &clock,
        "settle-spec",
        "游离 HEAD 反例",
        None,
        &[],
        None,
        false,
    );
    expect_claimed(step(&fx, &clock, "settle-spec").expect("claim"));

    let outcome = submit(
        &fx,
        &clock,
        git_runner("", vec!["main"]),
        "settle-spec",
        &task.local_id,
        SubmitResult::Success,
        SubmitFixture {
            files: vec!["crates/x/src/lib.rs".to_owned()],
            commit_hash: Some("abc123"),
            debt: None,
            report_paths: None,
            summary: "完成",
            blocked_reason: "",
        },
    )
    .expect("settle itself still lands");
    assert_eq!(outcome.status.as_str(), "completed", "结算先落账");
    assert!(
        outcome
            .hook_diagnostics
            .iter()
            .any(|d| d.to_string().contains("游离 HEAD")),
        "{:?}",
        outcome.hook_diagnostics
    );
    assert_eq!(status_of(&lock(&fx.shared), &task.task_id), "interrupted");

    let note: String = lock(&fx.shared)
        .query_row(
            "SELECT IFNULL(note, '') FROM task_records \
             WHERE task_id = ?1 AND verb = 'transition' ORDER BY rowid DESC LIMIT 1",
            params![task.task_id],
            |row| row.get(0),
        )
        .expect("transition record");
    assert!(note.contains("提交分支校验未通过"), "{note}");
}

#[test]
fn commit_on_a_foreign_branch_interrupts_and_rolls_back_on_transition_failure() {
    let fx = fixture();
    let clock = fixed_clock();
    let task = add(
        &lock(&fx.shared),
        &clock,
        "settle-spec",
        "跨分支提交",
        None,
        &[],
        None,
        false,
    );
    expect_claimed(step(&fx, &clock, "settle-spec").expect("claim"));

    let _outcome = submit(
        &fx,
        &clock,
        git_runner("work/feature", vec!["other-branch"]),
        "settle-spec",
        &task.local_id,
        SubmitResult::Success,
        SubmitFixture {
            files: vec!["crates/x/src/lib.rs".to_owned()],
            commit_hash: Some("abc123"),
            debt: None,
            report_paths: None,
            summary: "完成",
            blocked_reason: "",
        },
    )
    .expect("settle");
    assert_eq!(status_of(&lock(&fx.shared), &task.task_id), "interrupted");

    let escalations: i64 = lock(&fx.shared)
        .query_row(
            "SELECT COUNT(*) FROM dispatch_events \
             WHERE project_key = ?1 AND stream = 'escalation'",
            params![PROJECT_KEY],
            |row| row.get(0),
        )
        .expect("escalation count");
    assert_eq!(escalations, 0, "转移成功不记待裁决");
}

#[test]
fn transition_failure_opens_branch_check_rollback_escalation() {
    let fx = fixture();
    let clock = fixed_clock();
    let task = add(
        &lock(&fx.shared),
        &clock,
        "settle-spec",
        "转移失败反例",
        None,
        &[],
        None,
        false,
    );
    let claimed = expect_claimed(step(&fx, &clock, "settle-spec").expect("claim"));
    let outcome = submit(
        &fx,
        &clock,
        git_runner("work/feature", vec!["work/feature"]),
        "settle-spec",
        &claimed.local_id,
        SubmitResult::Success,
        SubmitFixture {
            files: vec!["crates/x/src/lib.rs".to_owned()],
            commit_hash: Some("abc123"),
            debt: None,
            report_paths: None,
            summary: "完成",
            blocked_reason: "",
        },
    )
    .expect("settle");
    assert!(outcome.hook_diagnostics.is_empty());
    assert_eq!(status_of(&lock(&fx.shared), &task.task_id), "completed");

    // 人工面把任务转离 completed：此时分支校验的纠偏转移必然失败。
    forge_task::transition::transition_human(
        &lock(&fx.shared),
        &clock,
        &forge_task::transition::TransitionInput {
            project_key: PROJECT_KEY,
            task_id: &task.task_id,
            to_status: forge_task::machines::TaskStatus::Interrupted,
            reason: "人工纠偏夹具",
        },
        forge_task::audit::AuditActor::Ui,
    )
    .expect("human transition");
    let fabricated = SubmitOutcome {
        task_id: task.task_id.clone(),
        status: forge_task::machines::TaskStatus::Completed,
        settlement_id: outcome.settlement_id.clone(),
        seq: outcome.seq,
        restored: Vec::new(),
        hook_diagnostics: Vec::new(),
    };
    let ctx = SettleContext::with_clock_and_runner(
        Arc::new(clock_at(FIXED_NOW)),
        git_runner("", vec![]),
        PROJECT_KEY.to_owned(),
        "settle-spec".to_owned(),
        claimed.local_id.clone(),
        SubmitResult::Success,
        Some("abc123".to_owned()),
        vec!["crates/x/src/lib.rs".to_owned()],
        None,
        None,
        fx.project_root.clone(),
        settle::shared_conn_factory(fx.db_path.clone()),
    );
    let hook = settle::settle_hook(ctx);
    let error = hook(&fabricated).expect_err("转移失败必须留下诊断");
    assert!(
        error.to_string().contains("branch_check_rollback_failed"),
        "{error}"
    );
    let payload: String = lock(&fx.shared)
        .query_row(
            "SELECT payload_json FROM dispatch_events \
             WHERE project_key = ?1 AND stream = 'escalation' AND event_type = 'escalation.opened' LIMIT 1",
            params![PROJECT_KEY],
            |row| row.get(0),
        )
        .expect("escalation row");
    assert!(
        payload.contains("branch_check_rollback_failed"),
        "{payload}"
    );
    assert_eq!(status_of(&lock(&fx.shared), &task.task_id), "interrupted");
}

#[test]
fn docs_only_changes_are_exempt_from_the_branch_check() {
    let fx = fixture();
    let clock = fixed_clock();
    let task = add(
        &lock(&fx.shared),
        &clock,
        "settle-spec",
        "纯文档豁免",
        None,
        &[],
        None,
        false,
    );
    expect_claimed(step(&fx, &clock, "settle-spec").expect("claim"));

    let outcome = submit(
        &fx,
        &clock,
        git_runner("work/feature", vec![]),
        "settle-spec",
        &task.local_id,
        SubmitResult::Success,
        SubmitFixture {
            files: vec![
                ".forge/docs/a.md".to_owned(),
                ".forge\\docs\\b.md".to_owned(),
            ],
            commit_hash: Some("abc123"),
            debt: None,
            report_paths: None,
            summary: "完成",
            blocked_reason: "",
        },
    )
    .expect("settle");
    assert!(
        outcome.hook_diagnostics.is_empty(),
        "{:?}",
        outcome.hook_diagnostics
    );
    assert_eq!(status_of(&lock(&fx.shared), &task.task_id), "completed");
}

#[test]
fn blocked_and_fix_success_share_one_wave_per_run_opening() {
    let fx = fixture();
    let clock = clock_at(T1);
    let task = add(
        &lock(&fx.shared),
        &clock,
        "wave-spec",
        "修正波源任务",
        None,
        &[],
        None,
        false,
    );
    expect_claimed(step(&fx, &clock, "wave-spec").expect("first claim"));

    let blocked = submit(
        &fx,
        &clock_at(T2),
        git_runner("", vec![]),
        "wave-spec",
        &task.local_id,
        SubmitResult::Blocked,
        SubmitFixture {
            files: vec![],
            commit_hash: None,
            debt: None,
            report_paths: None,
            summary: "",
            blocked_reason: "受阻事项",
        },
    )
    .expect("blocked settle");
    assert!(
        blocked.hook_diagnostics.is_empty(),
        "{:?}",
        blocked.hook_diagnostics
    );
    assert_eq!(wave_seqs(&lock(&fx.shared), "wave-spec"), vec![Some(1)]);

    let fix = expect_claimed(step(&fx, &clock_at(T3), "wave-spec").expect("fix claim"));
    let fix_success = submit(
        &fx,
        &clock_at(T4),
        git_runner("main", vec!["main"]),
        "wave-spec",
        &fix.local_id,
        SubmitResult::Success,
        SubmitFixture {
            files: vec!["src/lib.rs".to_owned()],
            commit_hash: Some("fix123"),
            debt: None,
            report_paths: None,
            summary: "修复完成",
            blocked_reason: "",
        },
    )
    .expect("fix settle");
    assert!(
        fix_success.hook_diagnostics.is_empty(),
        "{:?}",
        fix_success.hook_diagnostics
    );
    assert_eq!(
        wave_seqs(&lock(&fx.shared), "wave-spec"),
        vec![Some(1)],
        "同一开启内修复成功只去重不另记波"
    );
}

#[test]
fn wrap_up_waves_belong_to_the_ended_opening_and_reopens_record_new_waves() {
    let fx = fixture();
    let clock = clock_at(T1);
    let task = add(
        &lock(&fx.shared),
        &clock,
        "wave-spec",
        "收尾期归属",
        None,
        &[],
        None,
        false,
    );
    expect_claimed(step(&fx, &clock, "wave-spec").expect("first claim"));
    submit(
        &fx,
        &clock_at(T2),
        git_runner("", vec![]),
        "wave-spec",
        &task.local_id,
        SubmitResult::Blocked,
        SubmitFixture {
            files: vec![],
            commit_hash: None,
            debt: None,
            report_paths: None,
            summary: "",
            blocked_reason: "受阻事项",
        },
    )
    .expect("blocked settle");
    assert_eq!(wave_seqs(&lock(&fx.shared), "wave-spec"), vec![Some(1)]);

    // 内核受阻结算已建修复卡：领出并修复成功，同开启内仍只有一行波。
    let fix = expect_claimed(step(&fx, &clock_at(T3), "wave-spec").expect("fix claim"));
    submit(
        &fx,
        &clock_at(T4),
        git_runner("main", vec!["main"]),
        "wave-spec",
        &fix.local_id,
        SubmitResult::Success,
        SubmitFixture {
            files: vec!["src/lib.rs".to_owned()],
            commit_hash: Some("fix123"),
            debt: None,
            report_paths: None,
            summary: "修复完成",
            blocked_reason: "",
        },
    )
    .expect("fix settle");

    // 修好即恢复：源卡回到待领取，再领出并成功结算。
    let restored = expect_claimed(step(&fx, &clock_at(T4), "wave-spec").expect("restore claim"));
    submit(
        &fx,
        &clock_at(T4),
        git_runner("", vec![]),
        "wave-spec",
        &restored.local_id,
        SubmitResult::Success,
        SubmitFixture {
            files: vec![],
            commit_hash: None,
            debt: None,
            report_paths: None,
            summary: "源卡完成",
            blocked_reason: "",
        },
    )
    .expect("restored settle");

    // 收尾期：运行已结束、开启未重开，判据复核未达成的波仍归刚结束的开启。
    let receipt = step(&fx, &clock_at(T4), "wave-spec").expect("drain");
    assert!(matches!(receipt, ClaimReceipt::NoClaimableTasks { .. }));
    let guard = lock(&fx.shared);
    let recorded = settle::record_review_wave(
        &guard,
        &clock_at(T3),
        git_runner("", vec![]).as_ref(),
        PROJECT_KEY,
        "wave-spec",
        &fx.project_root,
    )
    .expect("review wave");
    drop(guard);
    assert_eq!(recorded, None, "收尾期触发仍被本次开启去重");
    assert_eq!(wave_seqs(&lock(&fx.shared), "wave-spec"), vec![Some(1)]);

    // 重开：新的 run.opened 刷新基准波次号，新触发另记新波。
    let next = add(
        &lock(&fx.shared),
        &clock_at(T4),
        "wave-spec",
        "重开后的新任务",
        None,
        &[],
        None,
        false,
    );
    expect_claimed(step(&fx, &clock_at(T4), "wave-spec").expect("reopen claim"));
    submit(
        &fx,
        &clock_at(T5),
        git_runner("", vec![]),
        "wave-spec",
        &next.local_id,
        SubmitResult::Blocked,
        SubmitFixture {
            files: vec![],
            commit_hash: None,
            debt: None,
            report_paths: None,
            summary: "",
            blocked_reason: "再次受阻",
        },
    )
    .expect("blocked settle after reopen");
    assert_eq!(
        wave_seqs(&lock(&fx.shared), "wave-spec"),
        vec![Some(1), Some(2)]
    );
}

#[test]
fn report_recovery_runs_before_debt_derivation_and_moves_reports_out() {
    let fx = fixture();
    let clock = fixed_clock();
    let task = add(
        &lock(&fx.shared),
        &clock,
        "report-spec",
        "报告回收",
        None,
        &[],
        None,
        false,
    );
    expect_claimed(step(&fx, &clock, "report-spec").expect("claim"));
    let task_dir = fx.project_root.join("runtime").join("report-spec");
    std::fs::create_dir_all(&task_dir).expect("task dir");
    std::fs::write(task_dir.join("walkthrough.md"), "# 走查报告").expect("report");
    std::fs::write(task_dir.join("resume.md"), "# 进度").expect("resume");
    let issues_dir = fx
        .project_root
        .join(".forge")
        .join("specs")
        .join("report-spec")
        .join("issues")
        .join(&task.local_id);

    let outcome = submit(
        &fx,
        &clock,
        git_runner("main", vec!["main"]),
        "report-spec",
        &task.local_id,
        SubmitResult::Success,
        SubmitFixture {
            files: vec!["src/lib.rs".to_owned()],
            commit_hash: Some("abc123"),
            debt: Some(DebtDeclaration {
                suite: "e2e".to_owned(),
                specs: vec!["e2e/demo.spec.ts".to_owned()],
                note: None,
            }),
            report_paths: Some(ReportRecoveryPaths {
                task_dir: task_dir.clone(),
                issues_dir: issues_dir.clone(),
            }),
            summary: "完成",
            blocked_reason: "",
        },
    )
    .expect("settle");
    assert!(
        outcome.hook_diagnostics.is_empty(),
        "{:?}",
        outcome.hook_diagnostics
    );
    assert!(
        !task_dir.join("walkthrough.md").exists(),
        "原位置不再留存报告"
    );
    assert!(issues_dir.join("walkthrough.md").exists(), "报告落问题目录");
    assert!(task_dir.join("resume.md").exists(), "进度台账不回收");

    let debt_local_id: String = lock(&fx.shared)
        .query_row(
            "SELECT local_id FROM task_tasks WHERE project_key = ?1 AND slug = ?2 \
             AND fix_of_task_id IS NULL AND local_id != ?3 ORDER BY local_id DESC LIMIT 1",
            params![PROJECT_KEY, "report-spec", task.local_id],
            |row| row.get(0),
        )
        .expect("debt card");
    let depends: i64 = lock(&fx.shared)
        .query_row(
            "SELECT COUNT(*) FROM task_edges e JOIN task_tasks s ON s.id = e.prerequisite_id \
             JOIN task_tasks d ON d.id = e.task_id \
             WHERE d.project_key = ?1 AND d.slug = ?2 AND d.local_id = ?3 AND s.local_id = ?4",
            params![PROJECT_KEY, "report-spec", debt_local_id, task.local_id],
            |row| row.get(0),
        )
        .expect("edge count");
    assert_eq!(depends, 1, "欠账卡依赖源卡");
}

#[test]
fn recovery_failure_is_diagnosed_before_the_debt_step() {
    let fx = fixture();
    let clock = fixed_clock();
    let task = add(
        &lock(&fx.shared),
        &clock,
        "report-spec",
        "回收失败排序",
        None,
        &[],
        None,
        false,
    );
    expect_claimed(step(&fx, &clock, "report-spec").expect("claim"));
    let task_dir = fx.project_root.join("runtime2").join("report-spec");
    std::fs::create_dir_all(&task_dir).expect("task dir");
    std::fs::write(task_dir.join("note.md"), "# 报告").expect("report");
    // 问题目录落点被一个文件占住：create_dir_all 必败，回收进诊断。
    let issues_dir = fx.project_root.join("blocked-issues");
    std::fs::write(&issues_dir, b"occupied").expect("occupied file");

    let outcome = submit(
        &fx,
        &clock,
        git_runner("main", vec!["main"]),
        "report-spec",
        &task.local_id,
        SubmitResult::Success,
        SubmitFixture {
            files: vec!["src/lib.rs".to_owned()],
            commit_hash: Some("abc123"),
            debt: Some(DebtDeclaration {
                suite: "e2e".to_owned(),
                specs: vec!["e2e/demo.spec.ts".to_owned()],
                note: None,
            }),
            report_paths: Some(ReportRecoveryPaths {
                task_dir: task_dir.clone(),
                issues_dir: issues_dir.clone(),
            }),
            summary: "完成",
            blocked_reason: "",
        },
    )
    .expect("settle");
    let lines: Vec<String> = outcome
        .hook_diagnostics
        .iter()
        .flat_map(|error| match error {
            forge_task::errors::TaskError::SettleHookDiagnostics { diagnostics } => {
                diagnostics.clone()
            }
            other => vec![other.to_string()],
        })
        .collect();
    let recovery = lines
        .iter()
        .position(|line| line.contains("report-recovery"))
        .expect("recovery diagnostic");
    let debt = lines
        .iter()
        .position(|line| line.contains("evidence-debt"))
        .expect("debt diagnostic");
    assert!(recovery < debt, "报告回收先于欠账派生：{lines:?}");
    assert!(task_dir.join("note.md").exists(), "回收失败不删源报告");
}

#[test]
fn first_claim_moves_the_spec_to_in_progress() {
    let fx = fixture();
    let clock = fixed_clock();
    create_spec(
        &fx,
        "link-spec",
        vec![GoalInput {
            title: "目标一".to_owned(),
            brief: None,
            acs: vec!["判据甲达成".to_owned()],
        }],
    );
    assert_eq!(spec_status_of(&lock(&fx.shared), "link-spec"), "approved");
    add(
        &lock(&fx.shared),
        &clock,
        "link-spec",
        "联动任务",
        None,
        &[],
        None,
        false,
    );

    let claimed = expect_claimed(step(&fx, &clock, "link-spec").expect("claim"));
    assert!(
        claimed
            .diagnostics
            .iter()
            .any(|line| line.contains("approved → in_progress")),
        "{:?}",
        claimed.diagnostics
    );
    assert_eq!(
        spec_status_of(&lock(&fx.shared), "link-spec"),
        "in_progress"
    );
}

#[test]
fn settlements_advance_goals_and_close_the_spec_chain() {
    let fx = fixture();
    let clock = clock_at(T1);
    create_spec(
        &fx,
        "link-spec",
        vec![GoalInput {
            title: "目标一".to_owned(),
            brief: None,
            acs: vec!["判据甲达成".to_owned(), "判据乙达成".to_owned()],
        }],
    );
    let _task1 = add(
        &lock(&fx.shared),
        &clock,
        "link-spec",
        "承载判据甲",
        Some(serde_json::json!(["判据甲达成"]).to_string()),
        &[],
        None,
        false,
    );
    let _task2 = add(
        &lock(&fx.shared),
        &clock,
        "link-spec",
        "承载判据乙",
        Some(serde_json::json!(["判据乙达成"]).to_string()),
        &[],
        None,
        false,
    );

    let claimed1 = expect_claimed(step(&fx, &clock, "link-spec").expect("claim 1"));
    let first = submit(
        &fx,
        &clock_at(T2),
        git_runner("", vec![]),
        "link-spec",
        &claimed1.local_id,
        SubmitResult::Success,
        SubmitFixture {
            files: vec![],
            commit_hash: None,
            debt: None,
            report_paths: None,
            summary: "完成",
            blocked_reason: "",
        },
    )
    .expect("settle 1");
    assert!(
        first.hook_diagnostics.is_empty(),
        "{:?}",
        first.hook_diagnostics
    );
    assert_eq!(
        goal_statuses(&lock(&fx.shared), "link-spec"),
        vec!["in_progress"]
    );

    let claimed2 = expect_claimed(step(&fx, &clock_at(T3), "link-spec").expect("claim 2"));
    let second = submit(
        &fx,
        &clock_at(T4),
        git_runner("", vec![]),
        "link-spec",
        &claimed2.local_id,
        SubmitResult::Success,
        SubmitFixture {
            files: vec![],
            commit_hash: None,
            debt: None,
            report_paths: None,
            summary: "完成",
            blocked_reason: "",
        },
    )
    .expect("settle 2");
    assert!(
        second.hook_diagnostics.is_empty(),
        "{:?}",
        second.hook_diagnostics
    );
    assert_eq!(
        goal_statuses(&lock(&fx.shared), "link-spec"),
        vec!["auto_reviewing"],
        "目标下任务全完成转复核"
    );

    // 目标 completed 是人工专边：链式收口夹具里以 SQL 到达该终态（无程序面写径）。
    lock(&fx.shared)
        .execute(
            "UPDATE spec_goals SET goal_status = 'completed' \
             WHERE spec_id = (SELECT id FROM spec_specs WHERE project_key = ?1 AND slug = ?2)",
            params![PROJECT_KEY, "link-spec"],
        )
        .expect("human-only goal completion fixture");
    let lines = forge_dispatch::linkage::advance_on_settlement(
        &lock(&fx.shared),
        &clock_at(T5),
        PROJECT_KEY,
        "link-spec",
    )
    .expect("advance");
    assert!(
        lines
            .iter()
            .any(|line| line.contains("awaiting_acceptance")),
        "{lines:?}"
    );
    assert_eq!(
        spec_status_of(&lock(&fx.shared), "link-spec"),
        "awaiting_acceptance"
    );
}

#[test]
fn linkage_failure_keeps_the_settlement_and_reports_structured_diagnostics() {
    let fx = fixture();
    let clock = fixed_clock();
    create_spec(
        &fx,
        "link-spec",
        vec![GoalInput {
            title: "目标一".to_owned(),
            brief: None,
            acs: vec!["判据甲达成".to_owned()],
        }],
    );
    let task = add(
        &lock(&fx.shared),
        &clock,
        "link-spec",
        "联动故障",
        None,
        &[],
        None,
        false,
    );
    // 依赖源卡的第二张卡投放坏 ac_json：联动投影判定必败（本卡结算行照常落账）。
    let other = add(
        &lock(&fx.shared),
        &clock,
        "link-spec",
        "坏数据卡",
        Some(serde_json::json!(["判据乙达成"]).to_string()),
        &[&task.local_id],
        None,
        false,
    );
    lock(&fx.shared)
        .execute(
            "UPDATE task_tasks SET ac_json = 'not-json' \
             WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3",
            params![PROJECT_KEY, "link-spec", other.local_id],
        )
        .expect("corrupt ac_json fixture");
    let _claimed = expect_claimed(step(&fx, &clock, "link-spec").expect("claim"));

    let outcome = submit(
        &fx,
        &clock,
        git_runner("", vec![]),
        "link-spec",
        &task.local_id,
        SubmitResult::Success,
        SubmitFixture {
            files: vec![],
            commit_hash: None,
            debt: None,
            report_paths: None,
            summary: "完成",
            blocked_reason: "",
        },
    )
    .expect("settle");
    assert_eq!(status_of(&lock(&fx.shared), &task.task_id), "completed");
    let settlement: i64 = lock(&fx.shared)
        .query_row(
            "SELECT COUNT(*) FROM task_settlements WHERE task_id = ?1",
            params![task.task_id],
            |row| row.get(0),
        )
        .expect("settlement count");
    assert_eq!(settlement, 1, "联动失败不影响已落账结算");
    assert!(
        outcome
            .hook_diagnostics
            .iter()
            .any(|error| error.code() == "ERR_SETTLE_HOOK_DIAGNOSTICS"),
        "{:?}",
        outcome.hook_diagnostics
    );
}

#[test]
fn production_constructor_assembles_the_settle_context_in_process() {
    let fx = fixture();
    let clock = fixed_clock();
    create_spec(
        &fx,
        "settle-spec",
        vec![GoalInput {
            title: "目标一".to_owned(),
            brief: None,
            acs: vec!["判据甲达成".to_owned()],
        }],
    );
    let task = add(
        &lock(&fx.shared),
        &clock,
        "settle-spec",
        "生产构造结算",
        None,
        &[],
        None,
        false,
    );
    let claimed = expect_claimed(step(&fx, &clock, "settle-spec").expect("claim"));

    let hook = settle::settle_hook(SettleContext::new(
        PROJECT_KEY.to_owned(),
        "settle-spec".to_owned(),
        claimed.local_id.clone(),
        SubmitResult::Success,
        None,
        Vec::new(),
        None,
        None,
        fx.project_root.clone(),
        settle::shared_conn_factory(fx.db_path.clone()),
    ));
    let mut guard = lock(&fx.shared);
    forge_task::submit::submit_with_hook(
        &mut guard,
        &clock,
        &SubmitInput {
            project_key: PROJECT_KEY,
            slug: "settle-spec",
            local_id: &claimed.local_id,
            result: SubmitResult::Success,
            summary: Some("生产构造结算"),
            blocked: None,
            ac_results_json: None,
            commit_hash: None,
            files: None,
            file_groups: None,
            gates: None,
            evidence: None,
            evidence_debt: None,
            checkout_root: Some(fx.project_root.to_string_lossy().as_ref()),
            session_id: Some(SESSION),
            key_decisions: &[],
            notes: None,
        },
        Some(&hook),
    )
    .expect("submit with hook");
    drop(guard);
    assert_eq!(status_of(&lock(&fx.shared), &task.task_id), "completed");
    let settled: i64 = lock(&fx.shared)
        .query_row(
            "SELECT COUNT(*) FROM dispatch_events \
             WHERE project_key = ?1 AND event_type = 'attempt.settled'",
            params![PROJECT_KEY],
            |row| row.get(0),
        )
        .expect("attempt.settled count");
    assert_eq!(settled, 1, "生产构造的五步后处理照常落账");
}

#[test]
fn auto_restore_on_submit_resolves_blocked_escalations_and_prevents_revival() {
    use forge_dispatch::escalations::{EscalationOpenInput, fold_open, open_escalation};
    use forge_dispatch::events::{EventLog, Stream};

    let fx = fixture();
    let clock = clock_at(FIXED_NOW);
    let source = add(
        &lock(&fx.shared),
        &clock,
        "settle-spec",
        "源任务",
        None,
        &[],
        None,
        false,
    );
    let claimed_source = expect_claimed(step(&fx, &clock, "settle-spec").expect("claim source"));
    assert_eq!(claimed_source.task_id, source.task_id);

    let blocked_hook = settle::settle_hook(SettleContext::with_clock_and_runner(
        Arc::new(clock_at(FIXED_NOW)),
        git_runner("main", vec!["main"]),
        PROJECT_KEY.to_owned(),
        "settle-spec".to_owned(),
        claimed_source.local_id.clone(),
        SubmitResult::Blocked,
        None,
        Vec::new(),
        None,
        None,
        fx.project_root.clone(),
        settle::shared_conn_factory(fx.db_path.clone()),
    ));
    {
        let mut guard = lock(&fx.shared);
        forge_task::submit::submit_with_hook(
            &mut guard,
            &clock,
            &SubmitInput {
                project_key: PROJECT_KEY,
                slug: "settle-spec",
                local_id: &claimed_source.local_id,
                result: SubmitResult::Blocked,
                summary: None,
                blocked: Some(forge_task::submit::BlockedInfo {
                    reason: "需要修复卡",
                    kind: None,
                    recurrence_of: None,
                }),
                ac_results_json: None,
                commit_hash: None,
                files: None,
                file_groups: None,
                gates: None,
                evidence: None,
                evidence_debt: None,
                checkout_root: Some(fx.project_root.to_string_lossy().as_ref()),
                session_id: Some(SESSION),
                key_decisions: &[],
                notes: None,
            },
            Some(&blocked_hook),
        )
        .expect("blocked submit");
    }
    let claimed_fix = expect_claimed(step(&fx, &clock, "settle-spec").expect("claim fix"));
    assert_eq!(claimed_fix.local_id, "fix-1");
    {
        let guard = lock(&fx.shared);
        open_escalation(
            &guard,
            &clock,
            &EscalationOpenInput {
                project_key: PROJECT_KEY,
                slug: "settle-spec",
                kind: "escalated",
                task_id: &source.task_id,
                local_id: &source.local_id,
                detail: "旧待裁决",
                session_id: None,
            },
        )
        .expect("open escalation");
    }

    let fix_hook = settle::settle_hook(SettleContext::with_clock_and_runner(
        Arc::new(clock_at(FIXED_NOW)),
        git_runner("main", vec!["main"]),
        PROJECT_KEY.to_owned(),
        "settle-spec".to_owned(),
        claimed_fix.local_id.clone(),
        SubmitResult::Success,
        None,
        Vec::new(),
        None,
        None,
        fx.project_root.clone(),
        settle::shared_conn_factory(fx.db_path.clone()),
    ));
    let outcome = {
        let mut guard = lock(&fx.shared);
        forge_task::submit::submit_with_hook(
            &mut guard,
            &clock,
            &SubmitInput {
                project_key: PROJECT_KEY,
                slug: "settle-spec",
                local_id: &claimed_fix.local_id,
                result: SubmitResult::Success,
                summary: Some("修复完成"),
                blocked: None,
                ac_results_json: None,
                commit_hash: None,
                files: None,
                file_groups: None,
                gates: None,
                evidence: None,
                evidence_debt: None,
                checkout_root: Some(fx.project_root.to_string_lossy().as_ref()),
                session_id: Some(SESSION),
                key_decisions: &[],
                notes: None,
            },
            Some(&fix_hook),
        )
        .expect("submit fix")
    };
    assert_eq!(outcome.hook_diagnostics.len(), 0);
    assert_eq!(
        outcome.restored,
        vec![forge_task::fixchain::RestoredTaskRef {
            task_id: source.task_id.clone(),
            slug: "settle-spec".to_owned(),
            local_id: source.local_id.clone(),
        }]
    );
    assert_eq!(status_of(&lock(&fx.shared), &source.task_id), "pending");

    {
        let guard = lock(&fx.shared);
        forge_task::transition::transition_via_tool(
            &guard,
            &clock,
            &forge_task::transition::TransitionInput {
                project_key: PROJECT_KEY,
                task_id: &source.task_id,
                to_status: forge_task::machines::TaskStatus::Blocked,
                reason: "再次受阻",
            },
        )
        .expect("re-block source");
        let events = EventLog::new(&guard, &clock)
            .list_by_scope(PROJECT_KEY, Stream::Escalation, Some("settle-spec"))
            .expect("list escalations");
        let open = fold_open(&events, &|task_id| {
            (task_id == source.task_id).then(|| "blocked".to_owned())
        });
        assert_eq!(open.len(), 0);
    }
}
