#![cfg(test)]

mod worktree_support;

use std::fs;
use std::path::{Path, PathBuf};

use forge_infra::ports::{Canonicalize, CommandRunner};
use forge_infra::worktree::{
    CheckoutRequest, ListOutcome, RemoveRequest, WorktreeDeps, WorktreeDiagnostic, WorktreeItem,
    checkout, list, remove,
};

use worktree_support::{TempRepo, init_repo, run_git};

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
            runner: &worktree_support::TestGitRunner::new(empty.path().join("cfg")),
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
    let repo = seeded_repo();
    let empty = tempfile::tempdir().expect("tempdir");
    let err = remove(
        &deps(&repo),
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
