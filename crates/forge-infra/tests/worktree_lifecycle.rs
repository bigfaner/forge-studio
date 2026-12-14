#![cfg(test)]

mod worktree_support;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use forge_infra::ports::{Canonicalize, CommandRunner, RunSpec};
use forge_infra::worktree::{
    CreateRequest, PushOutcome, WorktreeDeps, WorktreeError, create, push,
};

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

fn rev_sha(repo: &TempRepo, rev: &str) -> String {
    let output = repo
        .runner
        .run("git", &["rev-parse", rev], Some(repo.path()))
        .expect("git 子进程应可启动");
    assert_eq!(output.code, 0, "rev-parse {rev} 失败：{}", output.stderr);
    output.stdout.trim().to_owned()
}

fn ref_is_missing(repo: &TempRepo, rev: &str) -> bool {
    let output = repo
        .runner
        .run(
            "git",
            &["rev-parse", "--verify", "--quiet", rev],
            Some(repo.path()),
        )
        .expect("git 子进程应可启动");
    output.code != 0
}

fn tree_head(repo: &TempRepo, path: &Path) -> String {
    let output = repo
        .runner
        .run("git", &["rev-parse", "HEAD"], Some(path))
        .expect("git 子进程应可启动");
    assert_eq!(output.code, 0, "rev-parse HEAD 失败于 {path:?}");
    output.stdout.trim().to_owned()
}

fn assert_read_only_calls(repo: &TempRepo) {
    let read_only_prefixes: [&[&str]; 5] = [
        &["worktree", "list"],
        &["check-ref-format"],
        &["rev-parse"],
        &["symbolic-ref"],
        &["remote"],
    ];
    for call in repo.runner.records() {
        assert!(
            read_only_prefixes.iter().any(|prefix| {
                call.args.len() >= prefix.len()
                    && prefix
                        .iter()
                        .enumerate()
                        .all(|(index, token)| &call.args[index] == token)
            }),
            "拒绝路径不得出现 git 写调用：{:?}",
            call.args
        );
    }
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
    let custom_root = main_root(&repo).join("custom-root");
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

#[test]
fn create_reuses_existing_local_branch_without_creating_it() {
    let repo = seeded_repo();
    run_git(&repo, &["branch", "feat-a"]);
    let branch_sha = rev_sha(&repo, "refs/heads/feat-a");
    repo.runner.clear_records();
    let outcome = create(
        &deps(&repo),
        &request(&repo, "wt-a", repo.path(), Some("feat-a"), None),
    )
    .expect("复用既有本地分支应成功");
    let records = repo.runner.records();
    let expected_path = outcome.path.to_string_lossy().into_owned();
    let add = records
        .iter()
        .find(|call| {
            call.args.first().map(String::as_str) == Some("worktree")
                && call.args.get(1).map(String::as_str) == Some("add")
        })
        .expect("须执行 worktree add");
    assert_eq!(add.args, vec!["worktree", "add", &expected_path, "feat-a"]);
    assert!(
        !add.args.contains(&"-b".to_owned()),
        "复用本地分支不得带 -b"
    );
    let tree_head_sha = tree_head(&repo, &outcome.path);
    assert_eq!(tree_head_sha, branch_sha, "新树 HEAD 须等于该分支 SHA");
}

#[test]
fn create_rejects_branch_checked_out_by_another_worktree() {
    let repo = seeded_repo();
    let other = main_root(&repo)
        .join(".forge")
        .join("worktrees")
        .join("other");
    run_git(
        &repo,
        &[
            "worktree",
            "add",
            "-b",
            "feat",
            other.to_string_lossy().as_ref(),
            "main",
        ],
    );
    let branch_sha_before = rev_sha(&repo, "refs/heads/feat");
    repo.runner.clear_records();
    let err = create(
        &deps(&repo),
        &request(&repo, "wt-two", repo.path(), Some("feat"), None),
    )
    .expect_err("他树已检出同名分支须拒绝");
    assert_eq!(err.code(), "ERR_BRANCH_CHECKED_OUT");
    assert_eq!(
        rev_sha(&repo, "refs/heads/feat"),
        branch_sha_before,
        "既有分支 SHA 不得被修改"
    );
    let porcelain = repo
        .runner
        .run(
            "git",
            &["worktree", "list", "--porcelain"],
            Some(repo.path()),
        )
        .expect("git 子进程应可启动");
    assert!(
        porcelain
            .stdout
            .contains(&other.to_string_lossy().replace('\\', "/")),
        "他树条目须保持登记"
    );
    assert_read_only_calls(&repo);
}

#[test]
fn create_from_origin_branch_fetches_then_tracks() {
    let remote = init_bare_remote();
    let repo = seeded_repo();
    add_origin(&repo, remote.path());
    run_git(&repo, &["branch", "feat-r"]);
    run_git(&repo, &["push", "origin", "feat-r"]);
    run_git(&repo, &["branch", "-D", "feat-r"]);
    let origin_sha = rev_sha(&repo, "refs/remotes/origin/feat-r");
    repo.runner.clear_records();
    let outcome = create(
        &deps(&repo),
        &request(&repo, "wt-r", repo.path(), Some("feat-r"), None),
    )
    .expect("经 origin 建跟踪分支应成功");
    let records = repo.runner.records();
    let fetch = records
        .iter()
        .find(|call| call.args == vec!["fetch", "--prune", "origin"])
        .expect("须先执行 fetch --prune origin");
    assert_eq!(fetch.timeout, Some(Duration::from_secs(60)));
    let expected_path = outcome.path.to_string_lossy().into_owned();
    let add = records
        .iter()
        .find(|call| {
            call.args.first().map(String::as_str) == Some("worktree")
                && call.args.get(1).map(String::as_str) == Some("add")
        })
        .expect("须执行 worktree add");
    assert_eq!(
        add.args,
        vec![
            "worktree",
            "add",
            "--track",
            "-b",
            "feat-r",
            &expected_path,
            "origin/feat-r"
        ]
    );
    let tree_head_sha = tree_head(&repo, &outcome.path);
    assert_eq!(tree_head_sha, origin_sha);
    let upstream = repo
        .runner
        .run(
            "git",
            &["rev-parse", "--abbrev-ref", "feat-r@{upstream}"],
            Some(&outcome.path),
        )
        .expect("git 子进程应可启动");
    assert_eq!(upstream.code, 0, "查询上游失败：{}", upstream.stderr);
    assert_eq!(upstream.stdout.trim(), "origin/feat-r");
}

#[test]
fn fetch_prune_removes_stale_origin_ref_after_bare_side_branch_deletion() {
    let remote = init_bare_remote();
    let repo = seeded_repo();
    add_origin(&repo, remote.path());
    run_git(&repo, &["branch", "gone"]);
    run_git(&repo, &["push", "origin", "gone"]);
    run_git(&repo, &["branch", "-D", "gone"]);
    let delete = repo
        .runner
        .run("git", &["branch", "-D", "gone"], Some(remote.path()))
        .expect("git 子进程应可启动");
    assert_eq!(delete.code, 0, "bare 侧删分支失败：{}", delete.stderr);
    let head_sha = rev_sha(&repo, "HEAD");
    repo.runner.clear_records();
    let outcome = create(
        &deps(&repo),
        &request(&repo, "wt-gone", repo.path(), Some("gone"), None),
    )
    .expect("stale 远程 ref 被 prune 后应降级第三层建分支");
    let records = repo.runner.records();
    let fetch = records
        .iter()
        .find(|call| call.args == vec!["fetch", "--prune", "origin"])
        .expect("须先执行 fetch --prune origin");
    assert_eq!(fetch.timeout, Some(Duration::from_secs(60)));
    assert!(
        ref_is_missing(&repo, "refs/remotes/origin/gone"),
        "fetch --prune 后 stale remote-tracking ref 须消失"
    );
    let tree_head_sha = tree_head(&repo, &outcome.path);
    assert_eq!(tree_head_sha, head_sha, "降级层须从当前 HEAD 建分支");
}

fn bare_head_refs(remote: &Path, runner: &impl CommandRunner) -> String {
    let output = runner
        .run("git", &["for-each-ref", "refs/heads"], Some(remote))
        .expect("git 子进程应可启动");
    assert_eq!(output.code, 0, "for-each-ref 失败：{}", output.stderr);
    output.stdout
}

fn assert_rejected_without_push(
    repo: &TempRepo,
    remote: &Path,
    cwd: &Path,
    target: Option<&str>,
    expected: &WorktreeError,
) {
    repo.runner.clear_records();
    let error = push(&deps(repo), cwd, None, target).expect_err("推送应被拒绝");
    assert_eq!(error.code(), expected.code());
    assert!(
        !repo
            .runner
            .records()
            .iter()
            .any(|call| call.args.first().map(String::as_str) == Some("push")),
        "拒绝路径不得执行远程推送：{:?}",
        repo.runner.records()
    );
    let after = bare_head_refs(remote, &repo.runner);
    assert!(
        after.trim().is_empty(),
        "bare origin refs/heads 不得新增引用：{after}"
    );
}

#[test]
fn push_rejects_main_branch_without_touching_remote() {
    let remote = init_bare_remote();
    let repo = seeded_repo();
    add_origin(&repo, remote.path());
    let cwd = main_root(&repo);
    assert_rejected_without_push(
        &repo,
        remote.path(),
        &cwd,
        None,
        &WorktreeError::PushProtectedBranch,
    );
}

#[test]
fn push_rejects_master_branch_without_touching_remote() {
    let remote = init_bare_remote();
    let repo = seeded_repo();
    add_origin(&repo, remote.path());
    run_git(&repo, &["branch", "master"]);
    run_git(&repo, &["switch", "master"]);
    let cwd = main_root(&repo);
    assert_rejected_without_push(
        &repo,
        remote.path(),
        &cwd,
        None,
        &WorktreeError::PushProtectedBranch,
    );
}

#[test]
fn push_rejects_detached_head_without_touching_remote() {
    let remote = init_bare_remote();
    let repo = seeded_repo();
    add_origin(&repo, remote.path());
    let outcome = create(
        &deps(&repo),
        &request(&repo, "wt-d", repo.path(), Some("feat-d"), None),
    )
    .expect("创建 detached 前置 worktree 应成功");
    let detach = repo
        .runner
        .run("git", &["checkout", "--detach"], Some(&outcome.path))
        .expect("git 子进程应可启动");
    assert_eq!(detach.code, 0, "detach 失败：{}", detach.stderr);
    assert_rejected_without_push(
        &repo,
        remote.path(),
        &outcome.path,
        None,
        &WorktreeError::PushDetached,
    );
}

#[test]
fn push_rejects_unborn_repository() {
    let repo = init_repo();
    let error = push(&deps(&repo), repo.path(), None, None).expect_err("unborn 空仓推送应被拒绝");
    assert_eq!(error.code(), WorktreeError::UnbornRepository.code());
    assert!(
        !repo
            .runner
            .records()
            .iter()
            .any(|call| call.args.first().map(String::as_str) == Some("push")),
        "unborn 拒绝路径不得执行远程推送"
    );
}

#[test]
fn push_allowed_feature_branch_uses_origin_refspec_and_leaves_config_untouched() {
    let remote = init_bare_remote();
    let repo = seeded_repo();
    add_origin(&repo, remote.path());
    let outcome = create(
        &deps(&repo),
        &request(&repo, "wt-f", repo.path(), Some("feat-f"), None),
    )
    .expect("创建 feature worktree 应成功");
    repo.runner.clear_records();
    let result = push(&deps(&repo), &outcome.path, None, None).expect("feature 分支推送应放行");
    assert_eq!(
        result,
        PushOutcome {
            pushed: true,
            remote: "origin".to_owned(),
            refspec: "feat-f".to_owned()
        }
    );
    let records = repo.runner.records();
    let push_calls: Vec<_> = records
        .iter()
        .filter(|call| call.args.first().map(String::as_str) == Some("push"))
        .collect();
    assert_eq!(push_calls.len(), 1, "应恰好一次推送调用：{records:?}");
    assert_eq!(push_calls[0].args, vec!["push", "origin", "feat-f"]);
    let remote_ref = repo
        .runner
        .run(
            "git",
            &["rev-parse", "refs/heads/feat-f"],
            Some(remote.path()),
        )
        .expect("git 子进程应可启动");
    assert_eq!(
        remote_ref.code, 0,
        "远程应新增 feat-f：{}",
        remote_ref.stderr
    );
    assert_eq!(
        remote_ref.stdout.trim(),
        tree_head(&repo, &outcome.path),
        "远程引用须指向 worktree HEAD"
    );
    let config =
        fs::read_to_string(repo.path().join(".git").join("config")).expect("读取主仓 config");
    assert!(
        !config.contains("[branch \"feat-f\"]"),
        "推送不得写入 branch 段：{config}"
    );
}

#[test]
fn push_with_upstream_uses_upstream_remote_and_branch_refspec() {
    let remote = init_bare_remote();
    let repo = seeded_repo();
    add_origin(&repo, remote.path());
    run_git(&repo, &["branch", "feat-u"]);
    run_git(&repo, &["push", "origin", "feat-u"]);
    let outcome = create(
        &deps(&repo),
        &request(&repo, "wt-u", repo.path(), Some("feat-u"), None),
    )
    .expect("复用既有 feat-u 分支建 worktree 应成功");
    let set_upstream = repo
        .runner
        .run(
            "git",
            &["branch", "--set-upstream-to=origin/feat-u", "feat-u"],
            Some(&outcome.path),
        )
        .expect("git 子进程应可启动");
    assert_eq!(
        set_upstream.code, 0,
        "设置上游失败：{}",
        set_upstream.stderr
    );
    repo.runner.clear_records();
    let result =
        push(&deps(&repo), &outcome.path, None, None).expect("有上游的 feature 分支推送应放行");
    assert_eq!(
        result,
        PushOutcome {
            pushed: true,
            remote: "origin".to_owned(),
            refspec: "feat-u:feat-u".to_owned()
        }
    );
    let records = repo.runner.records();
    let push_calls: Vec<_> = records
        .iter()
        .filter(|call| call.args.first().map(String::as_str) == Some("push"))
        .collect();
    assert_eq!(push_calls.len(), 1);
    assert_eq!(push_calls[0].args, vec!["push", "origin", "feat-u:feat-u"]);
}

#[test]
fn push_rejects_unregistered_explicit_target() {
    let remote = init_bare_remote();
    let repo = seeded_repo();
    add_origin(&repo, remote.path());
    let cwd = main_root(&repo);
    assert_rejected_without_push(
        &repo,
        remote.path(),
        &cwd,
        Some("no-such-wt"),
        &WorktreeError::TargetNotRegistered,
    );
}
