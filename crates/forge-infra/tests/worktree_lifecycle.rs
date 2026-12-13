#![cfg(test)]

mod worktree_support;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use forge_infra::ports::{Canonicalize, CommandRunner, RunSpec};
use forge_infra::worktree::{CreateRequest, WorktreeDeps, create};

use worktree_support::{TempRepo, init_repo};

fn deps(repo: &TempRepo) -> WorktreeDeps<'_> {
    WorktreeDeps {
        runner: &repo.runner,
        canonicalize: &repo.canonicalize,
    }
}

fn main_root(repo: &TempRepo) -> PathBuf {
    repo.canonicalize
        .canonical(repo.path())
        .expect("临时仓根应可 canonicalize")
}

fn request<'a>(
    _repo: &'a TempRepo,
    name: &'a str,
    cwd: &'a Path,
    branch: Option<&'a str>,
    worktrees_root: Option<&'a Path>,
) -> CreateRequest<'a> {
    CreateRequest {
        cwd,
        name,
        branch,
        path: None,
        worktrees_root,
        from: None,
        includes: &[],
    }
}

fn seeded_repo() -> TempRepo {
    let repo = init_repo();
    repo.write_file("README.md", "hello");
    repo.commit_all("init");
    repo
}

#[test]
fn create_from_main_checkout_lands_under_main_forge_worktrees() {
    let repo = seeded_repo();
    let outcome = create(
        &deps(&repo),
        &request(&repo, "wt-a", repo.path(), None, None),
    )
    .expect("主检出内创建应成功");
    assert!(outcome.created);
    assert_eq!(outcome.diagnostics, Vec::new());
    assert_eq!(
        outcome.path,
        main_root(&repo)
            .join(".forge")
            .join("worktrees")
            .join("wt-a")
    );
    let copied = fs::read_to_string(outcome.path.join("README.md")).expect("新树应检出初始提交");
    assert_eq!(copied, "hello");
}

#[test]
fn create_from_inside_existing_worktree_lands_under_main_checkout() {
    let repo = seeded_repo();
    let first = create(
        &deps(&repo),
        &request(&repo, "wt-one", repo.path(), None, None),
    )
    .expect("首个 worktree 应成功");
    let outcome = create(
        &deps(&repo),
        &request(&repo, "wt-two", &first.path, None, None),
    )
    .expect("已有 worktree 内创建应成功");
    assert_eq!(
        outcome.path,
        main_root(&repo)
            .join(".forge")
            .join("worktrees")
            .join("wt-two"),
        "默认落点须锚定主检出，不嵌套进当前 worktree"
    );
}

#[test]
fn create_from_repo_subdirectory_lands_under_main_checkout() {
    let repo = seeded_repo();
    repo.write_file("docs/index.md", "docs");
    repo.commit_all("docs");
    let subdirectory = repo.path().join("docs");
    let outcome = create(
        &deps(&repo),
        &request(&repo, "wt-docs", &subdirectory, None, None),
    )
    .expect("仓内子目录创建应成功");
    assert_eq!(
        outcome.path,
        main_root(&repo)
            .join(".forge")
            .join("worktrees")
            .join("wt-docs")
    );
}

#[test]
fn explicit_worktrees_root_overrides_default_anchor() {
    let repo = seeded_repo();
    let custom_root = repo.path().join("custom-root");
    let outcome = create(
        &deps(&repo),
        &request(&repo, "wt-a", repo.path(), None, Some(&custom_root)),
    )
    .expect("自定义根目录创建应成功");
    assert_eq!(outcome.path, custom_root.join("wt-a"));
    assert!(
        !main_root(&repo)
            .join(".forge")
            .join("worktrees")
            .join("wt-a")
            .exists(),
        "指定 worktrees_root 时不得落默认根"
    );
}

#[test]
fn invalid_branch_names_are_rejected_before_creation() {
    let repo = seeded_repo();
    let cases = [
        "", "  ", "-leading", "a..b", "a~b", "a^b", "a:b", "a?b", "a*b", "a[b", "ends/",
    ];
    for branch in cases {
        repo.runner.clear_records();
        let err = create(
            &deps(&repo),
            &request(&repo, "wt-target", repo.path(), Some(branch), None),
        )
        .expect_err(branch);
        assert_eq!(
            err.code(),
            "ERR_BRANCH_NAME_INVALID",
            "branch={branch:?} 须返回分支名非法 typed 错误"
        );
        let records = repo.runner.records();
        let check = records
            .iter()
            .find(|call| call.args.first().map(String::as_str) == Some("check-ref-format"))
            .expect("须先调用 check-ref-format --branch");
        assert_eq!(check.args, vec!["check-ref-format", "--branch", branch]);
        let adds = records
            .iter()
            .filter(|call| {
                call.args.first().map(String::as_str) == Some("worktree")
                    && call.args.get(1).map(String::as_str) == Some("add")
            })
            .count();
        assert_eq!(adds, 0, "branch={branch:?} 被拒后不得执行 worktree add");
        assert!(
            !main_root(&repo)
                .join(".forge")
                .join("worktrees")
                .join("wt-target")
                .exists(),
            "branch={branch:?} 被拒后不得残留目标目录"
        );
    }
}

#[test]
fn non_empty_unregistered_target_dir_is_rejected() {
    let repo = seeded_repo();
    let target = main_root(&repo)
        .join(".forge")
        .join("worktrees")
        .join("wt-a");
    fs::create_dir_all(target.parent().expect("父目录")).expect("建默认根");
    fs::write(&target, "keep-me").expect("预置普通文件");
    repo.runner.clear_records();
    let err = create(
        &deps(&repo),
        &request(&repo, "wt-a", repo.path(), None, None),
    )
    .expect_err("非空未登记目标目录须拒绝");
    assert_eq!(err.code(), "ERR_DIRECTORY_NOT_EMPTY");
    let preserved = fs::read(&target).expect("原文件应完好");
    assert_eq!(preserved, b"keep-me");
    let records = repo.runner.records();
    assert_eq!(records.len(), 1, "拒绝路径只允许单次 porcelain 读取");
    assert_eq!(records[0].args, vec!["worktree", "list", "--porcelain"]);
}

#[test]
fn injected_git_exit_failure_maps_to_git_command_failed() {
    let repo = seeded_repo();
    repo.runner
        .fail_exit(vec!["worktree", "add"], 128, "fatal: injected");
    let err = create(
        &deps(&repo),
        &request(&repo, "wt-a", repo.path(), None, None),
    )
    .expect_err("git 非零退出须映射 GitCommandFailed");
    assert_eq!(err.code(), "ERR_GIT_COMMAND_FAILED");
}

#[test]
fn injected_spawn_failure_on_porcelain_maps_to_not_a_git_repository() {
    let repo = seeded_repo();
    repo.runner
        .fail_spawn(vec!["worktree", "list"], "spawn blocked");
    let err = create(
        &deps(&repo),
        &request(&repo, "wt-a", repo.path(), None, None),
    )
    .expect_err("porcelain 探针失败须映射 NotAGitRepository");
    assert_eq!(err.code(), "ERR_NOT_A_GIT_REPOSITORY");
}

#[test]
fn run_spec_records_timeout_and_supports_timeout_injection() {
    let repo = seeded_repo();
    repo.runner.fail_timeout(vec!["fetch"]);
    let spec = RunSpec {
        program: "git",
        args: &["fetch", "--prune", "origin"],
        cwd: None,
        timeout: Some(Duration::from_secs(60)),
        env_overrides: &[],
    };
    let err = repo
        .runner
        .run_spec(&spec)
        .expect_err("注入超时须返回 RunError");
    assert_eq!(err.message, "注入超时");
    let records = repo.runner.records();
    let last = records.last().expect("run_spec 须记录调用");
    assert_eq!(last.program, "git");
    assert_eq!(last.args, vec!["fetch", "--prune", "origin"]);
    assert_eq!(last.timeout, Some(Duration::from_secs(60)));
}
