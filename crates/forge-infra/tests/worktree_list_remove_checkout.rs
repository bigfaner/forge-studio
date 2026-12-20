#![cfg(test)]

mod worktree_support;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use forge_infra::ports::{Canonicalize, CommandRunner};
use forge_infra::worktree::{
    CheckoutRequest, ListOutcome, RemoveRequest, WorktreeDeps, WorktreeDiagnostic, WorktreeItem,
    checkout, list, remove,
};

use worktree_support::{TempRepo, TestGitRunner, add_origin, init_bare_remote, init_repo, run_git};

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

fn path_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase()
}

fn seeded_repo() -> TempRepo {
    let repo = init_repo();
    repo.write_file("README.md", "hello");
    repo.commit_all("init");
    repo
}

fn forge_root(repo: &TempRepo) -> PathBuf {
    main_root(repo).join(".forge").join("worktrees")
}

fn add_worktree(repo: &TempRepo, branch: &str, path: &Path) {
    let target = path.to_string_lossy().into_owned();
    run_git(repo, &["worktree", "add", "-b", branch, &target]);
}

fn run_git_at(repo: &TempRepo, cwd: &Path, args: &[&str]) {
    let output = repo
        .runner
        .run("git", args, Some(cwd))
        .expect("git 子进程应可启动");
    assert_eq!(output.code, 0, "git {args:?} 失败：{}", output.stderr);
}

fn rev_parse(repo: &TempRepo, cwd: &Path, spec: &str) -> String {
    let output = repo
        .runner
        .run("git", &["rev-parse", spec], Some(cwd))
        .expect("rev-parse 应可执行");
    assert_eq!(output.code, 0, "rev-parse {spec} 应成功：{}", output.stderr);
    output.stdout.trim().to_owned()
}

fn write_file_at(_repo: &TempRepo, dir: &Path, relative: &str, content: &str) {
    let target = dir.join(relative);
    fs::create_dir_all(target.parent().expect("父目录")).expect("建父目录");
    fs::write(target, content).expect("写文件");
}

fn branch_exists(repo: &TempRepo, branch: &str) -> bool {
    repo.runner
        .run(
            "git",
            &["rev-parse", "--verify", &format!("refs/heads/{branch}")],
            Some(repo.path()),
        )
        .expect("rev-parse 应可执行")
        .code
        == 0
}

fn porcelain_output(repo: &TempRepo) -> String {
    repo.runner
        .run(
            "git",
            &["worktree", "list", "--porcelain"],
            Some(repo.path()),
        )
        .expect("porcelain 应可执行")
        .stdout
}

fn assert_item(item: &WorktreeItem, expected: &WorktreeItem) {
    assert_eq!(item.name, expected.name, "name");
    assert_eq!(
        path_key(Path::new(&item.path)),
        path_key(Path::new(&expected.path)),
        "path"
    );
    assert_eq!(item.branch, expected.branch, "branch");
    assert_eq!(item.head, expected.head, "head");
    assert_eq!(item.is_main, expected.is_main, "is_main");
    assert_eq!(item.detached, expected.detached, "detached");
    assert_eq!(item.bare, expected.bare, "bare");
    assert_eq!(item.prunable, expected.prunable, "prunable");
}

fn remove_request<'a>(
    cwd: &'a Path,
    target: &'a str,
    worktrees_root: Option<&'a Path>,
    force: bool,
) -> RemoveRequest<'a> {
    RemoveRequest {
        cwd,
        target,
        worktrees_root,
        force,
        delete_branch: false,
    }
}

#[test]
fn list_uses_single_porcelain_and_reports_all_fields() {
    let repo = seeded_repo();
    let root = main_root(&repo);
    let wt_root = forge_root(&repo);
    add_worktree(&repo, "wt-a", &wt_root.join("wt-a"));
    add_worktree(&repo, "wt-b", &wt_root.join("wt-b"));
    add_worktree(&repo, "wt-det", &wt_root.join("wt-det"));
    run_git_at(&repo, &wt_root.join("wt-det"), &["checkout", "--detach"]);
    add_worktree(&repo, "external", &root.join("external"));

    let sha = rev_parse(&repo, repo.path(), "HEAD");
    repo.runner.clear_records();
    let outcome = list(&deps(&repo), repo.path(), None).expect("列表查询应成功");

    let records = repo.runner.records();
    assert_eq!(records.len(), 1, "零额外每树 git 调用");
    assert_eq!(records[0].program, "git");
    assert_eq!(records[0].args, vec!["worktree", "list", "--porcelain"]);
    assert_eq!(records[0].timeout, None, "porcelain 定位不带超时");

    let ListOutcome { worktrees } = outcome;
    assert_eq!(worktrees.len(), 5, "主检出 + 四棵树");
    let base = |name: Option<&str>, path: &Path, branch: Option<&str>, head: &str| WorktreeItem {
        name: name.map(str::to_owned),
        path: path.to_string_lossy().into_owned(),
        branch: branch.map(str::to_owned),
        head: Some(head.to_owned()),
        is_main: false,
        detached: false,
        bare: false,
        prunable: false,
    };
    let expected = vec![
        WorktreeItem {
            is_main: true,
            ..base(None, &root, Some("main"), &sha)
        },
        base(Some("wt-a"), &wt_root.join("wt-a"), Some("wt-a"), &sha),
        base(Some("wt-b"), &wt_root.join("wt-b"), Some("wt-b"), &sha),
        WorktreeItem {
            detached: true,
            ..base(Some("wt-det"), &wt_root.join("wt-det"), None, &sha)
        },
        base(None, &root.join("external"), Some("external"), &sha),
    ];
    for (actual, expected) in worktrees.iter().zip(&expected) {
        assert_item(actual, expected);
    }
}

#[test]
fn list_names_follow_explicit_worktrees_root() {
    let repo = seeded_repo();
    let custom_root = repo.path().join("custom-root");
    add_worktree(&repo, "wt-custom", &custom_root.join("wt-custom"));

    let with_custom = list(&deps(&repo), repo.path(), Some(&custom_root)).expect("列表应成功");
    let found = with_custom
        .worktrees
        .iter()
        .find(|entry| entry.branch.as_deref() == Some("wt-custom"))
        .expect("自定义根下条目应在列");
    assert_eq!(found.name.as_deref(), Some("wt-custom"));

    let default = list(&deps(&repo), repo.path(), None).expect("列表应成功");
    let same = default
        .worktrees
        .iter()
        .find(|entry| entry.branch.as_deref() == Some("wt-custom"))
        .expect("同一棵树在默认根口径下仍在列");
    assert_eq!(same.name, None, "不在生效根目录下的条目 name 为 None");
}

#[test]
fn list_reports_bare_main_checkout_without_head() {
    let repo = seeded_repo();
    let bare = tempfile::tempdir().expect("tempdir");
    let source = repo.path().to_string_lossy().into_owned();
    let target = bare.path().to_string_lossy().into_owned();
    run_git_at(&repo, repo.path(), &["clone", "--bare", &source, &target]);

    let outcome = list(&deps(&repo), bare.path(), None).expect("bare 仓列表应成功");
    assert_eq!(outcome.worktrees.len(), 1);
    let only = &outcome.worktrees[0];
    assert!(only.is_main);
    assert!(only.bare);
    assert_eq!(only.head, None, "bare 主检出无 HEAD 行时 head 为 None");
    assert_eq!(only.branch, None);
    assert_eq!(only.name, None);
    assert!(!only.detached);
    assert!(!only.prunable);
}

#[test]
fn list_marks_missing_directory_as_prunable() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-gone");
    add_worktree(&repo, "wt-gone", &wt_path);
    fs::remove_dir_all(&wt_path).expect("手工删除树目录");

    let outcome = list(&deps(&repo), repo.path(), None).expect("列表应成功");
    let pruned = outcome
        .worktrees
        .iter()
        .find(|entry| entry.branch.as_deref() == Some("wt-gone"))
        .expect("已删目录的登记条目仍在列");
    assert!(pruned.prunable);
    assert!(!pruned.detached);
}

#[test]
fn list_outside_git_repository_is_rejected() {
    let empty = tempfile::tempdir().expect("tempdir");
    let err = list(
        &WorktreeDeps {
            runner: &TestGitRunner::new(empty.path().join("cfg"))
                .with_sandbox_ceiling(empty.path()),
            canonicalize: &worktree_support::TestCanonicalize,
        },
        empty.path(),
        None,
    )
    .expect_err("非仓目录须拒绝");
    assert_eq!(err.code(), "ERR_NOT_A_GIT_REPOSITORY");
}

#[test]
fn remove_by_name_keeps_branch_and_clears_registration() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-a");
    add_worktree(&repo, "wt-a", &wt_path);
    repo.runner.clear_records();

    let outcome = remove(
        &deps(&repo),
        &remove_request(repo.path(), "wt-a", None, false),
    )
    .expect("按名称删除应成功");
    assert!(!outcome.branch_deleted);
    assert_eq!(outcome.diagnostics, Vec::new());
    assert_eq!(path_key(&outcome.path), path_key(&wt_path));

    let records = repo.runner.records();
    let last = records.last().expect("删除命令应被记录");
    assert_eq!(last.args.first().map(String::as_str), Some("worktree"));
    assert_eq!(last.args.get(1).map(String::as_str), Some("remove"));
    assert_eq!(
        path_key(Path::new(last.args.get(2).expect("路径参数").as_str())),
        path_key(&wt_path),
        "非 force 删除不得附加 --force"
    );
    assert_eq!(last.args.len(), 3, "非 force 删除不得附加 --force");
    assert!(!wt_path.exists(), "树目录应被删除");
    assert!(!porcelain_output(&repo).contains("wt-a"), "登记应被清除");
    assert!(branch_exists(&repo, "wt-a"), "默认保留本地分支");
}

#[test]
fn remove_by_absolute_path_hits_same_target() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-b");
    add_worktree(&repo, "wt-b", &wt_path);

    let outcome = remove(
        &deps(&repo),
        &remove_request(repo.path(), &wt_path.to_string_lossy(), None, false),
    )
    .expect("按路径删除应成功");
    assert_eq!(path_key(&outcome.path), path_key(&wt_path));
    assert!(!wt_path.exists());
}

#[test]
fn remove_rejects_main_checkout() {
    let repo = seeded_repo();
    let err = remove(
        &deps(&repo),
        &remove_request(
            repo.path(),
            &main_root(&repo).to_string_lossy(),
            None,
            false,
        ),
    )
    .expect_err("主检出须拒删");
    assert_eq!(err.code(), "ERR_MAIN_CHECKOUT_PROTECTED");
    assert!(
        main_root(&repo).join("README.md").exists(),
        "主检出不得被动"
    );
}

#[test]
fn remove_rejects_unregistered_targets() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-a");
    add_worktree(&repo, "wt-a", &wt_path);

    let err = remove(
        &deps(&repo),
        &remove_request(repo.path(), "ghost", None, false),
    )
    .expect_err("未登记名称须拒删");
    assert_eq!(err.code(), "ERR_TARGET_NOT_REGISTERED");

    let subtree_path = format!("{}{}", wt_path.to_string_lossy(), "/sub");
    let err = remove(
        &deps(&repo),
        &remove_request(repo.path(), &subtree_path, None, false),
    )
    .expect_err("子树前缀路径须拒删");
    assert_eq!(err.code(), "ERR_TARGET_NOT_REGISTERED");

    let name_subtree = "wt-a/sub";
    let err = remove(
        &deps(&repo),
        &remove_request(repo.path(), name_subtree, None, false),
    )
    .expect_err("名称子树前缀须拒删");
    assert_eq!(err.code(), "ERR_TARGET_NOT_REGISTERED");
    assert!(wt_path.exists(), "被拒目标树不得被动");
}

#[test]
fn remove_outside_git_repository_is_rejected() {
    let empty = tempfile::tempdir().expect("tempdir");
    let runner = TestGitRunner::new(empty.path().join("cfg")).with_sandbox_ceiling(empty.path());
    let err = remove(
        &WorktreeDeps {
            runner: &runner,
            canonicalize: &worktree_support::TestCanonicalize,
        },
        &remove_request(empty.path(), "wt-a", None, false),
    )
    .expect_err("非仓 cwd 须拒绝");
    assert_eq!(err.code(), "ERR_NOT_A_GIT_REPOSITORY");
}

type DirtySeeder = fn(&TempRepo, &Path);

#[test]
fn remove_non_force_rejects_all_three_dirty_states() {
    let cases: [(&str, DirtySeeder); 3] = [
        ("已改文件", |repo, wt| {
            write_file_at(repo, wt, "README.md", "dirty");
        }),
        ("未跟踪", |repo, wt| {
            write_file_at(repo, wt, "untracked.txt", "new");
        }),
        ("已暂存", |repo, wt| {
            write_file_at(repo, wt, "staged.txt", "staged");
            run_git_at(repo, wt, &["add", "staged.txt"]);
        }),
    ];
    for (label, seed) in cases {
        let repo = seeded_repo();
        let wt_path = forge_root(&repo).join("wt-dirty");
        add_worktree(&repo, "wt-dirty", &wt_path);
        seed(&repo, &wt_path);

        let err = remove(
            &deps(&repo),
            &remove_request(repo.path(), "wt-dirty", None, false),
        )
        .expect_err(label);
        assert_eq!(err.code(), "ERR_WORKTREE_DIRTY", "state={label}");
        assert!(wt_path.exists(), "state={label} 被拒后树须保留");
        assert!(
            porcelain_output(&repo).contains("wt-dirty"),
            "state={label} 被拒后登记须保留"
        );
    }
}

#[test]
fn remove_force_deletes_dirty_tree_and_keeps_branch() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-dirty");
    add_worktree(&repo, "wt-dirty", &wt_path);
    write_file_at(&repo, &wt_path, "README.md", "dirty");
    repo.runner.clear_records();

    let outcome = remove(
        &deps(&repo),
        &remove_request(repo.path(), "wt-dirty", None, true),
    )
    .expect("force 删除应成功");
    assert_eq!(path_key(&outcome.path), path_key(&wt_path));

    let records = repo.runner.records();
    let last = records.last().expect("删除命令应被记录");
    assert_eq!(last.args.first().map(String::as_str), Some("worktree"));
    assert_eq!(last.args.get(1).map(String::as_str), Some("remove"));
    assert_eq!(
        last.args.last().map(String::as_str),
        Some("--force"),
        "force 须传 --force"
    );
    assert_eq!(
        path_key(Path::new(last.args.get(2).expect("路径参数").as_str())),
        path_key(&wt_path)
    );
    assert!(!wt_path.exists(), "脏树须被强删");
    assert!(
        !porcelain_output(&repo).contains("wt-dirty"),
        "登记应被清除"
    );
    assert!(branch_exists(&repo, "wt-dirty"), "强删仍保留本地分支");
}

#[test]
fn remove_prunable_entry_skips_dirty_check_and_clears_registration() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-gone");
    add_worktree(&repo, "wt-gone", &wt_path);
    fs::remove_dir_all(&wt_path).expect("手工删除树目录");
    repo.runner.clear_records();

    let outcome = remove(
        &deps(&repo),
        &remove_request(repo.path(), "wt-gone", None, false),
    )
    .expect("prunable 条目应跳过脏检直接删除");
    assert_eq!(path_key(&outcome.path), path_key(&wt_path));

    let records = repo.runner.records();
    assert_eq!(records.len(), 2, "仅允许 porcelain 定位与 remove 两调");
    assert!(
        records
            .iter()
            .all(|call| call.args.first().map(String::as_str) != Some("status")),
        "prunable 条目不得执行脏检"
    );
    assert!(
        !porcelain_output(&repo).contains("wt-gone"),
        "prunable 登记应被清理"
    );
}

#[test]
fn remove_git_rejection_maps_to_git_command_failed() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-locked");
    add_worktree(&repo, "wt-locked", &wt_path);
    repo.runner
        .fail_exit(vec!["worktree", "remove"], 128, "fatal: locked");

    let err = remove(
        &deps(&repo),
        &remove_request(repo.path(), "wt-locked", None, false),
    )
    .expect_err("git 拒绝须映射 GitCommandFailed");
    assert_eq!(err.code(), "ERR_GIT_COMMAND_FAILED");
    assert!(wt_path.exists(), "删除失败后树须保留");
}

#[test]
fn remove_spawn_failure_on_dirty_probe_maps_to_git_command_failed() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-spawn");
    add_worktree(&repo, "wt-spawn", &wt_path);
    repo.runner.fail_spawn(vec!["status"], "spawn blocked");

    let err = remove(
        &deps(&repo),
        &remove_request(repo.path(), "wt-spawn", None, false),
    )
    .expect_err("脏检 spawn 失败须映射 GitCommandFailed");
    assert_eq!(err.code(), "ERR_GIT_COMMAND_FAILED");
    assert!(wt_path.exists());
}

#[test]
fn remove_timeout_injection_maps_to_git_command_failed() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-timeout");
    add_worktree(&repo, "wt-timeout", &wt_path);
    repo.runner.fail_timeout(vec!["worktree", "remove"]);

    let err = remove(
        &deps(&repo),
        &remove_request(repo.path(), "wt-timeout", None, true),
    )
    .expect_err("remove 超时须映射 GitCommandFailed");
    assert_eq!(err.code(), "ERR_GIT_COMMAND_FAILED");
    let records = repo.runner.records();
    let last = records.last().expect("删除命令应被记录");
    assert_eq!(last.args.first().map(String::as_str), Some("worktree"));
    assert_eq!(last.args.get(1).map(String::as_str), Some("remove"));
}

fn remove_request_full<'a>(
    repo: &'a TempRepo,
    target: &'a str,
    force: bool,
    delete_branch: bool,
) -> RemoveRequest<'a> {
    RemoveRequest {
        cwd: repo.path(),
        target,
        worktrees_root: None,
        force,
        delete_branch,
    }
}

#[test]
fn remove_delete_branch_deletes_merged_branch_after_worktree_removal() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-m");
    add_worktree(&repo, "wt-m", &wt_path);

    let outcome = remove(
        &deps(&repo),
        &remove_request_full(&repo, "wt-m", false, true),
    )
    .expect("已合入分支的删除应成功");
    assert!(outcome.branch_deleted, "branch_deleted 须为 true");
    assert_eq!(outcome.diagnostics, Vec::new());
    assert!(!wt_path.exists(), "树目录应被删除");
    assert!(!branch_exists(&repo, "wt-m"), "已合入分支应被删除");
}

#[test]
fn remove_delete_branch_unmerged_reports_not_merged_and_keeps_branch() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-nm");
    add_worktree(&repo, "wt-nm", &wt_path);
    write_file_at(&repo, &wt_path, "feature.txt", "unmerged");
    run_git_at(&repo, &wt_path, &["add", "-A"]);
    run_git_at(&repo, &wt_path, &["commit", "-m", "unmerged work"]);

    let err = remove(
        &deps(&repo),
        &remove_request_full(&repo, "wt-nm", false, true),
    )
    .expect_err("未合入分支的安全删除须被拒");
    assert_eq!(err.code(), "ERR_BRANCH_NOT_MERGED");
    assert!(!wt_path.exists(), "worktree 须已在删分支前移除");
    assert!(
        !porcelain_output(&repo).contains("wt-nm"),
        "worktree 登记须已清除"
    );
    assert!(branch_exists(&repo, "wt-nm"), "未合入分支须保留");
    let branch_tip = rev_parse(&repo, repo.path(), "refs/heads/wt-nm");
    let commit_subject = {
        let output = repo
            .runner
            .run(
                "git",
                &["log", "-1", "--format=%s", &branch_tip],
                Some(repo.path()),
            )
            .expect("log 应可执行");
        assert_eq!(output.code, 0);
        output.stdout.trim().to_owned()
    };
    assert_eq!(commit_subject, "unmerged work", "未合入提交须完好");
}

#[test]
fn remove_force_with_delete_branch_force_deletes_unmerged_branch() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-fd");
    add_worktree(&repo, "wt-fd", &wt_path);
    write_file_at(&repo, &wt_path, "feature.txt", "unmerged");
    run_git_at(&repo, &wt_path, &["add", "-A"]);
    run_git_at(&repo, &wt_path, &["commit", "-m", "unmerged work"]);

    let outcome = remove(
        &deps(&repo),
        &remove_request_full(&repo, "wt-fd", true, true),
    )
    .expect("force + delete-branch 应强删");
    assert!(outcome.branch_deleted);
    assert_eq!(outcome.diagnostics, Vec::new());
    assert!(!wt_path.exists());
    assert!(!branch_exists(&repo, "wt-fd"), "force 须强删未合入分支");
}

#[test]
fn remove_delete_branch_on_detached_tree_skips_with_diagnostic() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-det");
    add_worktree(&repo, "wt-det", &wt_path);
    run_git_at(&repo, &wt_path, &["checkout", "--detach"]);
    let sha = rev_parse(&repo, &wt_path, "HEAD");

    let outcome = remove(
        &deps(&repo),
        &remove_request_full(&repo, "wt-det", false, true),
    )
    .expect("detached 树的删除应成功");
    assert!(!outcome.branch_deleted, "detached 不删分支");
    assert_eq!(
        outcome.diagnostics,
        vec![WorktreeDiagnostic::RemoveDetachedBranchSkipped {
            branch: sha.clone(),
        }],
        "detached 须产出跳过诊断"
    );
    assert_eq!(
        outcome.diagnostics[0].code(),
        "remove_detached_branch_skipped"
    );
    assert!(!wt_path.exists(), "树目录应被删除");
    assert!(branch_exists(&repo, "wt-det"), "detached 树不留分支可删");
}

#[test]
fn remove_delete_branch_occupied_by_main_checkout_succeeds_with_diagnostic() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-occ-main");
    add_worktree(&repo, "wt-occ-main", &wt_path);
    write_file_at(&repo, &wt_path, "feature.txt", "unmerged");
    run_git_at(&repo, &wt_path, &["add", "-A"]);
    run_git_at(&repo, &wt_path, &["commit", "-m", "unmerged work"]);
    run_git_at(
        &repo,
        repo.path(),
        &["checkout", "--ignore-other-worktrees", "wt-occ-main"],
    );

    let outcome = remove(
        &deps(&repo),
        &remove_request_full(&repo, "wt-occ-main", false, true),
    )
    .expect("分支被主检出占用时删除不得失败");
    assert!(!outcome.branch_deleted, "被占用分支不得报已删");
    assert_eq!(
        outcome.diagnostics,
        vec![WorktreeDiagnostic::BranchStillCheckedOut {
            branch: "wt-occ-main".to_owned(),
        }],
        "须产出 typed 占用诊断"
    );
    assert_eq!(
        outcome.diagnostics[0].code(),
        "branch_still_checked_out",
        "诊断码须精确"
    );
    assert!(!wt_path.exists(), "树目录仍应被删除");
    assert!(branch_exists(&repo, "wt-occ-main"), "被占用分支须保留");
}

#[test]
fn remove_delete_branch_occupied_by_other_worktree_succeeds_with_diagnostic() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-occ-a");
    add_worktree(&repo, "wt-occ-a", &wt_path);
    write_file_at(&repo, &wt_path, "feature.txt", "unmerged");
    run_git_at(&repo, &wt_path, &["add", "-A"]);
    run_git_at(&repo, &wt_path, &["commit", "-m", "unmerged work"]);
    let holder = forge_root(&repo).join("wt-occ-b");
    run_git_at(
        &repo,
        repo.path(),
        &[
            "worktree",
            "add",
            "--force",
            holder.to_string_lossy().as_ref(),
            "wt-occ-a",
        ],
    );

    let outcome = remove(
        &deps(&repo),
        &remove_request_full(&repo, "wt-occ-a", false, true),
    )
    .expect("分支被他树占用时删除不得失败");
    assert!(!outcome.branch_deleted, "被占用分支不得报已删");
    assert_eq!(
        outcome.diagnostics,
        vec![WorktreeDiagnostic::BranchStillCheckedOut {
            branch: "wt-occ-a".to_owned(),
        }],
        "须产出 typed 占用诊断"
    );
    assert!(!wt_path.exists(), "树目录仍应被删除");
    assert!(holder.exists(), "占用他树不得被动");
    assert!(branch_exists(&repo, "wt-occ-a"), "被占用分支须保留");
}

fn checkout_request<'a>(repo: &'a TempRepo, target: &'a str) -> CheckoutRequest<'a> {
    CheckoutRequest {
        cwd: repo.path(),
        branch: "main",
        target: Some(target),
        worktrees_root: None,
        from: None,
        create: false,
    }
}

#[test]
fn checkout_rejects_modified_target_worktree() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-c");
    add_worktree(&repo, "wt-c", &wt_path);
    let head_before = rev_parse(&repo, &wt_path, "HEAD");
    write_file_at(&repo, &wt_path, "README.md", "dirty");

    let err =
        checkout(&deps(&repo), &checkout_request(&repo, "wt-c")).expect_err("已改目标树须拒绝切换");
    assert_eq!(err.code(), "ERR_WORKTREE_DIRTY");
    assert!(wt_path.exists(), "被拒后树须保留");
    assert_eq!(
        rev_parse(&repo, &wt_path, "HEAD"),
        head_before,
        "HEAD 不得被动"
    );
    assert!(
        porcelain_output(&repo).contains("wt-c"),
        "被拒后 worktree 登记须原样保留"
    );
    let readme = fs::read_to_string(wt_path.join("README.md")).expect("读文件");
    assert_eq!(readme, "dirty", "工作区文件不得被动");
}

#[test]
fn checkout_rejects_untracked_files_in_target_worktree() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-u");
    add_worktree(&repo, "wt-u", &wt_path);
    let head_before = rev_parse(&repo, &wt_path, "HEAD");
    write_file_at(&repo, &wt_path, "untracked.txt", "new");

    let err = checkout(&deps(&repo), &checkout_request(&repo, "wt-u"))
        .expect_err("含未跟踪文件的目标树须拒绝切换");
    assert_eq!(err.code(), "ERR_WORKTREE_DIRTY");
    assert!(wt_path.exists(), "被拒后树须保留");
    assert_eq!(
        rev_parse(&repo, &wt_path, "HEAD"),
        head_before,
        "HEAD 不得被动"
    );
    assert!(
        wt_path.join("untracked.txt").exists(),
        "未跟踪文件须原样保留"
    );
}

fn checkout_request_full<'a>(
    _repo: &'a TempRepo,
    cwd: &'a Path,
    branch: &'a str,
    target: Option<&'a str>,
    from: Option<&'a str>,
    create: bool,
) -> CheckoutRequest<'a> {
    CheckoutRequest {
        cwd,
        branch,
        target,
        worktrees_root: None,
        from,
        create,
    }
}

fn checkout_at_repo<'a>(
    repo: &'a TempRepo,
    branch: &'a str,
    target: Option<&'a str>,
    from: Option<&'a str>,
    create: bool,
) -> CheckoutRequest<'a> {
    checkout_request_full(repo, repo.path(), branch, target, from, create)
}

#[test]
fn checkout_rejects_invalid_branch_name() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-inv");
    add_worktree(&repo, "wt-inv", &wt_path);
    let head_before = rev_parse(&repo, &wt_path, "HEAD");
    repo.runner.clear_records();

    let err = checkout(
        &deps(&repo),
        &checkout_at_repo(&repo, "bad..name", Some("wt-inv"), None, false),
    )
    .expect_err("非法分支名须拒绝切换");
    assert_eq!(err.code(), "ERR_BRANCH_NAME_INVALID");
    let records = repo.runner.records();
    assert!(
        records
            .iter()
            .any(|call| call.args == vec!["check-ref-format", "--branch", "bad..name"]),
        "须先经 check-ref-format 校验"
    );
    assert_eq!(
        rev_parse(&repo, &wt_path, "HEAD"),
        head_before,
        "非法名被拒后 HEAD 不得被动"
    );
    assert!(wt_path.exists(), "目标树不得被动");
    assert!(
        porcelain_output(&repo).contains("wt-inv"),
        "两树登记不得被动"
    );
}

#[test]
fn checkout_rejects_branch_checked_out_in_other_worktree() {
    let repo = seeded_repo();
    let wt_a = forge_root(&repo).join("wt-a");
    let wt_b = forge_root(&repo).join("wt-b");
    add_worktree(&repo, "wt-a", &wt_a);
    add_worktree(&repo, "wt-b", &wt_b);
    let head_a = rev_parse(&repo, &wt_a, "HEAD");
    let head_b = rev_parse(&repo, &wt_b, "HEAD");

    let err = checkout(
        &deps(&repo),
        &checkout_at_repo(&repo, "wt-a", Some("wt-b"), None, false),
    )
    .expect_err("他树占用须拒绝切换");
    assert_eq!(err.code(), "ERR_BRANCH_CHECKED_OUT");
    assert_eq!(rev_parse(&repo, &wt_a, "HEAD"), head_a, "占用树不得被动");
    assert_eq!(rev_parse(&repo, &wt_b, "HEAD"), head_b, "目标树不得被动");
    assert!(wt_a.exists() && wt_b.exists(), "两树均须保留");
}

#[test]
fn checkout_same_branch_on_target_tree_is_idempotent() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-c");
    add_worktree(&repo, "wt-c", &wt_path);
    let head_before = rev_parse(&repo, &wt_path, "HEAD");

    let outcome = checkout(
        &deps(&repo),
        &checkout_at_repo(&repo, "wt-c", Some("wt-c"), Some("main"), true),
    )
    .expect("目标树自身已检出同名分支须幂等成功");
    assert_eq!(path_key(&outcome.path), path_key(&wt_path));
    assert_eq!(outcome.branch, "wt-c");
    assert!(!outcome.created_branch, "幂等命中不得新建分支");
    assert_eq!(outcome.diagnostics, Vec::new());
    assert_eq!(
        rev_parse(&repo, &wt_path, "HEAD"),
        head_before,
        "幂等命中不得动 HEAD"
    );
    let records = repo.runner.records();
    assert!(
        records
            .iter()
            .all(|call| call.args.first().map(String::as_str) != Some("switch")),
        "幂等命中不得执行 switch（create/from 须被忽略）"
    );
}

#[test]
fn checkout_switches_to_existing_local_branch() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-loc");
    add_worktree(&repo, "wt-loc", &wt_path);
    run_git(&repo, &["branch", "side"]);
    let side_tip = rev_parse(&repo, repo.path(), "refs/heads/side");

    let outcome = checkout(
        &deps(&repo),
        &checkout_at_repo(&repo, "side", Some("wt-loc"), None, false),
    )
    .expect("本地分支切换应成功");
    assert_eq!(path_key(&outcome.path), path_key(&wt_path));
    assert_eq!(outcome.branch, "side");
    assert!(!outcome.created_branch, "既有本地分支不新建");
    assert_eq!(outcome.diagnostics, Vec::new());
    assert_eq!(
        rev_parse(&repo, &wt_path, "HEAD"),
        side_tip,
        "目标树应切到 side"
    );
}

#[test]
fn checkout_tracks_origin_branch_after_fetch_prune() {
    let repo = seeded_repo();
    let bare = init_bare_remote();
    add_origin(&repo, bare.path());
    run_git(&repo, &["checkout", "-b", "remote-feat"]);
    repo.write_file("feat.txt", "remote");
    repo.commit_all("remote feat");
    run_git(&repo, &["push", "origin", "remote-feat"]);
    run_git(&repo, &["checkout", "main"]);
    run_git(&repo, &["branch", "-D", "remote-feat"]);
    let wt_path = forge_root(&repo).join("wt-track");
    add_worktree(&repo, "wt-track", &wt_path);
    repo.runner.clear_records();

    let outcome = checkout(
        &deps(&repo),
        &checkout_at_repo(&repo, "remote-feat", Some("wt-track"), None, false),
    )
    .expect("origin 分支跟踪切换应成功");
    assert!(outcome.created_branch, "跟踪切须新建本地跟踪分支");
    assert_eq!(outcome.branch, "remote-feat");
    assert_eq!(outcome.diagnostics, Vec::new());

    let records = repo.runner.records();
    let fetch = records
        .iter()
        .find(|call| call.args == vec!["fetch", "--prune", "origin"])
        .expect("须执行 fetch --prune origin");
    assert_eq!(
        fetch.timeout,
        Some(Duration::from_secs(60)),
        "fetch 须带 60s 超时"
    );
    let switch = records
        .iter()
        .find(|call| call.args.first().map(String::as_str) == Some("switch"))
        .expect("须执行 switch");
    assert_eq!(
        switch.args,
        vec![
            "switch",
            "--create",
            "remote-feat",
            "--track",
            "origin/remote-feat"
        ]
    );
    let upstream = repo
        .runner
        .run(
            "git",
            &["rev-parse", "--abbrev-ref", "remote-feat@{upstream}"],
            Some(&wt_path),
        )
        .expect("rev-parse 应可执行");
    assert_eq!(
        upstream.code, 0,
        "上游须为 origin/remote-feat：{}",
        upstream.stderr
    );
    assert_eq!(upstream.stdout.trim(), "origin/remote-feat");
}

#[test]
fn checkout_fetch_failure_degrades_with_diagnostic() {
    let repo = seeded_repo();
    let missing = tempfile::tempdir().expect("tempdir");
    let origin_path = missing.path().join("never-existing-origin");
    add_origin(&repo, &origin_path);
    let wt_path = forge_root(&repo).join("wt-deg");
    add_worktree(&repo, "wt-deg", &wt_path);
    let head = rev_parse(&repo, &wt_path, "HEAD");

    let outcome = checkout(
        &deps(&repo),
        &checkout_at_repo(&repo, "degraded-feat", Some("wt-deg"), None, true),
    )
    .expect("fetch 失败须降级按第三层建切");
    assert!(outcome.created_branch);
    assert_eq!(outcome.diagnostics.len(), 1, "须产出单条降级诊断");
    assert_eq!(
        outcome.diagnostics[0].code(),
        "fetch_prune_failed",
        "降级诊断码须精确"
    );
    assert!(
        matches!(outcome.diagnostics[0], WorktreeDiagnostic::FetchPruneFailed { ref reason } if !reason.is_empty()),
        "降级诊断须携带失败原因"
    );
    assert!(branch_exists(&repo, "degraded-feat"));
    assert_eq!(
        rev_parse(&repo, &wt_path, "HEAD"),
        head,
        "降级建切来源须为 HEAD"
    );
    assert_eq!(
        rev_parse(&repo, repo.path(), "refs/heads/degraded-feat"),
        head
    );
}

#[test]
fn checkout_create_makes_branch_from_head() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-fresh");
    add_worktree(&repo, "wt-fresh", &wt_path);
    let head = rev_parse(&repo, &wt_path, "HEAD");

    let outcome = checkout(
        &deps(&repo),
        &checkout_at_repo(&repo, "fresh-feat", Some("wt-fresh"), None, true),
    )
    .expect("--create 建切应成功");
    assert!(outcome.created_branch);
    assert_eq!(outcome.diagnostics, Vec::new());
    assert_eq!(rev_parse(&repo, &wt_path, "HEAD"), head);
    assert_eq!(rev_parse(&repo, repo.path(), "refs/heads/fresh-feat"), head);
}

#[test]
fn checkout_from_existing_branch_creates_new_branch_at_source() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-from");
    add_worktree(&repo, "wt-from", &wt_path);
    run_git(&repo, &["branch", "base"]);
    let base_tip = rev_parse(&repo, repo.path(), "refs/heads/base");

    let outcome = checkout(
        &deps(&repo),
        &checkout_at_repo(&repo, "from-feat", Some("wt-from"), Some("base"), false),
    )
    .expect("--from 建切应成功");
    assert!(outcome.created_branch);
    assert_eq!(outcome.diagnostics, Vec::new());
    assert_eq!(rev_parse(&repo, &wt_path, "HEAD"), base_tip);
    assert_eq!(
        rev_parse(&repo, repo.path(), "refs/heads/from-feat"),
        base_tip
    );
}

#[test]
fn checkout_missing_from_branch_reports_source_missing() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-src");
    add_worktree(&repo, "wt-src", &wt_path);

    let err = checkout(
        &deps(&repo),
        &checkout_at_repo(&repo, "ghost-from", Some("wt-src"), Some("ghost"), false),
    )
    .expect_err("来源分支不存在须拒绝");
    assert_eq!(err.code(), "ERR_SOURCE_BRANCH_MISSING");
    assert!(!branch_exists(&repo, "ghost-from"), "被拒后不得残留新分支");
}

#[test]
fn checkout_unknown_branch_without_switch_or_from_reports_not_found() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-gst");
    add_worktree(&repo, "wt-gst", &wt_path);
    let head_before = rev_parse(&repo, &wt_path, "HEAD");
    repo.runner.clear_records();

    let err = checkout(
        &deps(&repo),
        &checkout_at_repo(&repo, "ghost", Some("wt-gst"), None, false),
    )
    .expect_err("分支不存在且未指定 create/from 须拒绝");
    assert_eq!(err.code(), "ERR_BRANCH_NOT_FOUND");
    let records = repo.runner.records();
    assert!(
        records
            .iter()
            .all(|call| call.args.first().map(String::as_str) != Some("switch")),
        "拒绝路径不得执行 switch"
    );
    assert!(
        records
            .iter()
            .all(|call| call.args.first().map(String::as_str) != Some("fetch")),
        "无 origin 时不得执行 fetch"
    );
    assert!(!branch_exists(&repo, "ghost"));
    assert_eq!(rev_parse(&repo, &wt_path, "HEAD"), head_before);
}

#[test]
fn checkout_failed_switch_cleans_created_branch() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-cln");
    add_worktree(&repo, "wt-cln", &wt_path);
    let head_before = rev_parse(&repo, &wt_path, "HEAD");
    repo.runner
        .fail_exit(vec!["switch"], 128, "fatal: injected switch failure");

    let err = checkout(
        &deps(&repo),
        &checkout_at_repo(&repo, "cleanup-feat", Some("wt-cln"), None, true),
    )
    .expect_err("switch 失败须映射 GitCommandFailed");
    assert_eq!(err.code(), "ERR_GIT_COMMAND_FAILED");
    assert!(
        !branch_exists(&repo, "cleanup-feat"),
        "新建本地分支须被清理"
    );
    let records = repo.runner.records();
    assert!(
        records
            .iter()
            .any(|call| call.args == vec!["branch", "-D", "cleanup-feat"]),
        "清理须走 branch -D 且不动 origin/*"
    );
    assert!(
        !records.iter().any(|call| call
            .args
            .contains(&"refs/remotes/origin/cleanup-feat".to_owned())),
        "清理不得触碰 origin/* 引用"
    );
    assert_eq!(rev_parse(&repo, &wt_path, "HEAD"), head_before);
}

#[test]
fn checkout_reuses_target_tree_with_ignored_build_files() {
    let repo = init_repo();
    repo.write_file("README.md", "hello");
    repo.write_file(".gitignore", "target/\n");
    repo.commit_all("init");
    let wt_path = forge_root(&repo).join("wt-reuse");
    add_worktree(&repo, "wt-reuse", &wt_path);
    write_file_at(&repo, &wt_path, "target/marker", "artifact-bytes");

    let outcome = checkout(
        &deps(&repo),
        &checkout_at_repo(&repo, "reuse-feat", Some("wt-reuse"), None, true),
    )
    .expect("复用切换应成功");
    assert!(outcome.created_branch);
    let marker = fs::read_to_string(wt_path.join("target").join("marker")).expect("读构建产物");
    assert_eq!(
        marker, "artifact-bytes",
        "构建产物须字节原样存续（非删除重建）"
    );
    let readme = fs::read_to_string(wt_path.join("README.md")).expect("读文件");
    assert_eq!(readme, "hello");
    assert!(
        porcelain_output(&repo).contains("wt-reuse"),
        "porcelain 登记路径不得变动"
    );
}

#[test]
fn checkout_main_checkout_as_target_switches_branch() {
    let repo = seeded_repo();
    run_git(&repo, &["branch", "side"]);
    let side_tip = rev_parse(&repo, repo.path(), "refs/heads/side");
    let root_text = main_root(&repo).to_string_lossy().into_owned();

    let outcome = checkout(
        &deps(&repo),
        &checkout_at_repo(&repo, "side", Some(&root_text), None, false),
    )
    .expect("主检出作为目标应可切换");
    assert!(!outcome.created_branch);
    assert_eq!(path_key(&outcome.path), path_key(&main_root(&repo)));
    assert_eq!(rev_parse(&repo, repo.path(), "HEAD"), side_tip);
}

#[test]
fn checkout_without_target_locates_enclosing_worktree() {
    let repo = seeded_repo();
    let wt_path = forge_root(&repo).join("wt-sub");
    add_worktree(&repo, "wt-sub", &wt_path);
    run_git(&repo, &["branch", "side"]);
    let side_tip = rev_parse(&repo, repo.path(), "refs/heads/side");
    let sub = wt_path.join("nested").join("dir");
    fs::create_dir_all(&sub).expect("建子目录");

    let outcome = checkout(
        &deps(&repo),
        &checkout_request_full(&repo, &sub, "side", None, None, false),
    )
    .expect("worktree 子目录内无参执行应按最长前缀定位");
    assert_eq!(path_key(&outcome.path), path_key(&wt_path));
    assert_eq!(rev_parse(&repo, &wt_path, "HEAD"), side_tip);
}

#[test]
fn checkout_unborn_repo_without_from_is_rejected() {
    let repo = init_repo();
    let exclude = repo.path().join(".git").join("info").join("exclude");
    let mut rules = fs::read_to_string(&exclude).unwrap_or_default();
    rules.push_str("empty.gitconfig\n");
    fs::write(&exclude, rules).expect("写 info/exclude");

    let err = checkout(
        &deps(&repo),
        &checkout_at_repo(&repo, "feat", None, None, false),
    )
    .expect_err("unborn 仓缺来源须拒绝");
    assert_eq!(err.code(), "ERR_UNBORN_REPOSITORY");
    assert!(!branch_exists(&repo, "feat"), "被拒后不得残留新分支");
}
