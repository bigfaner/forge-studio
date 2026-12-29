//! git 身份与 fixed 证据反查集成测：经 ports::CommandRunner 注入脚本化成败态，
//! 断言反查回填、回退径与 fail-soft（双径全败 → 留空 + 留痕 + fixed 行照落）。

mod support;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use forge_infra::ports::{CommandRunner, RunError, RunOutput};
use forge_project::service::{BugOutcome, ResolveBugInput, SessionContext};
use support::reopen;
use support::write_fixtures::{
    FX_PROJECT, FixedClock, fx_db_file, fx_record_input, fx_session, seed_project_row,
};

#[cfg(test)]
const HIT_HASH: &str = "cccccccccccccccccccccccccccccccccccccccc";
#[cfg(test)]
const MISS_HASH: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

#[cfg(test)]
const PORCELAIN_HIT: &str = "worktree Z:\\repo\n\
HEAD 0123456789abcdef0123456789abcdef01234567\n\
branch refs/heads/main\n\
\n\
worktree Z:\\repo\\.forge\\worktrees\\plugins\n\
HEAD cccccccccccccccccccccccccccccccccccccccc\n\
branch refs/heads/plugins\n";

#[cfg(test)]
#[derive(Default)]
struct ScriptedRunner {
    responses: Mutex<HashMap<String, Result<String, RunError>>>,
}

#[cfg(test)]
impl ScriptedRunner {
    fn fail(&mut self, args: &str) {
        self.responses.lock().expect("responses lock").insert(
            args.to_owned(),
            Err(RunError {
                message: "injected git failure".to_owned(),
                timed_out: false,
            }),
        );
    }

    fn ok(&mut self, args: &str, stdout: &str) {
        self.responses
            .lock()
            .expect("responses lock")
            .insert(args.to_owned(), Ok(stdout.to_owned()));
    }
}

#[cfg(test)]
impl CommandRunner for ScriptedRunner {
    fn run(
        &self,
        program: &str,
        args: &[&str],
        _cwd: Option<&Path>,
    ) -> Result<RunOutput, RunError> {
        let key = args.join(" ");
        match self.responses.lock().expect("responses lock").get(&key) {
            Some(Ok(stdout)) => Ok(RunOutput {
                stdout: stdout.clone(),
                stderr: String::new(),
                code: 0,
            }),
            Some(Err(error)) => Err(RunError {
                message: error.message.clone(),
                timed_out: error.timed_out,
            }),
            None => Err(RunError {
                message: format!("unscripted git command: {program} {key}"),
                timed_out: false,
            }),
        }
    }
}

#[cfg(test)]
fn open_with(
    dir: &Path,
    runner: ScriptedRunner,
) -> (forge_project::service::BugService, Arc<Mutex<Vec<String>>>) {
    use forge_project::service::BugService;
    let traces = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&traces);
    let mut service =
        BugService::open(dir, Arc::new(runner), Arc::new(FixedClock)).expect("open service");
    service.set_on_git_soft_fail(Some(Box::new(move |message| {
        sink.lock().expect("trace lock").push(message.to_owned());
    })));
    seed_project_row(&service);
    (service, traces)
}

#[cfg(test)]
fn resolve_fixed(bug_id: &str, commit_hash: &str) -> ResolveBugInput {
    ResolveBugInput {
        project_key: FX_PROJECT.to_owned(),
        bug_id: bug_id.to_owned(),
        outcome: BugOutcome::Fixed,
        commit_hash: Some(commit_hash.to_owned()),
        fix_approach: Some("minimal fix applied".to_owned()),
        unresolved_reason: None,
        close_kind: None,
        close_reason: None,
        duplicate_of: None,
    }
}

#[test]
fn porcelain_hit_backfills_worktree_and_branch_outside_tx() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut runner = ScriptedRunner::default();
    runner.ok("worktree list --porcelain", PORCELAIN_HIT);
    let (service, traces) = open_with(dir.path(), runner);
    let bug_id = service
        .record_bug(
            &fx_record_input("evidence target", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;

    let card = service
        .resolve_bug(&resolve_fixed(&bug_id, HIT_HASH), &fx_session("fx", "fx"))
        .expect("resolve fixed");

    assert_eq!(
        card.row.worktree.as_deref(),
        Some(r"Z:\repo\.forge\worktrees\plugins")
    );
    assert_eq!(card.row.branch.as_deref(), Some("plugins"));
    assert!(traces.lock().expect("trace lock").is_empty());

    let conn = reopen(&fx_db_file(dir.path()));
    let (worktree, branch): (Option<String>, Option<String>) = conn
        .query_row(
            "SELECT worktree, branch FROM project_bugs WHERE id = ?1",
            [&bug_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("bug row");
    let fields: String = conn
        .query_row(
            "SELECT fields_changed_json FROM project_bug_revisions WHERE bug_id = ?1",
            [&bug_id],
            |row| row.get(0),
        )
        .expect("revision row");
    assert!(fields.contains("worktree"));
    assert!(fields.contains("branch"));
    assert_eq!(
        worktree.as_deref(),
        Some(r"Z:\repo\.forge\worktrees\plugins")
    );
    assert_eq!(branch.as_deref(), Some("plugins"));
}

#[test]
fn porcelain_miss_falls_back_to_branch_contains() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut runner = ScriptedRunner::default();
    runner.ok("worktree list --porcelain", PORCELAIN_HIT);
    runner.ok(
        "branch --contains bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "* feature/x\n",
    );
    let (service, traces) = open_with(dir.path(), runner);
    let bug_id = service
        .record_bug(
            &fx_record_input("fallback target", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;

    let card = service
        .resolve_bug(&resolve_fixed(&bug_id, MISS_HASH), &fx_session("fx", "fx"))
        .expect("resolve fixed");

    assert_eq!(card.row.worktree, None, "回退径 worktree 置空");
    assert_eq!(card.row.branch.as_deref(), Some("feature/x"));
    assert!(traces.lock().expect("trace lock").is_empty());
}

#[test]
fn runner_failure_keeps_evidence_absent_traces_and_lands_fixed_row() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut runner = ScriptedRunner::default();
    runner.fail("worktree list --porcelain");
    runner.fail("branch --contains bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
    let (service, traces) = open_with(dir.path(), runner);
    let bug_id = service
        .record_bug(
            &fx_record_input("fail-soft target", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card
        .row
        .id;

    let card = service
        .resolve_bug(&resolve_fixed(&bug_id, MISS_HASH), &fx_session("fx", "fx"))
        .expect("fixed 行照落");

    assert_eq!(card.row.bug_status, forge_project::repos::BugStatus::Fixed);
    assert_eq!(card.row.worktree, None);
    assert_eq!(card.row.branch, None);
    let traces = traces.lock().expect("trace lock");
    assert_eq!(traces.len(), 1, "双径全败恰好一条留痕");
    assert!(traces[0].contains("branch --contains"));
}

#[test]
fn reporter_resolution_falls_back_to_email_then_unknown_with_trace() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut runner = ScriptedRunner::default();
    runner.fail("config user.name");
    runner.ok("config user.email", "solo@example.com");
    let (service, _) = open_with(dir.path(), runner);
    let session = SessionContext {
        reporter_override: None,
        session_id: Some("fx-session".to_owned()),
    };

    let card = service
        .record_bug(&fx_record_input("identity email only", None), &session)
        .expect("record")
        .card;

    assert_eq!(card.row.reporter, "solo@example.com");
}

#[cfg(test)]
const HEAD_HASH: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn record_bug_captures_discovery_branch_and_head_from_git() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut runner = ScriptedRunner::default();
    runner.ok("rev-parse --abbrev-ref HEAD", "feature/x\n");
    runner.ok("rev-parse HEAD", &format!("{HEAD_HASH}\n"));
    let (service, _) = open_with(dir.path(), runner);
    let card = service
        .record_bug(
            &fx_record_input("discovery from git", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card;
    assert_eq!(card.row.branch.as_deref(), Some("feature/x"));
    assert_eq!(card.row.commit_hash.as_deref(), Some(HEAD_HASH));
}

#[test]
fn record_bug_prefers_caller_evidence_and_rejects_malformed_hash() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut runner = ScriptedRunner::default();
    runner.ok("rev-parse --abbrev-ref HEAD", "main\n");
    runner.ok("rev-parse HEAD", &format!("{HEAD_HASH}\n"));
    let (service, _) = open_with(dir.path(), runner);
    let mut input = fx_record_input("explicit evidence", None);
    input.branch = Some("reporter/branch".to_owned());
    input.commit_hash = Some(HIT_HASH.to_owned());
    let card = service
        .record_bug(&input, &fx_session("fx", "fx"))
        .expect("record")
        .card;
    assert_eq!(card.row.branch.as_deref(), Some("reporter/branch"));
    assert_eq!(card.row.commit_hash.as_deref(), Some(HIT_HASH));

    input.summary = "malformed hash".to_owned();
    input.commit_hash = Some("abc".to_owned());
    let error = service
        .record_bug(&input, &fx_session("fx", "fx"))
        .expect_err("malformed hash must be rejected");
    assert!(
        matches!(
            error,
            forge_project::errors::ProjectError::CommitHashInvalid(_)
        ),
        "expect CommitHashInvalid, got {error:?}"
    );
}

#[test]
fn record_bug_outside_git_leaves_evidence_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut runner = ScriptedRunner::default();
    runner.fail("rev-parse --abbrev-ref HEAD");
    runner.fail("rev-parse HEAD");
    let (service, _) = open_with(dir.path(), runner);
    let card = service
        .record_bug(
            &fx_record_input("outside git", None),
            &fx_session("fx", "fx"),
        )
        .expect("record")
        .card;
    assert_eq!(card.row.branch, None);
    assert_eq!(card.row.commit_hash, None);
}

#[test]
fn resolve_without_git_evidence_keeps_registered_branch() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut runner = ScriptedRunner::default();
    runner.fail("worktree list --porcelain");
    runner.fail("branch --contains bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
    let (service, _) = open_with(dir.path(), runner);
    let mut input = fx_record_input("keep branch", None);
    input.branch = Some("reporter/branch".to_owned());
    let bug_id = service
        .record_bug(&input, &fx_session("fx", "fx"))
        .expect("record")
        .card
        .row
        .id;

    let card = service
        .resolve_bug(&resolve_fixed(&bug_id, MISS_HASH), &fx_session("fx", "fx"))
        .expect("fixed 行照落");

    assert_eq!(card.row.branch.as_deref(), Some("reporter/branch"));
    assert_eq!(card.row.commit_hash.as_deref(), Some(MISS_HASH));
}
