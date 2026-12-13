#![cfg(test)]

mod worktree_support;

use std::fs;
use std::path::{Path, PathBuf};

use forge_infra::ports::{Canonicalize, CommandRunner};
use forge_infra::worktree::{
    CreateRequest, WorktreeDeps, WorktreeDiagnostic, WorktreeError, create,
};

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
    name: &'a str,
    cwd: &'a Path,
    branch: Option<&'a str>,
    path: Option<&'a Path>,
    includes: &'a [String],
) -> CreateRequest<'a> {
    CreateRequest {
        cwd,
        name,
        branch,
        path,
        worktrees_root: None,
        from: None,
        includes,
    }
}

fn seeded_repo() -> TempRepo {
    let repo = init_repo();
    repo.write_file("README.md", "hello");
    repo.commit_all("init");
    repo
}

fn readme_bytes(repo: &TempRepo) -> Vec<u8> {
    fs::read(repo.path().join("README.md")).expect("主检出 README 应可读")
}

fn head_sha(repo: &TempRepo, tree: &Path) -> String {
    let output = repo
        .runner
        .run("git", &["rev-parse", "HEAD"], Some(tree))
        .expect("git 子进程应可启动");
    assert_eq!(output.code, 0, "rev-parse HEAD 失败于 {tree:?}");
    output.stdout.trim().to_owned()
}

fn assert_only_porcelain_call(repo: &TempRepo) {
    let records = repo.runner.records();
    assert_eq!(
        records.len(),
        1,
        "幂等/冲突路径应有且仅有一次调用记录：{records:?}"
    );
    assert_eq!(records[0].program, "git", "除 git 外不得启动任何子进程");
    assert_eq!(records[0].timeout, None, "porcelain 只读调用不得带超时");
    assert_eq!(
        records[0].args,
        ["worktree", "list", "--porcelain"],
        "幂等/冲突路径仅允许 porcelain 只读调用：{:?}",
        records[0].args
    );
}

#[test]
fn idempotent_hit_survives_write_command_failure_injections() {
    let repo = seeded_repo();
    let first = create(
        &deps(&repo),
        &request("wt-inject", repo.path(), None, None, &[]),
    )
    .expect("首次创建应成功");

    repo.runner
        .fail_exit(vec!["worktree", "add"], 128, "fatal: injected");
    repo.runner.fail_spawn(vec!["fetch"], "spawn blocked");
    repo.runner.fail_timeout(vec!["worktree", "remove"]);
    repo.runner.clear_records();

    let includes = vec!["no-such-file.txt".to_owned()];
    let second = create(
        &deps(&repo),
        &request("wt-inject", repo.path(), None, None, &includes),
    )
    .expect("幂等命中不得触发任何写命令");
    assert!(!second.created);
    assert_eq!(second.path, first.path);
    assert_eq!(
        second.diagnostics,
        vec![WorktreeDiagnostic::IdempotentIncludesIgnored { count: 1 }]
    );
    assert_only_porcelain_call(&repo);
}

#[test]
fn second_identical_create_returns_idempotent_without_rebuild() {
    let repo = seeded_repo();
    let first = create(&deps(&repo), &request("wt-a", repo.path(), None, None, &[]))
        .expect("首次创建应成功");
    assert!(first.created);

    let readme_before = readme_bytes(&repo);
    repo.runner.clear_records();
    let second = create(&deps(&repo), &request("wt-a", repo.path(), None, None, &[]))
        .expect("二次同参创建应幂等成功");
    assert!(!second.created);
    assert_eq!(second.path, first.path);
    assert_eq!(second.diagnostics, Vec::new());
    assert_only_porcelain_call(&repo);
    assert_eq!(readme_bytes(&repo), readme_before, "主检出文件不得被改动");
    assert_eq!(
        fs::read_to_string(first.path.join("README.md")).expect("worktree README 应可读"),
        "hello"
    );
}

#[test]
fn idempotent_hit_with_invalid_includes_appends_ignored_diagnostic() {
    let repo = seeded_repo();
    let first = create(&deps(&repo), &request("wt-b", repo.path(), None, None, &[]))
        .expect("首次创建应成功");

    let readme_before = readme_bytes(&repo);
    let includes = vec!["no-such-file.txt".to_owned()];
    let second = create(
        &deps(&repo),
        &request("wt-b", repo.path(), None, None, &includes),
    )
    .expect("幂等命中不得校验 includes");
    assert!(!second.created);
    assert_eq!(second.path, first.path);
    assert_eq!(
        second.diagnostics,
        vec![WorktreeDiagnostic::IdempotentIncludesIgnored { count: 1 }]
    );
    assert_eq!(readme_bytes(&repo), readme_before);
}

#[test]
fn same_path_different_branch_is_rejected_without_touching_tree() {
    let repo = seeded_repo();
    let first = create(&deps(&repo), &request("wt-c", repo.path(), None, None, &[]))
        .expect("首次创建应成功");

    let readme_before = readme_bytes(&repo);
    let head_before = head_sha(&repo, &first.path);
    repo.runner.clear_records();
    let rejected = create(
        &deps(&repo),
        &request("wt-c", repo.path(), Some("other-branch"), None, &[]),
    )
    .expect_err("同路径异分支应被拒绝");
    assert_eq!(rejected.code(), WorktreeError::WorktreePathConflict.code());
    assert_only_porcelain_call(&repo);
    assert_eq!(head_sha(&repo, &first.path), head_before);
    assert_eq!(readme_bytes(&repo), readme_before);
}

#[test]
fn detached_target_tree_is_rejected_without_touching_tree() {
    let repo = seeded_repo();
    let first = create(&deps(&repo), &request("wt-d", repo.path(), None, None, &[]))
        .expect("首次创建应成功");

    let detach = repo
        .runner
        .run("git", &["checkout", "--detach"], Some(&first.path))
        .expect("git 子进程应可启动");
    assert_eq!(detach.code, 0, "detach 失败：{}", detach.stderr);

    let detached_head = head_sha(&repo, &first.path);
    let readme_before = readme_bytes(&repo);
    repo.runner.clear_records();
    let rejected = create(&deps(&repo), &request("wt-d", repo.path(), None, None, &[]))
        .expect_err("detached 目标树应被拒绝");
    assert_eq!(rejected.code(), WorktreeError::WorktreePathConflict.code());
    assert_only_porcelain_call(&repo);
    assert_eq!(head_sha(&repo, &first.path), detached_head);
    assert_eq!(readme_bytes(&repo), readme_before);
}

#[test]
fn missing_or_empty_target_dir_proceeds_with_normal_create() {
    let repo = seeded_repo();

    let missing = create(&deps(&repo), &request("wt-e", repo.path(), None, None, &[]))
        .expect("目标目录不存在应按新建流程");
    assert!(missing.created);

    fs::create_dir_all(
        main_root(&repo)
            .join(".forge")
            .join("worktrees")
            .join("wt-f"),
    )
    .expect("预置空目录");
    let empty_dir = create(&deps(&repo), &request("wt-f", repo.path(), None, None, &[]))
        .expect("空目录目标应按新建流程");
    assert!(empty_dir.created);
}
