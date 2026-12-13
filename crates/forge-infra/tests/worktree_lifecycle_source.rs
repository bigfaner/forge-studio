#![cfg(test)]

mod worktree_support;

use std::path::Path;
use std::time::Duration;

use forge_infra::ports::CommandRunner;
use forge_infra::worktree::{CreateRequest, WorktreeDeps, WorktreeDiagnostic, create};

use worktree_support::{TempRepo, add_origin, init_bare_remote, init_repo, run_git};

fn deps(repo: &TempRepo) -> WorktreeDeps<'_> {
    WorktreeDeps {
        runner: &repo.runner,
        canonicalize: &repo.canonicalize,
    }
}

struct SourceRequest<'a> {
    name: &'a str,
    cwd: &'a Path,
    branch: Option<&'a str>,
    from: Option<&'a str>,
}

impl<'a> SourceRequest<'a> {
    fn into_request(self) -> CreateRequest<'a> {
        CreateRequest {
            cwd: self.cwd,
            name: self.name,
            branch: self.branch,
            path: None,
            worktrees_root: None,
            from: self.from,
            includes: &[],
        }
    }
}

fn seeded_repo() -> TempRepo {
    let repo = init_repo();
    repo.write_file("README.md", "hello");
    repo.commit_all("init");
    repo
}

fn rev_sha(repo: &TempRepo, rev: &str) -> String {
    let output = repo
        .runner
        .run("git", &["rev-parse", rev], Some(repo.path()))
        .expect("git 子进程应可启动");
    assert_eq!(output.code, 0, "rev-parse {rev} 失败：{}", output.stderr);
    output.stdout.trim().to_owned()
}

fn tree_head(repo: &TempRepo, path: &Path) -> String {
    let output = repo
        .runner
        .run("git", &["rev-parse", "HEAD"], Some(path))
        .expect("git 子进程应可启动");
    assert_eq!(output.code, 0, "rev-parse HEAD 失败于 {path:?}");
    output.stdout.trim().to_owned()
}

fn local_branches(repo: &TempRepo) -> Vec<String> {
    let output = repo
        .runner
        .run(
            "git",
            &["branch", "--format=%(refname:short)"],
            Some(repo.path()),
        )
        .expect("git 子进程应可启动");
    assert_eq!(output.code, 0, "branch 列举失败：{}", output.stderr);
    output.stdout.lines().map(str::to_owned).collect()
}

fn fetch_calls(repo: &TempRepo) -> Vec<worktree_support::RecordedCall> {
    repo.runner
        .records()
        .into_iter()
        .filter(|call| call.args.first().map(String::as_str) == Some("fetch"))
        .collect()
}

#[test]
fn offline_origin_degrades_to_layer3_with_single_fetch_diagnostic() {
    let remote = init_bare_remote();
    let repo = seeded_repo();
    add_origin(&repo, remote.path());
    let head_sha = rev_sha(&repo, "HEAD");
    run_git(
        &repo,
        &[
            "remote",
            "set-url",
            "origin",
            repo.path()
                .join("no-such-remote")
                .to_string_lossy()
                .as_ref(),
        ],
    );
    repo.runner.clear_records();
    let outcome = create(
        &deps(&repo),
        &SourceRequest {
            name: "wt-offline",
            cwd: repo.path(),
            branch: None,
            from: None,
        }
        .into_request(),
    )
    .expect("fetch 失败须降级不阻断创建");
    assert!(outcome.created);
    assert_eq!(outcome.diagnostics.len(), 1, "须恰有一条降级诊断");
    match &outcome.diagnostics[0] {
        WorktreeDiagnostic::FetchPruneFailed { .. } => {
            assert_eq!(outcome.diagnostics[0].code(), "fetch_prune_failed");
        }
        other => panic!("诊断变体须为 FetchPruneFailed，实际：{other:?}"),
    }
    let fetches = fetch_calls(&repo);
    assert_eq!(fetches.len(), 1, "第二层须恰好一次 fetch 尝试");
    assert_eq!(fetches[0].args, vec!["fetch", "--prune", "origin"]);
    assert_eq!(fetches[0].program, "git");
    assert_eq!(fetches[0].timeout, Some(Duration::from_secs(60)));
    assert_eq!(
        tree_head(&repo, &outcome.path),
        head_sha,
        "降级后新树 HEAD 须等于当前 HEAD 提交"
    );
    assert!(local_branches(&repo).iter().any(|b| b == "wt-offline"));
}

fn with_origin(repo: &TempRepo) {
    let remote = init_bare_remote();
    add_origin(repo, remote.path());
}

#[test]
fn injected_fetch_exit_failure_degrades_with_exact_reason() {
    let repo = seeded_repo();
    let head_sha = rev_sha(&repo, "HEAD");
    with_origin(&repo);
    repo.runner
        .fail_exit(vec!["fetch"], 128, "fatal: injected offline");
    let outcome = create(
        &deps(&repo),
        &SourceRequest {
            name: "wt-exit",
            cwd: repo.path(),
            branch: None,
            from: None,
        }
        .into_request(),
    )
    .expect("fetch 非零退出须降级不阻断创建");
    assert_eq!(
        outcome.diagnostics,
        vec![WorktreeDiagnostic::FetchPruneFailed {
            reason: "fatal: injected offline".to_owned()
        }]
    );
    assert_eq!(tree_head(&repo, &outcome.path), head_sha);
}

#[test]
fn injected_fetch_timeout_degrades_with_exact_reason() {
    let repo = seeded_repo();
    let head_sha = rev_sha(&repo, "HEAD");
    with_origin(&repo);
    repo.runner.fail_timeout(vec!["fetch"]);
    let outcome = create(
        &deps(&repo),
        &SourceRequest {
            name: "wt-timeout",
            cwd: repo.path(),
            branch: None,
            from: None,
        }
        .into_request(),
    )
    .expect("fetch 超时须降级不阻断创建");
    assert_eq!(
        outcome.diagnostics,
        vec![WorktreeDiagnostic::FetchPruneFailed {
            reason: "注入超时".to_owned()
        }]
    );
    assert_eq!(tree_head(&repo, &outcome.path), head_sha);
}

#[test]
fn injected_fetch_spawn_failure_degrades_with_exact_reason() {
    let repo = seeded_repo();
    let head_sha = rev_sha(&repo, "HEAD");
    with_origin(&repo);
    repo.runner.fail_spawn(vec!["fetch"], "spawn blocked");
    let outcome = create(
        &deps(&repo),
        &SourceRequest {
            name: "wt-spawn",
            cwd: repo.path(),
            branch: None,
            from: None,
        }
        .into_request(),
    )
    .expect("fetch 无法启动须降级不阻断创建");
    assert_eq!(
        outcome.diagnostics,
        vec![WorktreeDiagnostic::FetchPruneFailed {
            reason: "spawn blocked".to_owned()
        }]
    );
    assert_eq!(tree_head(&repo, &outcome.path), head_sha);
}

#[test]
fn no_origin_skips_layer2_silently_with_zero_fetch_calls() {
    let repo = seeded_repo();
    let head_sha = rev_sha(&repo, "HEAD");
    repo.runner.clear_records();
    let outcome = create(
        &deps(&repo),
        &SourceRequest {
            name: "wt-noorigin",
            cwd: repo.path(),
            branch: None,
            from: None,
        }
        .into_request(),
    )
    .expect("无 origin 时创建应成功");
    assert!(outcome.created);
    assert_eq!(
        outcome.diagnostics,
        Vec::new(),
        "无 origin 不得产生任何诊断"
    );
    assert!(
        fetch_calls(&repo).is_empty(),
        "无 origin 时不得发起任何 fetch 调用"
    );
    assert_eq!(tree_head(&repo, &outcome.path), head_sha);
}

#[test]
fn explicit_source_branch_creates_new_branch_at_source_sha() {
    let repo = seeded_repo();
    repo.write_file("base.txt", "base");
    repo.commit_all("base");
    run_git(&repo, &["branch", "base-branch", "HEAD~1"]);
    let source_sha = rev_sha(&repo, "refs/heads/base-branch");
    repo.runner.clear_records();
    let outcome = create(
        &deps(&repo),
        &SourceRequest {
            name: "wt-from",
            cwd: repo.path(),
            branch: None,
            from: Some("base-branch"),
        }
        .into_request(),
    )
    .expect("显式来源分支创建应成功");
    assert!(outcome.created);
    assert_eq!(outcome.diagnostics, Vec::new());
    let add = repo
        .runner
        .records()
        .into_iter()
        .find(|call| {
            call.args.first().map(String::as_str) == Some("worktree")
                && call.args.get(1).map(String::as_str) == Some("add")
        })
        .expect("须执行 worktree add");
    let expected_path = outcome.path.to_string_lossy().into_owned();
    assert_eq!(
        add.args,
        vec![
            "worktree",
            "add",
            "-b",
            "wt-from",
            &expected_path,
            "base-branch"
        ],
        "第三层显式来源须映射 worktree add -b <分支> <路径> <来源>"
    );
    assert_eq!(
        tree_head(&repo, &outcome.path),
        source_sha,
        "新树 HEAD 须精确等于来源分支 SHA"
    );
    assert!(
        local_branches(&repo).iter().any(|b| b == "wt-from"),
        "须新建本地分支"
    );
}

#[test]
fn no_source_creates_new_branch_from_current_head_on_branch() {
    let repo = seeded_repo();
    let head_sha = rev_sha(&repo, "HEAD");
    repo.runner.clear_records();
    let outcome = create(
        &deps(&repo),
        &SourceRequest {
            name: "wt-head",
            cwd: repo.path(),
            branch: None,
            from: None,
        }
        .into_request(),
    )
    .expect("OnBranch HEAD 建新分支应成功");
    assert_eq!(tree_head(&repo, &outcome.path), head_sha);
    assert!(local_branches(&repo).iter().any(|b| b == "wt-head"));
}

#[test]
fn no_source_creates_new_branch_from_detached_head_commit() {
    let repo = seeded_repo();
    repo.write_file("extra.txt", "extra");
    repo.commit_all("extra");
    run_git(&repo, &["checkout", "--detach"]);
    let detached_sha = rev_sha(&repo, "HEAD");
    repo.runner.clear_records();
    let outcome = create(
        &deps(&repo),
        &SourceRequest {
            name: "wt-detached",
            cwd: repo.path(),
            branch: None,
            from: None,
        }
        .into_request(),
    )
    .expect("detached HEAD 建新分支应成功");
    assert_eq!(
        tree_head(&repo, &outcome.path),
        detached_sha,
        "detached HEAD 下新树 HEAD 须等于当前提交"
    );
    assert!(
        local_branches(&repo).iter().any(|b| b == "wt-detached"),
        "须从 detached 提交新建本地分支"
    );
}
