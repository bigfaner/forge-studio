//! 结算后处理（spec 2.10，design §4）：实现 task-kernel 的 `SettleHook`。
//!
//! 回调在结算事务提交后被调用恰一次、失败不回滚：不带连接，经 [`SettleConnFactory`]
//! 开独立连接写库（结算调用方持锁连接不可重入）；结算入参由 [`SettleContext`] 闭包
//! 捕获；回调内不 panic，五步全部 fail-soft，失败聚合成
//! `TaskError::SettleHookDiagnostics` 折进 `outcome.hook_diagnostics`。
//! 五步顺序对齐 dsh 的结算判定序：①分支校验（纯文档豁免，失败
//! completed → interrupted，转移也失败则 `escalation.opened(branch_check_rollback_failed)`）
//! → ②修正波（去重键 `run.opened.base_wave_seq`）→ ③报告回收 → ④欠账派生 →
//! ⑤Spec 联动；入口另写 `attempt.settled` 与 `progress`。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_infra::ports::{Clock, CommandRunner, SystemClock, SystemRunner};
use forge_task::add::{AddTaskInput, add_task};
use forge_task::checkpoints::{
    AppendCheckpointInput, CheckpointMark, CheckpointSnapshots, append_checkpoint,
};
use forge_task::errors::TaskError;
use forge_task::machines::TaskAction;
use forge_task::submit::{SettleHook, SubmitOutcome, SubmitResult};
use forge_task::transition::{TransitionInput, transition_programmatic};
use rusqlite::{Connection, OptionalExtension, params};

use crate::attempts::{AttemptSettledPayload, fold as fold_attempts};
use crate::claim::{ProgressPayload, container_counts};
use crate::errors::DispatchError;
use crate::escalations::{
    BRANCH_CHECK_KIND, EscalationOpenInput, open_escalation, resolve_for_restored,
};
use crate::events::{DispatchAppend, EventLog, EventType, ProgressScenario, Stream};
use crate::linkage;
use crate::runs::RunOpenedPayload;

/// 恒定工作纪律进度台账文件名（进度账不是结算报告，豁免回收）。
pub const RESUME_FILE_NAME: &str = "resume.md";

/// 结算后处理写库连接工厂：生产装配按库文件路径开共享连接（独立于调用方持锁连接）。
pub type SettleConnFactory =
    Arc<dyn Fn() -> Result<forge_db::SharedConn, DispatchError> + Send + Sync>;

/// 生产连接工厂：三域同链开库（spec / task-loop / forge-studio）。
#[must_use]
pub fn shared_conn_factory(db_path: PathBuf) -> SettleConnFactory {
    Arc::new(move || {
        let spec_migrations = forge_spec::migrations::spec_migrations();
        let task_migrations = forge_task::migrations::task_migrations();
        let dispatch_migrations = crate::migrations::dispatch_migrations();
        forge_db::open_shared(
            &db_path,
            &[
                (
                    forge_spec::migrations::SPEC_DOMAIN,
                    spec_migrations.as_slice(),
                ),
                (
                    forge_task::migrations::TASK_DOMAIN,
                    task_migrations.as_slice(),
                ),
                (
                    crate::migrations::STUDIO_DOMAIN,
                    dispatch_migrations.as_slice(),
                ),
            ],
            "1970-01-01",
        )
        .map_err(|error| {
            DispatchError::HookConnUnavailable(format!("{}：{error}", db_path.display()))
        })
    })
}

/// 欠账申报快照（`EvidenceDebt` 的owned 形态，供闭包捕获）。
#[derive(Debug, Clone)]
pub struct DebtDeclaration {
    pub suite: String,
    pub specs: Vec<String>,
    pub note: Option<String>,
}

/// 报告回收的两端路径：任务运行时目录与规格问题目录（装配层按 forge_dirs 单源解析）。
#[derive(Debug, Clone)]
pub struct ReportRecoveryPaths {
    pub task_dir: PathBuf,
    pub issues_dir: PathBuf,
}

/// 结算后处理上下文：本次结算入参快照 + 依赖注入面。
#[derive(Clone)]
pub struct SettleContext {
    pub project_key: String,
    pub slug: String,
    pub local_id: String,
    pub result: SubmitResult,
    pub commit_hash: Option<String>,
    /// 顶层改动文件清单（纯文档豁免的判据面）。
    pub files: Vec<String>,
    pub evidence_debt: Option<DebtDeclaration>,
    pub report_paths: Option<ReportRecoveryPaths>,
    pub project_root: PathBuf,
    pub conn_factory: SettleConnFactory,
    clock: Arc<dyn Clock>,
    runner: Arc<dyn CommandRunner>,
}

impl SettleContext {
    /// 生产构造：装配 forge-infra 的系统时钟与命令执行器。
    #[must_use]
    #[expect(
        clippy::too_many_arguments,
        reason = "结算入参快照逐项承载，装配点展开最直白"
    )]
    pub fn new(
        project_key: String,
        slug: String,
        local_id: String,
        result: SubmitResult,
        commit_hash: Option<String>,
        files: Vec<String>,
        evidence_debt: Option<DebtDeclaration>,
        report_paths: Option<ReportRecoveryPaths>,
        project_root: PathBuf,
        conn_factory: SettleConnFactory,
    ) -> Self {
        Self::with_clock_and_runner(
            Arc::new(SystemClock),
            Arc::new(SystemRunner),
            project_key,
            slug,
            local_id,
            result,
            commit_hash,
            files,
            evidence_debt,
            report_paths,
            project_root,
            conn_factory,
        )
    }

    /// 测试注入构造：替身时钟与执行器只经构造参数进入。
    #[must_use]
    #[expect(
        clippy::too_many_arguments,
        reason = "结算入参快照逐项承载，装配点展开最直白"
    )]
    pub fn with_clock_and_runner(
        clock: Arc<dyn Clock>,
        runner: Arc<dyn CommandRunner>,
        project_key: String,
        slug: String,
        local_id: String,
        result: SubmitResult,
        commit_hash: Option<String>,
        files: Vec<String>,
        evidence_debt: Option<DebtDeclaration>,
        report_paths: Option<ReportRecoveryPaths>,
        project_root: PathBuf,
        conn_factory: SettleConnFactory,
    ) -> Self {
        Self {
            project_key,
            slug,
            local_id,
            result,
            commit_hash,
            files,
            evidence_debt,
            report_paths,
            project_root,
            conn_factory,
            clock,
            runner,
        }
    }
}

impl std::fmt::Debug for SettleContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettleContext")
            .field("project_key", &self.project_key)
            .field("slug", &self.slug)
            .field("local_id", &self.local_id)
            .finish_non_exhaustive()
    }
}

/// 诊断条目：存在 failure 才聚合进 `hook_diagnostics`，纯信息不改写回执诊断。
struct Diagnostic {
    line: String,
    failure: bool,
}

fn info(diagnostics: &mut Vec<Diagnostic>, line: String) {
    diagnostics.push(Diagnostic {
        line,
        failure: false,
    });
}

fn failure(diagnostics: &mut Vec<Diagnostic>, line: String) {
    diagnostics.push(Diagnostic {
        line,
        failure: true,
    });
}

/// 装配 `SettleHook`：内核在结算事务提交后调用恰一次。
#[must_use]
pub fn settle_hook(ctx: SettleContext) -> SettleHook {
    Arc::new(move |outcome: &SubmitOutcome| {
        let mut diagnostics: Vec<Diagnostic> = Vec::new();
        if let Err(error) = run_settle_steps(&ctx, outcome, &mut diagnostics) {
            failure(&mut diagnostics, format!("[{}] {error}", error.code()));
        }
        if diagnostics.iter().any(|entry| entry.failure) {
            Err(TaskError::SettleHookDiagnostics {
                diagnostics: diagnostics.into_iter().map(|entry| entry.line).collect(),
            })
        } else {
            Ok(())
        }
    })
}

fn run_settle_steps(
    ctx: &SettleContext,
    outcome: &SubmitOutcome,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(), DispatchError> {
    let shared = (ctx.conn_factory)()?;
    let guard = shared.lock().map_err(|_| DispatchError::PoisonedLock)?;
    let conn = &*guard;
    close_attempt(conn, ctx.clock.as_ref(), ctx, outcome, diagnostics)?;
    step_resolve_restored_escalations(conn, ctx.clock.as_ref(), ctx, outcome, diagnostics);
    step_branch_check(conn, ctx.clock.as_ref(), ctx, outcome, diagnostics)?;
    step_wave_checkpoint(conn, ctx.clock.as_ref(), ctx, outcome, diagnostics)?;
    if ctx.result == SubmitResult::Success {
        step_report_recovery(ctx, diagnostics);
        step_debt_derivation(conn, ctx.clock.as_ref(), ctx, diagnostics)?;
    }
    step_spec_linkage(conn, ctx.clock.as_ref(), ctx, diagnostics);
    Ok(())
}

/// 回调入口：封口当前执行尝试（`attempt.settled`）并追加进度事件。
fn close_attempt(
    conn: &Connection,
    clock: &dyn Clock,
    ctx: &SettleContext,
    outcome: &SubmitOutcome,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(), DispatchError> {
    let log = EventLog::new(conn, clock);
    let events = log.list_by_scope(&ctx.project_key, Stream::Attempt, Some(&ctx.slug))?;
    let records = fold_attempts(&events);
    let open_attempt = records.iter().rev().find(|record| {
        record.claim.task_id == outcome.task_id
            && record.terminal_status.is_none()
            && !record.released
    });
    let Some(record) = open_attempt else {
        failure(
            diagnostics,
            format!(
                "[attempt.settled] no open attempt for {}/{}, settlement {} not reflected in the attempt stream",
                ctx.slug, ctx.local_id, outcome.settlement_id
            ),
        );
        return Ok(());
    };
    let terminal_status = match ctx.result {
        SubmitResult::Success => "completed",
        SubmitResult::Blocked => "blocked",
    };
    log.append(&DispatchAppend {
        project_key: ctx.project_key.clone(),
        slug: Some(ctx.slug.clone()),
        event_type: EventType::AttemptSettled,
        entity_id: Some(record.attempt_id.clone()),
        session_id: record.session_id.clone(),
        payload: serde_json::to_value(AttemptSettledPayload {
            task_id: outcome.task_id.clone(),
            local_id: ctx.local_id.clone(),
            terminal_status: terminal_status.to_owned(),
        })?,
    })?;
    let scenario = match ctx.result {
        SubmitResult::Success => ProgressScenario::TaskComplete,
        SubmitResult::Blocked => ProgressScenario::BlockedWithFix,
    };
    log.append(&DispatchAppend {
        project_key: ctx.project_key.clone(),
        slug: Some(ctx.slug.clone()),
        event_type: EventType::Progress(scenario),
        entity_id: Some(outcome.task_id.clone()),
        session_id: record.session_id.clone(),
        payload: serde_json::to_value(ProgressPayload {
            verb: scenario.as_str().to_owned(),
            status: terminal_status.to_owned(),
            local_id: Some(ctx.local_id.clone()),
            counts: container_counts(conn, &ctx.project_key, &ctx.slug)?,
        })?,
    })?;
    Ok(())
}

fn step_resolve_restored_escalations(
    conn: &Connection,
    clock: &dyn Clock,
    ctx: &SettleContext,
    outcome: &SubmitOutcome,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if outcome.restored.is_empty() {
        return;
    }
    let reason = format!("前置任务 {}/{} 完成后自动恢复", ctx.slug, ctx.local_id);
    match resolve_for_restored(conn, clock, &ctx.project_key, &outcome.restored, &reason) {
        Ok(resolved) => {
            for (local_id, kinds) in resolved {
                info(
                    diagnostics,
                    format!(
                        "[escalation.resolved] 自动恢复 {}/{local_id} 解除 {}",
                        ctx.slug,
                        kinds.join(", ")
                    ),
                );
            }
        }
        Err(error) => failure(
            diagnostics,
            format!("[escalation.resolved] 自动恢复解除待裁决失败：{error}"),
        ),
    }
}

/// 纯文档豁免判据：files 全量归属 `.forge/docs/`（反斜杠归一后前缀判定）。
#[must_use]
pub fn docs_only(files: &[String]) -> bool {
    !files.is_empty()
        && files
            .iter()
            .all(|file| file.replace('\\', "/").starts_with(".forge/docs/"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum LandingVerdict {
    Ok {
        branch: String,
    },
    DetachedHead,
    NotContained {
        branch: String,
        containing: Vec<String>,
    },
    GitUnavailable(String),
}

impl LandingVerdict {
    fn describe(&self) -> String {
        match self {
            Self::Ok { branch } => format!("检出分支 {branch} 可达该提交"),
            Self::DetachedHead => "主检出处于游离 HEAD".to_owned(),
            Self::NotContained { branch, containing } => format!(
                "检出分支 {branch}，提交可达分支：{}",
                if containing.is_empty() {
                    "任一本地分支均不可达".to_owned()
                } else {
                    containing.join(", ")
                }
            ),
            Self::GitUnavailable(error) => format!("git 核验故障：{error}"),
        }
    }
}

/// git 真核验（主检出现场）：空检出分支 = 游离 HEAD 按失败处理。
fn verify_commit_landing(
    runner: &dyn CommandRunner,
    root: &Path,
    commit_hash: &str,
) -> LandingVerdict {
    let run = |args: &[&str]| -> Result<String, String> {
        let output = runner
            .run("git", args, Some(root))
            .map_err(|error| error.message)?;
        if output.code != 0 {
            return Err(output.stderr.trim().to_owned());
        }
        Ok(output.stdout)
    };
    let branch = match run(&["branch", "--show-current"]) {
        Ok(branch) => branch.trim().to_owned(),
        Err(error) => return LandingVerdict::GitUnavailable(error),
    };
    if branch.is_empty() {
        return LandingVerdict::DetachedHead;
    }
    let containing = match run(&[
        "branch",
        "--contains",
        commit_hash,
        "--format=%(refname:short)",
    ]) {
        Ok(stdout) => stdout
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>(),
        Err(error) => return LandingVerdict::GitUnavailable(error),
    };
    if containing.contains(&branch) {
        LandingVerdict::Ok { branch }
    } else {
        LandingVerdict::NotContained { branch, containing }
    }
}

/// 步骤 ①：提交分支校验（success 且带提交哈希才核验；纯文档豁免）。
fn step_branch_check(
    conn: &Connection,
    clock: &dyn Clock,
    ctx: &SettleContext,
    outcome: &SubmitOutcome,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(), DispatchError> {
    if ctx.result != SubmitResult::Success {
        return Ok(());
    }
    let Some(commit_hash) = ctx.commit_hash.as_deref().filter(|hash| !hash.is_empty()) else {
        return Ok(());
    };
    if docs_only(&ctx.files) {
        return Ok(());
    }
    let verdict = verify_commit_landing(ctx.runner.as_ref(), &ctx.project_root, commit_hash);
    if matches!(verdict, LandingVerdict::Ok { .. }) {
        return Ok(());
    }
    let reason = format!(
        "[settle-cwd-pin] 提交分支校验未通过：提交 {commit_hash} 不在检出分支上（{}），结算拒绝——任务转已中断后按改动性质重新提交",
        verdict.describe()
    );
    let transition = transition_programmatic(
        conn,
        clock,
        &TransitionInput {
            project_key: &ctx.project_key,
            task_id: &outcome.task_id,
            to_status: forge_task::machines::TaskStatus::Interrupted,
            reason: &reason,
        },
        TaskAction::RejectLanding,
    );
    if let Err(error) = transition {
        let detail = format!("{reason}；转移失败：{error}");
        open_escalation(
            conn,
            clock,
            &EscalationOpenInput {
                project_key: &ctx.project_key,
                slug: &ctx.slug,
                kind: BRANCH_CHECK_KIND,
                task_id: &outcome.task_id,
                local_id: &ctx.local_id,
                detail: &detail,
                session_id: None,
            },
        )?;
        failure(
            diagnostics,
            format!(
                "[escalation.opened(branch_check_rollback_failed)] {reason}；转移失败：{error}"
            ),
        );
        return Ok(());
    }
    failure(diagnostics, reason);
    Ok(())
}

/// 波次去重判据：最大波次号严格大于本开启基准波次号即去重（整数比较零歧义）。
#[must_use]
pub fn wave_due(base_wave_seq: u32, current_max_wave_seq: u32) -> bool {
    current_max_wave_seq <= base_wave_seq
}

/// 本开启的基准波次号：最近一次 `run.opened` 的 `base_wave_seq`（从未开启按 0）。
#[must_use]
pub fn base_wave_seq_of(events: &[crate::events::DispatchEvent]) -> u32 {
    events
        .iter()
        .rev()
        .find(|event| event.event_type == EventType::RunOpened)
        .and_then(|event| serde_json::from_str::<RunOpenedPayload>(&event.payload_json).ok())
        .map_or(0, |payload| payload.base_wave_seq)
}

/// 容器波次快照（dsh `computeWaveSnapshot` 同口径，复核来源行不计）。
pub fn wave_snapshots(
    conn: &Connection,
    project_key: &str,
    slug: &str,
) -> Result<CheckpointSnapshots, DispatchError> {
    let mut statement = conn.prepare(
        "SELECT s.commit_hash, s.result, s.evidence_json FROM task_settlements s \
         JOIN task_tasks t ON t.id = s.task_id \
         WHERE t.project_key = ?1 AND t.slug = ?2",
    )?;
    let rows = statement
        .query_map(params![project_key, slug], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut commits_total = 0usize;
    let mut fixes_total = 0u64;
    let mut evidence_debts_total = 0u64;
    let mut seen_commits = std::collections::HashSet::new();
    for (commit_hash, result, evidence_json) in rows {
        if is_review_row(evidence_json.as_deref()) {
            continue;
        }
        if let Some(hash) = commit_hash.filter(|hash| !hash.is_empty())
            && seen_commits.insert(hash)
        {
            commits_total += 1;
        }
        if result == "blocked" {
            fixes_total += 1;
        }
        if evidence_json.is_some_and(|json| json.contains("\"evidenceDebt\"")) {
            evidence_debts_total += 1;
        }
    }
    let tasks_total = u64::try_from(conn.query_row(
        "SELECT COUNT(*) FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND task_status = 'completed'",
        params![project_key, slug],
        |row| row.get::<_, i64>(0),
    )?)
    .unwrap_or(u64::MAX);
    Ok(CheckpointSnapshots {
        tasks_total,
        commits_total: u64::try_from(commits_total).unwrap_or(u64::MAX),
        fixes_total,
        evidence_debts_total,
    })
}

fn is_review_row(evidence_json: Option<&str>) -> bool {
    evidence_json
        .and_then(|json| serde_json::from_str::<serde_json::Value>(json).ok())
        .and_then(|value| value.get("source")?.as_str().map(str::to_owned))
        .is_some_and(|source| source == "review")
}

/// 波次落点：基准波次判定 + 内核 `append_checkpoint` 幂等记 `review-wave-N`。
pub fn maybe_record_wave(
    conn: &Connection,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
    base_commit_hash: &str,
    snapshots: &CheckpointSnapshots,
) -> Result<Option<u32>, DispatchError> {
    let run_events =
        EventLog::new(conn, clock).list_by_scope(project_key, Stream::Run, Some(slug))?;
    let base = base_wave_seq_of(&run_events);
    let current_max = crate::runs::container_max_wave_seq(conn, project_key, slug)?;
    if !wave_due(base, current_max) {
        return Ok(None);
    }
    let outcome = append_checkpoint(
        conn,
        clock,
        &AppendCheckpointInput {
            project_key,
            slug,
            mark: CheckpointMark::ReviewWaveN,
            wave_seq: None,
            base_commit_hash,
            snapshots: *snapshots,
        },
    );
    match outcome {
        Ok(checkpoint) => Ok(checkpoint.wave_seq),
        Err(TaskError::CheckpointAlreadyExists { .. }) => Ok(None),
        Err(error) => Err(DispatchError::from(error)),
    }
}

/// 判据复核未达成的修正波落点（spec 2.10 第 2 步、裁决 35）；fail-soft 归调用方。
pub fn record_review_wave(
    conn: &Connection,
    clock: &dyn Clock,
    runner: &dyn CommandRunner,
    project_key: &str,
    slug: &str,
    project_root: &Path,
) -> Result<Option<u32>, DispatchError> {
    let snapshots = wave_snapshots(conn, project_key, slug)?;
    let base_commit = match runner.run("git", &["rev-parse", "HEAD"], Some(project_root)) {
        Ok(output) if output.code == 0 && !output.stdout.trim().is_empty() => {
            output.stdout.trim().to_owned()
        }
        _ => String::new(),
    };
    maybe_record_wave(conn, clock, project_key, slug, &base_commit, &snapshots)
}

/// 步骤 ②：修正波——基准提交取本次提交哈希，缺席回退 HEAD，两处皆空即跳过。
fn step_wave_checkpoint(
    conn: &Connection,
    clock: &dyn Clock,
    ctx: &SettleContext,
    outcome: &SubmitOutcome,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(), DispatchError> {
    let is_wave_point = match ctx.result {
        SubmitResult::Blocked => true,
        SubmitResult::Success => fix_of_task(conn, &outcome.task_id)?.is_some(),
    };
    if !is_wave_point {
        return Ok(());
    }
    let snapshots = wave_snapshots(conn, &ctx.project_key, &ctx.slug)?;
    let base_commit = base_commit_hash(ctx);
    let Some(base_commit) = base_commit else {
        info(
            diagnostics,
            format!(
                "[review-wave] skipped (no base commit) for {}/{}",
                ctx.slug, ctx.local_id
            ),
        );
        return Ok(());
    };
    if let Some(wave_seq) = maybe_record_wave(
        conn,
        clock,
        &ctx.project_key,
        &ctx.slug,
        &base_commit,
        &snapshots,
    )? {
        info(
            diagnostics,
            format!(
                "[review-wave] recorded review-wave-{wave_seq} for {}/{}",
                ctx.slug, ctx.local_id
            ),
        );
    }
    Ok(())
}

fn fix_of_task(conn: &Connection, task_id: &str) -> Result<Option<String>, DispatchError> {
    Ok(conn
        .query_row(
            "SELECT fix_of_task_id FROM task_tasks WHERE id = ?1 AND fix_of_task_id IS NOT NULL",
            params![task_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?)
}

fn base_commit_hash(ctx: &SettleContext) -> Option<String> {
    if let Some(hash) = ctx.commit_hash.as_deref().filter(|hash| !hash.is_empty()) {
        return Some(hash.to_owned());
    }
    match ctx
        .runner
        .run("git", &["rev-parse", "HEAD"], Some(&ctx.project_root))
    {
        Ok(output) if output.code == 0 => {
            let head = output.stdout.trim().to_owned();
            (!head.is_empty()).then_some(head)
        }
        _ => None,
    }
}

/// 步骤 ③：报告回收——顶层 `.md` 报告移入规格问题目录，原位置不再留存。
fn step_report_recovery(ctx: &SettleContext, diagnostics: &mut Vec<Diagnostic>) {
    let Some(paths) = ctx.report_paths.as_ref() else {
        return;
    };
    recover_reports_from(paths, &ctx.local_id, diagnostics);
}

fn recover_reports_from(
    paths: &ReportRecoveryPaths,
    local_id: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let entries = match std::fs::read_dir(&paths.task_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(error) => {
            failure(
                diagnostics,
                format!(
                    "[report-recovery] skipped (runtime dir unreadable): {}：{error}",
                    paths.task_dir.display()
                ),
            );
            return;
        }
    };
    let reports: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_file())
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "md")
        })
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_none_or(|name| name.to_string_lossy() != RESUME_FILE_NAME)
        })
        .collect();
    if reports.is_empty() {
        return;
    }
    if let Err(error) = std::fs::create_dir_all(&paths.issues_dir) {
        failure(
            diagnostics,
            format!(
                "[report-recovery] issues dir creation failed: {}：{error}",
                paths.issues_dir.display()
            ),
        );
        return;
    }
    for report in reports {
        let Some(name) = report.file_name().map(ToOwned::to_owned) else {
            continue;
        };
        let destination = paths.issues_dir.join(&name);
        match move_file(&report, &destination) {
            Ok(()) => {}
            Err(error) => failure(
                diagnostics,
                format!(
                    "[report-recovery] move failed for {local_id}/{}：{error}",
                    name.to_string_lossy()
                ),
            ),
        }
    }
}

fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    std::fs::copy(from, to).map_err(|error| error.to_string())?;
    std::fs::remove_file(from).map_err(|error| {
        let _ = std::fs::remove_file(to);
        error.to_string()
    })
}

/// 步骤 ④：欠账派生——经内核建测试欠账卡并依赖源卡，只继承 ui / public-api 档。
fn step_debt_derivation(
    conn: &Connection,
    clock: &dyn Clock,
    ctx: &SettleContext,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(), DispatchError> {
    let Some(debt) = ctx.evidence_debt.as_ref() else {
        return Ok(());
    };
    let source = source_task_identity(conn, &ctx.project_key, &ctx.slug, &ctx.local_id)?;
    let inherit_tiers = source
        .tiers
        .iter()
        .filter(|tier| matches!(tier.as_str(), "ui" | "public-api"))
        .cloned()
        .collect::<Vec<_>>();
    let specs_line = debt.specs.join(", ");
    let acceptance_criteria_json = serde_json::json!([format!(
        "在官方宿主内实际执行被测路径（e2e 套件 {}；spec：{specs_line}）并留取证产物（run-output/截图/trace 存盘），不得以单测运行替代",
        debt.suite
    )])
    .to_string();
    let brief = [
        format!(
            "任务 {}/{} 已完成实现与单元测试；本任务补做它尚未完成的真机 e2e 验证。",
            ctx.slug, ctx.local_id
        ),
        format!("e2e 套件：{}；待验证 spec：{specs_line}。", debt.suite),
    ]
    .into_iter()
    .chain(debt.note.clone().map(|note| format!("补充说明：{note}")))
    .chain([
        "本卡的结算门是验收判据中的真机取证：欠账声明不构成本卡的完成证据；真机 e2e 无法执行时如实以 result=blocked 上报。".to_owned(),
        "执行 e2e 并断言上述 spec；本任务创建时说明中没有 E2E_BASELINE_RED 行——遇失败不要默认当作本任务的回归，先区分三类原因（环境问题/断言过时/真实回归）再上报。".to_owned(),
    ])
    .collect::<Vec<_>>()
    .join("\n");
    let context_json = serde_json::json!({
        "E2E_DEBT_SOURCE": format!("{}/{}", ctx.slug, ctx.local_id),
        "E2E_DEBT_SPECS": specs_line,
    })
    .to_string();
    let tiers_json = (!inherit_tiers.is_empty())
        .then(|| serde_json::to_string(&inherit_tiers).unwrap_or_default());
    let added = add_task(
        conn,
        clock,
        &AddTaskInput {
            project_key: &ctx.project_key,
            slug: &ctx.slug,
            title: &format!("e2e 补充验证：{}", source.title),
            brief: Some(&brief),
            acceptance_criteria_json: Some(&acceptance_criteria_json),
            priority: Some("P1"),
            tiers_json: tiers_json.as_deref(),
            scope_json: None,
            context_json: Some(&context_json),
            depends_on: &[&ctx.local_id],
            source_task: None,
            block_source: false,
        },
    )?;
    info(
        diagnostics,
        format!(
            "[evidence-debt] derived test-run card {}/{} (dependsOn {}/{})",
            added.slug, added.local_id, ctx.slug, ctx.local_id
        ),
    );
    Ok(())
}

struct SourceTaskIdentity {
    title: String,
    tiers: Vec<String>,
}

fn source_task_identity(
    conn: &Connection,
    project_key: &str,
    slug: &str,
    local_id: &str,
) -> Result<SourceTaskIdentity, DispatchError> {
    let (title, tiers_json): (String, Option<String>) = conn.query_row(
        "SELECT title, tiers FROM task_tasks WHERE project_key = ?1 AND slug = ?2 AND local_id = ?3",
        params![project_key, slug, local_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let tiers = tiers_json
        .and_then(|json| serde_json::from_str::<Vec<String>>(&json).ok())
        .unwrap_or_default();
    Ok(SourceTaskIdentity { title, tiers })
}

/// 步骤 ⑤：Spec 联动（成功与受阻结算都跑）：推进目标与链式收口；失败只进诊断。
fn step_spec_linkage(
    conn: &Connection,
    clock: &dyn Clock,
    ctx: &SettleContext,
    diagnostics: &mut Vec<Diagnostic>,
) {
    match linkage::advance_on_settlement(conn, clock, &ctx.project_key, &ctx.slug) {
        Ok(lines) => {
            for line in lines {
                info(diagnostics, format!("[spec-linkage] {line}"));
            }
        }
        Err(error) => failure(
            diagnostics,
            format!(
                "[{}] spec linkage failed for {}/{}：{error}",
                error.code(),
                ctx.slug,
                ctx.local_id
            ),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{ReportRecoveryPaths, docs_only, recover_reports_from, wave_due};

    #[test]
    fn report_recovery_skips_missing_task_dir_and_reports_unreadable_dir() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let missing = ReportRecoveryPaths {
            task_dir: tmp.path().join("absent"),
            issues_dir: tmp.path().join("issues"),
        };
        let mut diagnostics = Vec::new();
        recover_reports_from(&missing, "1.4", &mut diagnostics);
        assert!(diagnostics.is_empty(), "不存在的 task_dir 应静默跳过");

        let file_blocker = tmp.path().join("not-a-dir");
        std::fs::write(&file_blocker, "blocker").expect("write blocker");
        let unreadable = ReportRecoveryPaths {
            task_dir: file_blocker,
            issues_dir: tmp.path().join("issues"),
        };
        recover_reports_from(&unreadable, "1.4", &mut diagnostics);
        assert_eq!(diagnostics.len(), 1);
        assert!(diagnostics[0].failure);
        assert!(
            diagnostics[0]
                .line
                .contains("[report-recovery] skipped (runtime dir unreadable)"),
            "{}",
            diagnostics[0].line
        );
    }

    #[test]
    fn docs_only_requires_non_empty_files_all_under_forge_docs() {
        assert!(docs_only(&[".forge/docs/a.md".to_owned()]));
        assert!(docs_only(&[
            ".forge/docs/a.md".to_owned(),
            ".forge\\docs\\b.md".to_owned()
        ]));
        assert!(!docs_only(&[]));
        assert!(!docs_only(&["src/lib.rs".to_owned()]));
        assert!(!docs_only(&[
            ".forge/docs/a.md".to_owned(),
            "src/lib.rs".to_owned()
        ]));
    }

    #[test]
    fn wave_dedup_is_a_pure_integer_comparison() {
        assert!(wave_due(0, 0));
        assert!(!wave_due(0, 1));
        assert!(!wave_due(1, 2));
        assert!(wave_due(2, 2));
    }
}
