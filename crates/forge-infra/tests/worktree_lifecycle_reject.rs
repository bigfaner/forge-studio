#![cfg(test)]

mod worktree_support;

use std::path::Path;

use forge_infra::ports::CommandRunner;
use forge_infra::worktree::{CreateRequest, WorktreeDeps, WorktreeError, create};

use worktree_support::{TempRepo, init_repo, run_git};

fn deps(repo: &TempRepo) -> WorktreeDeps<'_> {
    WorktreeDeps {
        runner: &repo.runner,
        canonicalize: &repo.canonicalize,
    }
}

struct RejectRequest<'a> {
    name: &'a str,
    cwd: &'a Path,
    from: Option<&'a str>,
}

impl<'a> RejectRequest<'a> {
    fn into_request(self) -> CreateRequest<'a> {
        CreateRequest {
            cwd: self.cwd,
            name: self.name,
            branch: None,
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

fn write_calls(repo: &TempRepo) -> Vec<Vec<String>> {
    repo.runner
        .records()
        .into_iter()
        .filter(|call| match call.args.first().map(String::as_str) {
            Some("worktree") => matches!(
                call.args.get(1).map(String::as_str),
                Some("add" | "remove" | "prune" | "move")
            ),
            Some("branch") => call
                .args
                .get(1)
                .map(String::as_str)
                .is_none_or(|arg| !arg.starts_with("--")),
            _ => false,
        })
        .map(|call| call.args)
        .collect()
}

#[test]
fn missing_explicit_source_rejects_with_zero_write_calls() {
    let repo = seeded_repo();
    repo.runner.clear_records();
    let error = create(
        &deps(&repo),
        &RejectRequest {
            name: "wt-missing",
            cwd: repo.path(),
            from: Some("no-such-branch"),
        }
        .into_request(),
    )
    .expect_err("显式来源分支不存在须拒绝创建");
    assert!(
        matches!(error, WorktreeError::SourceBranchMissing),
        "实际：{error:?}"
    );
    assert_eq!(error.code(), "ERR_SOURCE_BRANCH_MISSING");
    assert!(
        write_calls(&repo).is_empty(),
        "拒绝路径不得有任何 git 写调用：{:?}",
        write_calls(&repo)
    );
    assert_eq!(
        local_branches(&repo),
        vec!["main".to_owned()],
        "不得新建分支"
    );
    assert!(
        !repo.path().join("no-such-branch").exists(),
        "默认目标路径不得残留"
    );
}

#[test]
fn unborn_repository_without_source_rejects_with_zero_write_calls() {
    let repo = init_repo();
    repo.runner.clear_records();
    let error = create(
        &deps(&repo),
        &RejectRequest {
            name: "wt-unborn",
            cwd: repo.path(),
            from: None,
        }
        .into_request(),
    )
    .expect_err("unborn 空仓未指定来源须拒绝创建");
    assert!(
        matches!(error, WorktreeError::UnbornRepository),
        "实际：{error:?}"
    );
    assert_eq!(error.code(), "ERR_UNBORN_REPOSITORY");
    assert!(
        write_calls(&repo).is_empty(),
        "拒绝路径不得有任何 git 写调用：{:?}",
        write_calls(&repo)
    );
    assert!(local_branches(&repo).is_empty(), "不得新建分支");
    assert!(
        !repo.path().join("wt-unborn").exists(),
        "默认目标路径不得残留"
    );
}

#[test]
fn explicit_source_still_creates_when_source_exists() {
    let repo = seeded_repo();
    run_git(&repo, &["branch", "base", "HEAD"]);
    let outcome = create(
        &deps(&repo),
        &RejectRequest {
            name: "wt-ok",
            cwd: repo.path(),
            from: Some("base"),
        }
        .into_request(),
    )
    .expect("显式来源存在时创建应成功");
    assert!(outcome.created);
    assert!(local_branches(&repo).iter().any(|b| b == "wt-ok"));
}

fn rev_parse_verify_calls(repo: &TempRepo) -> Vec<worktree_support::RecordedCall> {
    repo.runner
        .records()
        .into_iter()
        .filter(|call| {
            call.args.first().map(String::as_str) == Some("rev-parse")
                && call.args.get(1).map(String::as_str) == Some("--verify")
        })
        .collect()
}

#[test]
fn injected_source_probe_exit_failure_maps_to_source_branch_missing() {
    let repo = seeded_repo();
    repo.runner
        .fail_exit(vec!["rev-parse", "--verify"], 128, "fatal: injected");
    let error = create(
        &deps(&repo),
        &RejectRequest {
            name: "wt-inject",
            cwd: repo.path(),
            from: Some("base"),
        }
        .into_request(),
    )
    .expect_err("rev-parse 非零退出须按来源缺失拒绝");
    assert!(
        matches!(error, WorktreeError::SourceBranchMissing),
        "实际：{error:?}"
    );
}

#[test]
fn injected_source_probe_spawn_failure_maps_to_git_command_failed() {
    let repo = seeded_repo();
    repo.runner
        .fail_spawn(vec!["rev-parse", "--verify"], "spawn blocked");
    let error = create(
        &deps(&repo),
        &RejectRequest {
            name: "wt-spawn",
            cwd: repo.path(),
            from: Some("base"),
        }
        .into_request(),
    )
    .expect_err("rev-parse 无法启动须映射 git 命令失败");
    assert!(
        matches!(error, WorktreeError::GitCommandFailed { .. }),
        "实际：{error:?}"
    );
}

#[test]
fn injected_source_probe_timeout_maps_to_git_command_failed() {
    let repo = seeded_repo();
    repo.runner.fail_timeout(vec!["rev-parse", "--verify"]);
    let error = create(
        &deps(&repo),
        &RejectRequest {
            name: "wt-timeout",
            cwd: repo.path(),
            from: Some("base"),
        }
        .into_request(),
    )
    .expect_err("rev-parse 无法完成须映射 git 命令失败");
    assert!(
        matches!(error, WorktreeError::GitCommandFailed { .. }),
        "实际：{error:?}"
    );
    let probes = rev_parse_verify_calls(&repo);
    assert_eq!(probes.len(), 1, "须恰有一次来源探测");
    assert_eq!(probes[0].program, "git");
    assert_eq!(probes[0].timeout, None);
}
