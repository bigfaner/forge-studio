#![cfg(test)]

mod worktree_support;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use forge_infra::ports::{Canonicalize, CommandRunner};
use forge_infra::worktree::{BranchState, HeadCommit, WorktreeDeps, status};
use sha2::{Digest, Sha256};

use worktree_support::{TempRepo, add_origin, init_bare_remote, init_repo, run_git};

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

fn write_file_at(dir: &Path, relative: &str, content: &str) {
    let target = dir.join(relative);
    fs::create_dir_all(target.parent().expect("父目录")).expect("建父目录");
    fs::write(target, content).expect("写文件");
}

fn run_git_at(repo: &TempRepo, cwd: &Path, args: &[&str]) -> String {
    let output = repo
        .runner
        .run("git", args, Some(cwd))
        .expect("git 子进程应可启动");
    assert_eq!(output.code, 0, "git {args:?} 失败：{}", output.stderr);
    output.stdout
}

fn porcelain_oracle(repo: &TempRepo, cwd: &Path) -> Vec<String> {
    run_git_at(repo, cwd, &["status", "--porcelain"])
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(str::to_owned)
        .collect()
}

fn upstream_oracle(repo: &TempRepo, cwd: &Path) -> Option<String> {
    let output = repo
        .runner
        .run(
            "git",
            &["rev-parse", "--abbrev-ref", "@{upstream}"],
            Some(cwd),
        )
        .expect("git 子进程应可启动");
    (output.code == 0).then(|| output.stdout.trim().to_owned())
}

#[test]
fn status_reports_full_fields_on_normal_repo() {
    let remote = init_bare_remote();
    let repo = init_repo();
    repo.write_file("README.md", "hello");
    repo.commit_all("init");
    add_origin(&repo, remote.path());
    run_git(&repo, &["push", "-u", "origin", "main"]);
    repo.write_file("README.md", "changed");
    repo.write_file("untracked.txt", "new");
    run_git(&repo, &["commit", "-am", "second"]);
    repo.write_file("README.md", "leading");
    run_git(&repo, &["commit", "-am", "third"]);
    repo.write_file("README.md", "dirty");

    let report = status(&deps(&repo), repo.path(), None, None).expect("正常仓 status 应成功");

    assert_eq!(report.branch, BranchState::On("main".to_owned()));
    let head_sha = run_git_at(&repo, repo.path(), &["rev-parse", "HEAD"]);
    assert_eq!(report.head, HeadCommit::Commit(head_sha.trim().to_owned()));
    assert_eq!(report.uncommitted, porcelain_oracle(&repo, repo.path()));
    assert_eq!(
        report.uncommitted,
        vec![" M README.md".to_owned(), "?? untracked.txt".to_owned()],
        "改动后 porcelain 应含修改与未跟踪两条"
    );
    assert_eq!(
        report.upstream.as_deref(),
        upstream_oracle(&repo, repo.path()).as_deref(),
        "upstream 应与 git 口径一致且为短名"
    );
    assert_eq!(report.upstream.as_deref(), Some("origin/main"));
    let count_oracle = run_git_at(
        &repo,
        repo.path(),
        &["rev-list", "--count", "@{upstream}..HEAD"],
    );
    assert_eq!(
        report.unpushed,
        Some(count_oracle.trim().parse().expect("计数"))
    );
    assert_eq!(report.unpushed, Some(2), "push 后新增两提交未推送");
}

#[test]
fn status_reports_typed_unborn_on_empty_repo() {
    let repo = init_repo();

    let report = status(&deps(&repo), repo.path(), None, None).expect("unborn 空仓 status 应成功");

    assert_eq!(report.branch, BranchState::On("main".to_owned()));
    assert_eq!(report.head, HeadCommit::Unborn);
    assert_eq!(report.uncommitted, porcelain_oracle(&repo, repo.path()));
    assert_eq!(report.upstream, None);
    assert_eq!(report.unpushed, None);
}

#[test]
fn status_reports_typed_detached() {
    let repo = init_repo();
    repo.write_file("README.md", "hello");
    repo.commit_all("init");
    run_git(&repo, &["checkout", "--detach"]);
    let sha = run_git_at(&repo, repo.path(), &["rev-parse", "HEAD"]);

    let report = status(&deps(&repo), repo.path(), None, None).expect("detached status 应成功");

    assert_eq!(report.branch, BranchState::Detached);
    assert_eq!(report.head, HeadCommit::Commit(sha.trim().to_owned()));
    assert_eq!(report.upstream, None);
    assert_eq!(report.unpushed, None);
}

#[test]
fn status_without_upstream_returns_typed_none_pair() {
    let repo = init_repo();
    repo.write_file("README.md", "hello");
    repo.commit_all("init");
    run_git(&repo, &["switch", "-c", "feature/no-upstream"]);

    let report = status(&deps(&repo), repo.path(), None, None).expect("无上游 status 应成功");

    assert_eq!(
        report.branch,
        BranchState::On("feature/no-upstream".to_owned())
    );
    assert_eq!(report.upstream, None, "无上游须为 typed None");
    assert_eq!(report.unpushed, None, "无上游时未推送计数同为 None");
}

#[test]
fn status_rejects_unregistered_explicit_target() {
    let repo = init_repo();
    repo.write_file("README.md", "hello");
    repo.commit_all("init");

    let err = status(&deps(&repo), repo.path(), None, Some("nope")).expect_err("未登记目标应拒绝");
    assert_eq!(err.code(), "ERR_TARGET_NOT_REGISTERED");
}

#[test]
fn status_locates_enclosing_worktree_from_subdirectory() {
    let repo = init_repo();
    repo.write_file("README.md", "hello");
    repo.commit_all("init");
    let worktree_path = main_root(&repo)
        .join(".forge")
        .join("worktrees")
        .join("wt1");
    run_git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "wt1",
            &worktree_path.to_string_lossy(),
        ],
    );
    let sub_dir = worktree_path.join("nested");
    fs::create_dir_all(&sub_dir).expect("建子目录");

    repo.runner.clear_records();
    let report = status(&deps(&repo), &sub_dir, None, None).expect("子目录无参定位应成功");
    let calls = repo.runner.records();

    assert_eq!(report.branch, BranchState::On("wt1".to_owned()));
    assert_eq!(
        calls.first().map(|call| call.cwd.as_deref()),
        Some(Some(sub_dir.as_path())),
        "定位类查询应以传入 cwd 执行 porcelain 拉取"
    );
}

#[test]
fn status_maps_git_failure_to_typed_error() {
    let repo = init_repo();
    repo.write_file("README.md", "hello");
    repo.commit_all("init");
    repo.runner
        .fail_exit(vec!["status", "--porcelain"], 128, "fatal: injected");

    let err = status(&deps(&repo), repo.path(), None, None).expect_err("git 失败应报 typed 错误");

    assert_eq!(err.code(), "ERR_GIT_COMMAND_FAILED");
}

#[test]
fn status_maps_runner_spawn_block_to_not_a_git_repository() {
    let repo = init_repo();
    repo.write_file("README.md", "hello");
    repo.commit_all("init");
    repo.runner
        .fail_spawn(vec!["worktree", "list"], "spawn blocked");

    let err = status(&deps(&repo), repo.path(), None, None).expect_err("spawn 阻断应报非仓错误");

    assert_eq!(err.code(), "ERR_NOT_A_GIT_REPOSITORY");
}

#[test]
fn status_maps_runner_timeout_to_typed_git_failure() {
    let repo = init_repo();
    repo.write_file("README.md", "hello");
    repo.commit_all("init");
    repo.runner.fail_timeout(vec!["branch"]);

    let err = status(&deps(&repo), repo.path(), None, None).expect_err("超时应报 typed 错误");

    assert_eq!(err.code(), "ERR_GIT_COMMAND_FAILED");
}

fn sha256_file(path: &Path) -> String {
    let digest = Sha256::digest(fs::read(path).expect("读取快照文件").as_slice());
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

fn snapshot_repo(cwd: &Path) -> BTreeMap<PathBuf, String> {
    let mut snapshot = BTreeMap::new();
    let git_dir = cwd.join(".git");
    let refs_dir = git_dir.join("refs");
    collect_dir(&mut snapshot, &refs_dir);
    for name in ["packed-refs", "index", "config", "HEAD"] {
        let file = git_dir.join(name);
        if file.is_file() {
            snapshot.insert(file.clone(), sha256_file(&file));
        }
    }
    let mut worktree_files = BTreeMap::new();
    collect_dir(&mut worktree_files, cwd);
    worktree_files.retain(|path, _| !path.starts_with(&git_dir));
    snapshot.extend(worktree_files);
    snapshot
}

fn collect_dir(snapshot: &mut BTreeMap<PathBuf, String>, dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_dir(snapshot, &path);
        } else {
            snapshot.insert(path.clone(), sha256_file(&path));
        }
    }
}

fn stage_listing_oracle(repo: &TempRepo, cwd: &Path) -> String {
    run_git_at(repo, cwd, &["ls-files", "--stage"])
}

#[test]
fn status_is_pure_readonly_against_repo_snapshots() {
    let remote = init_bare_remote();
    let repo = init_repo();
    repo.write_file("README.md", "hello");
    repo.commit_all("init");
    add_origin(&repo, remote.path());
    run_git(&repo, &["push", "-u", "origin", "main"]);
    write_file_at(repo.path(), "tracked.txt", "tracked");
    run_git(&repo, &["add", "-A"]);
    run_git(&repo, &["commit", "-m", "tracked"]);
    write_file_at(repo.path(), "untracked.txt", "dirty");

    let before = snapshot_repo(repo.path());
    let stage_before = stage_listing_oracle(&repo, repo.path());

    repo.runner.clear_records();
    let report = status(&deps(&repo), repo.path(), None, None).expect("只读查询应成功");
    let calls = repo.runner.records();

    let after = snapshot_repo(repo.path());
    let index_key = repo.path().join(".git").join("index");
    let index_before = before.get(&index_key).expect("index 快照");
    let index_after = after.get(&index_key).expect("index 快照");
    let mut byte_snapshot_before = before.clone();
    let mut byte_snapshot_after = after.clone();
    byte_snapshot_before.remove(&index_key);
    byte_snapshot_after.remove(&index_key);
    assert_eq!(
        byte_snapshot_before, byte_snapshot_after,
        "refs/packed-refs/config/HEAD 与工作区文件快照须逐字节一致"
    );
    if index_before == index_after {
        assert_eq!(index_before, index_after);
    } else {
        assert_eq!(
            stage_before,
            stage_listing_oracle(&repo, repo.path()),
            "git opportunistic index refresh 抖动时 index 降级语义比对：暂存区内容不变"
        );
    }
    assert_eq!(report.upstream.as_deref(), Some("origin/main"));

    let whitelist: [&[&str]; 6] = [
        &["worktree", "list", "--porcelain"],
        &["branch", "--show-current"],
        &["rev-parse", "HEAD"],
        &["status", "--porcelain"],
        &["rev-parse", "--symbolic-full-name", "@{upstream}"],
        &["rev-list", "--count", "@{upstream}..HEAD"],
    ];
    assert_eq!(calls.len(), whitelist.len(), "只执行定位与五条只读状态命令");
    for (call, expected) in calls.iter().zip(whitelist) {
        assert_eq!(call.program, "git", "只允许 git 子进程");
        assert_eq!(call.args, expected, "命令参数须在只读白名单内");
        assert_eq!(call.timeout, None, "只读查询不得带超时覆写语义");
    }
}
