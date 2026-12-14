#![cfg(test)]

mod worktree_support;

use std::fs;
use std::path::{Path, PathBuf};

use forge_infra::ports::{Canonicalize, CommandRunner};
use forge_infra::worktree::{CreateRequest, WorktreeDeps, create, push};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(windows)]
use std::os::windows::fs::symlink_file;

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
    includes: &'a [String],
) -> CreateRequest<'a> {
    CreateRequest {
        cwd,
        name,
        branch,
        path: None,
        worktrees_root: None,
        from: None,
        includes,
    }
}

fn includes_of(entries: &[&str]) -> Vec<String> {
    entries.iter().map(|entry| (*entry).to_owned()).collect()
}

fn seeded_repo() -> TempRepo {
    let repo = init_repo();
    repo.write_file("README.md", "hello");
    repo.commit_all("init");
    repo
}

fn default_target(repo: &TempRepo, name: &str) -> PathBuf {
    main_root(repo).join(".forge").join("worktrees").join(name)
}

fn branch_listing(repo: &TempRepo, branch: &str) -> String {
    let output = repo
        .runner
        .run("git", &["branch", "--list", branch], Some(repo.path()))
        .expect("git 子进程应可启动");
    assert_eq!(output.code, 0, "branch --list 失败：{}", output.stderr);
    output.stdout
}

fn porcelain_text(repo: &TempRepo) -> String {
    let output = repo
        .runner
        .run(
            "git",
            &["worktree", "list", "--porcelain"],
            Some(repo.path()),
        )
        .expect("git 子进程应可启动");
    assert_eq!(output.code, 0, "porcelain 读取失败：{}", output.stderr);
    output.stdout
}

fn porcelain_path_key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn assert_target_absent(target: &Path) {
    let outcome = target.try_exists().map_err(|error| error.kind());
    assert!(
        matches!(outcome, Ok(false) | Err(std::io::ErrorKind::NotADirectory)),
        "回滚后目标目录不得残留：{target:?}，实际={outcome:?}"
    );
}

fn assert_branch_absent(repo: &TempRepo, branch: &str) {
    let listing = branch_listing(repo, branch);
    let tokens: Vec<&str> = listing.split_whitespace().collect();
    assert_eq!(
        tokens,
        Vec::<&str>::new(),
        "新建分支 {branch} 回滚后不得残留"
    );
}

fn assert_branch_present(repo: &TempRepo, branch: &str) {
    let listing = branch_listing(repo, branch);
    let tokens: Vec<&str> = listing.split_whitespace().collect();
    assert_eq!(
        tokens.last().copied(),
        Some(branch),
        "既有分支 {branch} 不得被回滚删除"
    );
}

fn assert_porcelain_free_of(repo: &TempRepo, target: &Path) {
    let key = porcelain_path_key(target);
    assert_eq!(
        porcelain_text(repo).find(&key),
        None,
        "porcelain 不得残留目标路径登记：{key}"
    );
}

fn assert_no_residue(repo: &TempRepo, target: &Path) {
    assert_target_absent(target);
    assert_porcelain_free_of(repo, target);
}

#[test]
fn injected_add_failure_rolls_back_reused_existing_branch() {
    let repo = seeded_repo();
    run_git(&repo, &["branch", "feat-a"]);
    repo.runner
        .fail_exit(vec!["worktree", "add"], 128, "fatal: injected");
    let err = create(
        &deps(&repo),
        &request(&repo, "wt-a", repo.path(), Some("feat-a"), &[]),
    )
    .expect_err("注入 worktree add 失败须上抛");
    assert_eq!(err.code(), "ERR_GIT_COMMAND_FAILED");
    assert!(
        err.to_string().contains("fatal: injected"),
        "git stderr 摘要须进错误 message：{err}"
    );
    assert_no_residue(&repo, &default_target(&repo, "wt-a"));
    assert_branch_present(&repo, "feat-a");
}

#[test]
fn injected_add_failure_rolls_back_new_local_branch() {
    let repo = seeded_repo();
    repo.runner
        .fail_exit(vec!["worktree", "add"], 128, "fatal: injected");
    let err = create(
        &deps(&repo),
        &request(&repo, "wt-a", repo.path(), None, &[]),
    )
    .expect_err("注入 worktree add 失败须上抛");
    assert_eq!(err.code(), "ERR_GIT_COMMAND_FAILED");
    assert!(
        err.to_string().contains("fatal: injected"),
        "git stderr 摘要须进错误 message：{err}"
    );
    assert_no_residue(&repo, &default_target(&repo, "wt-a"));
    assert_branch_absent(&repo, "wt-a");
}

#[test]
fn injected_track_add_failure_rolls_back_new_tracking_branch_keeps_remote_ref() {
    let remote = init_bare_remote();
    let repo = seeded_repo();
    add_origin(&repo, remote.path());
    run_git(&repo, &["branch", "feat-r"]);
    run_git(&repo, &["push", "origin", "feat-r"]);
    run_git(&repo, &["branch", "-D", "feat-r"]);
    repo.runner.clear_records();
    repo.runner
        .fail_exit(vec!["worktree", "add", "--track"], 128, "fatal: injected");
    let err = create(
        &deps(&repo),
        &request(&repo, "wt-r", repo.path(), Some("feat-r"), &[]),
    )
    .expect_err("注入跟踪建树失败须上抛");
    assert_eq!(err.code(), "ERR_GIT_COMMAND_FAILED");
    assert!(
        err.to_string().contains("fatal: injected"),
        "git stderr 摘要须进错误 message：{err}"
    );
    assert_no_residue(&repo, &default_target(&repo, "wt-r"));
    assert_branch_absent(&repo, "feat-r");
    let remote_ref = repo
        .runner
        .run(
            "git",
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                "refs/remotes/origin/feat-r",
            ],
            Some(repo.path()),
        )
        .expect("git 子进程应可启动");
    assert_eq!(
        remote_ref.code, 0,
        "远程跟踪分支 refs/remotes/origin/* 不得被回滚删除"
    );
}

#[test]
fn branch_checked_out_elsewhere_native_rejection_leaves_no_residue() {
    let repo = seeded_repo();
    let other = default_target(&repo, "other");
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
    let err = create(
        &deps(&repo),
        &request(&repo, "wt-two", repo.path(), Some("feat"), &[]),
    )
    .expect_err("他树已检出同名分支须拒绝");
    assert_eq!(err.code(), "ERR_BRANCH_CHECKED_OUT");
    assert_no_residue(&repo, &default_target(&repo, "wt-two"));
    assert_branch_present(&repo, "feat");
    assert!(
        porcelain_text(&repo).contains(&porcelain_path_key(&other)),
        "他树条目须保持登记"
    );
}

#[test]
fn pre_existing_file_on_target_path_cleans_leftover_branch() {
    let repo = seeded_repo();
    let worktrees_root = main_root(&repo).join(".forge").join("worktrees");
    fs::create_dir_all(&worktrees_root).expect("建默认根");
    let blocker = worktrees_root.join("blocker");
    fs::write(&blocker, "keep-me").expect("预置既有文件");
    let target = worktrees_root.join("blocker").join("inner");
    let err = create(
        &deps(&repo),
        &request(&repo, "blocker/inner", repo.path(), None, &[]),
    )
    .expect_err("目标路径被既有文件阻断须让 worktree add -b 中段失败");
    assert_eq!(err.code(), "ERR_GIT_COMMAND_FAILED");
    assert_no_residue(&repo, &target);
    assert_branch_absent(&repo, "blocker/inner");
    let preserved = fs::read(&blocker).expect("既有文件应完好");
    assert_eq!(preserved, b"keep-me");
}

#[test]
fn include_source_missing_rolls_back_creation() {
    let repo = seeded_repo();
    let includes = includes_of(&["nope.txt"]);
    let err = create(
        &deps(&repo),
        &request(&repo, "wt-a", repo.path(), None, &includes),
    )
    .expect_err("includes 缺文件须 fail-closed");
    assert_eq!(err.code(), "ERR_INCLUDE_SOURCE_MISSING");
    assert_no_residue(&repo, &default_target(&repo, "wt-a"));
    assert_branch_absent(&repo, "wt-a");
    let adds: Vec<_> = repo
        .runner
        .records()
        .into_iter()
        .filter(|call| call.args.get(1).map(String::as_str) == Some("add"))
        .collect();
    assert_eq!(adds.len(), 1, "回滚前应恰好执行一次 worktree add：{adds:?}");
    assert_eq!(adds[0].program, "git");
    assert_eq!(adds[0].args[1], "add");
}

#[test]
fn fetch_timeout_degrade_then_include_failure_rolls_back_new_local_branch() {
    let remote = init_bare_remote();
    let repo = seeded_repo();
    add_origin(&repo, remote.path());
    repo.runner.fail_timeout(vec!["fetch"]);
    let includes = includes_of(&["nope.txt"]);
    let err = create(
        &deps(&repo),
        &request(&repo, "wt-a", repo.path(), None, &includes),
    )
    .expect_err("fetch 降级后 includes 缺文件须 fail-closed");
    assert_eq!(err.code(), "ERR_INCLUDE_SOURCE_MISSING");
    assert_no_residue(&repo, &default_target(&repo, "wt-a"));
    assert_branch_absent(&repo, "wt-a");
    let fetch = repo
        .runner
        .records()
        .into_iter()
        .find(|call| call.args == vec!["fetch", "--prune", "origin"])
        .expect("须先执行 fetch --prune origin");
    assert_eq!(fetch.timeout, Some(std::time::Duration::from_secs(60)));
}

#[test]
fn include_source_directory_rolls_back_creation() {
    let repo = seeded_repo();
    repo.write_file("docs/index.md", "docs");
    repo.commit_all("docs");
    let includes = includes_of(&["docs"]);
    let err = create(
        &deps(&repo),
        &request(&repo, "wt-a", repo.path(), None, &includes),
    )
    .expect_err("includes 指名目录须 fail-closed");
    assert_eq!(err.code(), "ERR_INCLUDE_SOURCE_DIRECTORY");
    assert_no_residue(&repo, &default_target(&repo, "wt-a"));
    assert_branch_absent(&repo, "wt-a");
}

fn plant_escape_symlink(repo: &TempRepo, escape_target: &Path) {
    let link = repo.path().join("outside.txt");
    #[cfg(unix)]
    std::os::unix::fs::symlink(escape_target, &link).expect("建软链");
    #[cfg(windows)]
    symlink_file(escape_target, &link).expect("建软链");
}

#[test]
#[cfg(unix)]
fn include_symlink_escape_outside_root_rolls_back_creation() {
    let escape_dir = tempfile::tempdir().expect("外部目录");
    let escape_file = escape_dir.path().join("secret.txt");
    fs::write(&escape_file, "outside").expect("写外部文件");
    let repo = seeded_repo();
    plant_escape_symlink(&repo, &escape_file);
    let includes = includes_of(&["outside.txt"]);
    let err = create(
        &deps(&repo),
        &request(&repo, "wt-a", repo.path(), None, &includes),
    )
    .expect_err("软链越界须 fail-closed");
    assert_eq!(err.code(), "ERR_INCLUDE_ESCAPE_ROOT");
    assert_no_residue(&repo, &default_target(&repo, "wt-a"));
    assert_branch_absent(&repo, "wt-a");
}

#[test]
#[cfg(windows)]
#[ignore = "需要符号链接特权，见豁免台账"]
fn include_symlink_escape_outside_root_rolls_back_creation_windows() {
    let escape_dir = tempfile::tempdir().expect("外部目录");
    let escape_file = escape_dir.path().join("secret.txt");
    fs::write(&escape_file, "outside").expect("写外部文件");
    let repo = seeded_repo();
    plant_escape_symlink(&repo, &escape_file);
    let includes = includes_of(&["outside.txt"]);
    let err = create(
        &deps(&repo),
        &request(&repo, "wt-a", repo.path(), None, &includes),
    )
    .expect_err("联接越界须 fail-closed");
    assert_eq!(err.code(), "ERR_INCLUDE_ESCAPE_ROOT");
    assert_no_residue(&repo, &default_target(&repo, "wt-a"));
    assert_branch_absent(&repo, "wt-a");
}

#[test]
#[cfg(unix)]
fn include_copy_io_failure_rolls_back_creation() {
    let repo = seeded_repo();
    repo.write_file("locked.txt", "content");
    repo.commit_all("locked");
    let source = repo.path().join("locked.txt");
    fs::set_permissions(&source, fs::Permissions::from_mode(0o000)).expect("置权限");
    let includes = includes_of(&["locked.txt"]);
    let err = create(
        &deps(&repo),
        &request(&repo, "wt-a", repo.path(), None, &includes),
    )
    .expect_err("源文件不可读须映射拷贝失败");
    assert_eq!(err.code(), "ERR_INCLUDE_COPY_FAILED");
    assert_no_residue(&repo, &default_target(&repo, "wt-a"));
    assert_branch_absent(&repo, "wt-a");
    fs::set_permissions(&source, fs::Permissions::from_mode(0o644)).expect("还原权限");
}

#[test]
fn rollback_failure_reports_create_rollback_failed() {
    let repo = seeded_repo();
    repo.runner
        .fail_spawn(vec!["worktree", "prune"], "prune blocked");
    let includes = includes_of(&["nope.txt"]);
    let err = create(
        &deps(&repo),
        &request(&repo, "wt-a", repo.path(), None, &includes),
    )
    .expect_err("回滚自身失败须映射 CreateRollbackFailed");
    assert_eq!(err.code(), "ERR_CREATE_ROLLBACK_FAILED");
    let text = err.to_string();
    assert!(
        text.contains("includes 指名路径在主检出中不存在"),
        "原始失败原因须与回滚失败原因同时可见：{text}"
    );
    assert!(
        text.contains("prune blocked"),
        "回滚失败原因须与原始失败原因同时可见：{text}"
    );
}

#[test]
fn push_splits_upstream_by_longest_configured_remote_with_slash() {
    let remote = init_bare_remote();
    let repo = seeded_repo();
    run_git(
        &repo,
        &[
            "remote",
            "add",
            "a/b",
            remote.path().to_string_lossy().as_ref(),
        ],
    );
    run_git(&repo, &["checkout", "-b", "feature/x"]);
    run_git(&repo, &["push", "a/b", "feature/x"]);
    run_git(&repo, &["fetch", "a/b"]);
    run_git(&repo, &["branch", "--set-upstream-to=a/b/feature/x"]);
    let outcome = push(&deps(&repo), repo.path(), None, None)
        .expect("远端名含 / 时须按已配置 remote 最长前缀切分");
    assert!(outcome.pushed);
    assert_eq!(outcome.remote, "a/b");
    assert_eq!(outcome.refspec, "feature/x:feature/x");
}

#[test]
fn push_keeps_slash_branch_name_after_origin_split() {
    let remote = init_bare_remote();
    let repo = seeded_repo();
    add_origin(&repo, remote.path());
    run_git(&repo, &["checkout", "-b", "feature/x"]);
    run_git(&repo, &["push", "origin", "feature/x"]);
    run_git(&repo, &["fetch", "origin"]);
    run_git(&repo, &["branch", "--set-upstream-to=origin/feature/x"]);
    let outcome =
        push(&deps(&repo), repo.path(), None, None).expect("分支名含 / 时不得被 upstream 切分吞掉");
    assert!(outcome.pushed);
    assert_eq!(outcome.remote, "origin");
    assert_eq!(outcome.refspec, "feature/x:feature/x");
}

#[test]
fn includes_copy_creates_missing_parent_dirs_and_overwrites_byte_for_byte() {
    let repo = seeded_repo();
    repo.write_file("deep/nested/asset.txt", "payload-bytes");
    repo.write_file("README.md", "hello");
    repo.commit_all("assets");
    let includes = includes_of(&["deep/nested/asset.txt", "README.md"]);
    let outcome = create(
        &deps(&repo),
        &request(&repo, "wt-a", repo.path(), None, &includes),
    )
    .expect("includes 成功路径应创建成功");
    assert!(outcome.created);
    let target = default_target(&repo, "wt-a");
    let copied = fs::read(target.join("deep").join("nested").join("asset.txt"))
        .expect("嵌套父目录应自动创建并拷入");
    assert_eq!(copied, b"payload-bytes");
    let overwritten = fs::read(target.join("README.md")).expect("同名文件应覆盖拷入");
    let source = fs::read(repo.path().join("README.md")).expect("主检出源文件");
    assert_eq!(overwritten, source);
    assert!(
        porcelain_text(&repo).contains(&porcelain_path_key(&target)),
        "成功创建后 porcelain 应登记目标"
    );
}
