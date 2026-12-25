#![cfg(test)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use forge_infra::ports::{CommandRunner, RunError, RunOutput, RunSpec, spawn_and_collect};
use forge_project::{ChangedFile, CommitReadError, FileStatus, read_commit};
use tempfile::TempDir;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const SKIP_MARKER: &str =
    "SKIP-MARKER: git-not-found — commit-reader integration case skipped, not exercised";
const COMMIT_CODE: &str = "ERR_COMMIT_HASH_NOT_FOUND";
const GIT_FAILED_CODE: &str = "ERR_COMMIT_GIT_FAILED";
const GIT_UNAVAILABLE_CODE: &str = "ERR_COMMIT_GIT_UNAVAILABLE";
const NOT_GIT_DIR_CODE: &str = "ERR_COMMIT_NOT_GIT_DIR";
const TIMEOUT_CODE: &str = "ERR_COMMIT_TIMEOUT";
const AMBIGUOUS_CODE: &str = "ERR_COMMIT_ROOT_AMBIGUOUS";
const HASH_INVALID_CODE: &str = "ERR_BUG_COMMIT_HASH_INVALID";

fn ensure_git() -> bool {
    let probe = Command::new("git").arg("--version").output();
    match probe {
        Ok(output) if output.status.success() => true,
        _ => {
            println!("{SKIP_MARKER}");
            false
        }
    }
}

struct Repo {
    scratch: TempDir,
    runner: TestRunner,
}

impl Repo {
    fn path(&self) -> PathBuf {
        self.scratch.path().join("repo")
    }

    fn ledgerless_root(&self) -> PathBuf {
        let plain = self.scratch.path().join("plain");
        std::fs::create_dir_all(&plain).expect("建非仓库目录");
        plain
    }

    fn git(&self, args: &[&str]) -> String {
        let output = self.git_command(args).output().expect("git 子进程应可启动");
        assert!(
            output.status.success(),
            "git {args:?} 失败：{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn git_stdin(&self, args: &[&str], input: &str) -> String {
        use std::io::Write as _;
        let mut child = self
            .git_command(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("git 子进程应可启动");
        child
            .stdin
            .as_mut()
            .expect("stdin")
            .write_all(input.as_bytes())
            .expect("写 stdin");
        let output = child.wait_with_output().expect("回收 git 子进程");
        assert!(
            output.status.success(),
            "git {args:?} 失败：{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn git_command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command.args(args).current_dir(self.path());
        command.env("GIT_CONFIG_GLOBAL", self.config_path());
        command.env("GIT_CONFIG_NOSYSTEM", "1");
        if let Some(ceiling) = self.scratch.path().parent() {
            command.env("GIT_CEILING_DIRECTORIES", ceiling);
        }
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }

    fn config_path(&self) -> PathBuf {
        self.scratch.path().join("config.gitconfig")
    }

    fn write(&self, relative: &str, content: &str) {
        std::fs::write(self.path().join(relative), content).expect("写文件");
    }

    fn write_bytes(&self, relative: &str, content: &[u8]) {
        std::fs::write(self.path().join(relative), content).expect("写字节文件");
    }

    fn commit_all(&self, message: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-m", message]);
        self.git(&["rev-parse", "HEAD"]).trim().to_owned()
    }

    fn worktree_add_detached(&self, name: &str, hash: &str) {
        self.git(&["worktree", "add", "--detach", name, hash]);
    }

    fn worktree_path(&self, name: &str) -> String {
        self.path().join(name).to_string_lossy().into_owned()
    }
}

fn init_repo() -> Repo {
    let scratch = tempfile::tempdir().expect("tempdir");
    let config = scratch.path().join("config.gitconfig");
    std::fs::write(&config, "").expect("空全局 gitconfig");
    let repo = Repo {
        runner: TestRunner::real(config),
        scratch,
    };
    std::fs::create_dir_all(repo.path()).expect("建仓库目录");
    repo.git(&[
        "-c",
        "init.defaultBranch=main",
        "-c",
        "core.autocrlf=false",
        "init",
    ]);
    repo.git(&["config", "user.name", "Forge Test"]);
    repo.git(&["config", "user.email", "forge-test@example.invalid"]);
    repo
}

#[derive(Clone, Copy)]
enum TrackedStatus {
    Added,
    Modified,
    Renamed,
}

fn changed_file(
    status: TrackedStatus,
    old_path: Option<&str>,
    path: &str,
    additions: u64,
    deletions: u64,
    binary: bool,
) -> ChangedFile {
    ChangedFile {
        status: match status {
            TrackedStatus::Added => FileStatus::Added,
            TrackedStatus::Modified => FileStatus::Modified,
            TrackedStatus::Renamed => FileStatus::Renamed,
        },
        old_path: old_path.map(str::to_owned),
        path: path.to_owned(),
        additions,
        deletions,
        binary,
    }
}

enum RunnerKind {
    Real { config: PathBuf },
    FailAll { message: String, timed_out: bool },
    Exit { code: i32, stderr: String },
}

#[derive(Clone)]
struct RecordedCall {
    args: Vec<String>,
    cwd: Option<PathBuf>,
}

struct TestRunner {
    kind: RunnerKind,
    records: Mutex<Vec<RecordedCall>>,
}

impl TestRunner {
    fn real(config: PathBuf) -> Self {
        Self {
            kind: RunnerKind::Real { config },
            records: Mutex::new(Vec::new()),
        }
    }

    fn fail_all(message: &str, timed_out: bool) -> Self {
        Self {
            kind: RunnerKind::FailAll {
                message: message.to_owned(),
                timed_out,
            },
            records: Mutex::new(Vec::new()),
        }
    }

    fn exit(code: i32, stderr: &str) -> Self {
        Self {
            kind: RunnerKind::Exit {
                code,
                stderr: stderr.to_owned(),
            },
            records: Mutex::new(Vec::new()),
        }
    }

    fn records(&self) -> Vec<RecordedCall> {
        self.records.lock().expect("记录锁").clone()
    }

    fn recorded_args(&self) -> Vec<Vec<String>> {
        self.records().into_iter().map(|call| call.args).collect()
    }
}

fn starts_with(args: &[String], prefix: &[&str]) -> bool {
    args.len() >= prefix.len() && args[..prefix.len()].iter().zip(prefix).all(|(a, p)| a == p)
}

impl CommandRunner for TestRunner {
    fn run(
        &self,
        _program: &str,
        _args: &[&str],
        _cwd: Option<&Path>,
    ) -> Result<RunOutput, RunError> {
        unreachable!("读面只走 run_spec");
    }

    fn run_spec(&self, spec: &RunSpec<'_>) -> Result<RunOutput, RunError> {
        self.records.lock().expect("记录锁").push(RecordedCall {
            args: spec.args.iter().map(|arg| (*arg).to_owned()).collect(),
            cwd: spec.cwd.map(Path::to_path_buf),
        });
        match &self.kind {
            RunnerKind::Real { config } => {
                let mut command = Command::new(spec.program);
                command.args(spec.args);
                if let Some(dir) = spec.cwd {
                    command.current_dir(dir);
                }
                command.env("GIT_CONFIG_GLOBAL", config);
                command.env("GIT_CONFIG_NOSYSTEM", "1");
                if let Some(ceiling) = spec.cwd.and_then(Path::parent) {
                    command.env("GIT_CEILING_DIRECTORIES", ceiling);
                }
                #[cfg(windows)]
                command.creation_flags(CREATE_NO_WINDOW);
                spawn_and_collect(command, spec.timeout)
            }
            RunnerKind::FailAll { message, timed_out } => Err(RunError {
                message: message.clone(),
                timed_out: *timed_out,
            }),
            RunnerKind::Exit { code, stderr } => Ok(RunOutput {
                stdout: String::new(),
                stderr: stderr.clone(),
                code: *code,
            }),
        }
    }
}

// ---- AC1 工作区根三级解析 ----

#[test]
fn resolve_prefers_ledger_worktree_column() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("a.txt", "one\n");
    let hash = repo.commit_all("first");
    let worktree = repo.worktree_path("wt1");
    repo.worktree_add_detached("wt1", &hash);
    repo.runner.records.lock().expect("记录锁").clear();

    let detail = read_commit(&repo.runner, &repo.path(), Some(worktree.as_str()), &hash)
        .expect("台账 worktree 命中");

    assert_eq!(detail.hash, hash);
    let calls = repo.runner.records();
    assert!(
        !calls
            .iter()
            .any(|call| starts_with(&call.args, &["worktree", "list"])),
        "台账命中后不得再查 worktree list"
    );
    assert!(
        calls
            .iter()
            .all(|call| call.cwd.as_deref() == Some(Path::new(&worktree))),
        "命中台账 worktree 后所有 git 调用都以其为 cwd"
    );
}

#[test]
fn resolve_falls_back_to_worktree_list_hit() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("a.txt", "one\n");
    let hash = repo.commit_all("first");
    repo.worktree_add_detached("wt1", &hash);
    repo.write("b.txt", "two\n");
    let _newer = repo.commit_all("second");
    let stale = repo.ledgerless_root().to_string_lossy().into_owned();

    let detail = read_commit(&repo.runner, &repo.path(), Some(stale.as_str()), &hash)
        .expect("worktree list 应命中链接 worktree");

    assert_eq!(detail.hash, hash);
    let calls = repo.runner.recorded_args();
    assert!(
        calls
            .first()
            .is_some_and(|args| starts_with(args, &["cat-file", "-t"])),
        "L1 先探针台账 worktree"
    );
    assert!(
        calls
            .iter()
            .any(|args| starts_with(args, &["worktree", "list"])),
        "台账未命中应走 worktree list"
    );
}

#[test]
fn resolve_falls_back_to_project_root() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("a.txt", "one\n");
    let hash = repo.commit_all("first");
    repo.write("b.txt", "two\n");
    let _newer = repo.commit_all("second");

    let detail =
        read_commit(&repo.runner, &repo.path(), None, &hash).expect("项目根应命中历史提交");

    assert_eq!(detail.hash, hash);
    let repo_root = repo.path();
    assert!(
        repo.runner
            .records()
            .iter()
            .filter(|call| starts_with(&call.args, &["cat-file", "-t"]))
            .all(|call| call.cwd.as_deref() == Some(repo_root.as_path())),
        "L3 fallback 的 cat-file 以项目根为 cwd"
    );
}

#[test]
fn resolve_ambiguous_returns_typed_error() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("a.txt", "one\n");
    let hash = repo.commit_all("first");
    repo.worktree_add_detached("wt1", &hash);
    repo.worktree_add_detached("wt2", &hash);
    repo.write("b.txt", "two\n");
    let _newer = repo.commit_all("second");

    let error =
        read_commit(&repo.runner, &repo.path(), None, &hash).expect_err("双候选应返回歧义错误");

    assert_eq!(error.code(), AMBIGUOUS_CODE);
    let CommitReadError::AmbiguousRoot { candidates } = error else {
        panic!("应为 AmbiguousRoot 变体：{error:?}");
    };
    assert_eq!(candidates.len(), 2);
    assert!(candidates.iter().any(|c| c.ends_with("wt1")));
    assert!(candidates.iter().any(|c| c.ends_with("wt2")));
}

// ---- AC2 元信息与变更清单 ----

#[test]
fn commit_meta_returns_title_author_time() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("a.txt", "one\ntwo\n");
    let _first = repo.commit_all("first: add a");
    repo.write("a.txt", "one\nthree\nfour\n");
    repo.write("b.txt", "b1\nb2\n");
    let hash = repo.commit_all("second: rewrite a and add b");

    let detail = read_commit(&repo.runner, &repo.path(), None, &hash).expect("读取成功");

    assert_eq!(detail.hash, hash);
    assert_eq!(detail.title, "second: rewrite a and add b");
    assert_eq!(detail.author, "Forge Test");
    assert!(
        detail.time.contains('T') && (detail.time.contains('+') || detail.time.contains('Z')),
        "time 应为 ISO-8601：{}",
        detail.time
    );
}

#[test]
fn file_list_items_carry_path_status_adds_deletes() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("a.txt", "one\ntwo\n");
    let _first = repo.commit_all("first");
    repo.write("a.txt", "one\nthree\nfour\n");
    repo.write("b.txt", "b1\nb2\n");
    let hash = repo.commit_all("second");

    let detail = read_commit(&repo.runner, &repo.path(), None, &hash).expect("读取成功");

    assert_eq!(
        detail.files,
        vec![
            changed_file(TrackedStatus::Modified, None, "a.txt", 2, 1, false),
            changed_file(TrackedStatus::Added, None, "b.txt", 2, 0, false),
        ]
    );
}

#[test]
fn file_list_rename_is_old_new_pair() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("old.txt", "content\n");
    let _first = repo.commit_all("first");
    repo.git(&["mv", "old.txt", "new.txt"]);
    let hash = repo.commit_all("rename");

    let detail = read_commit(&repo.runner, &repo.path(), None, &hash).expect("读取成功");

    assert_eq!(
        detail.files,
        vec![changed_file(
            TrackedStatus::Renamed,
            Some("old.txt"),
            "new.txt",
            0,
            0,
            false
        )]
    );
}

#[test]
fn file_list_merge_uses_first_parent() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("a.txt", "main\n");
    let _first = repo.commit_all("main base");
    repo.git(&["checkout", "-b", "b1"]);
    repo.write("b1.txt", "branch\n");
    let _branch = repo.commit_all("b1 adds file");
    repo.git(&["checkout", "main"]);
    repo.git(&["merge", "--no-ff", "b1", "-m", "merge b1"]);
    let hash = repo.git(&["rev-parse", "HEAD"]).trim().to_owned();

    let detail = read_commit(&repo.runner, &repo.path(), None, &hash).expect("读取成功");

    assert_eq!(
        detail.files,
        vec![changed_file(
            TrackedStatus::Added,
            None,
            "b1.txt",
            1,
            0,
            false
        )],
        "merge 清单应是对第一父的 diff"
    );
    assert!(
        !detail.patch.contains("@@@"),
        "merge patch 不得是 combined diff"
    );
}

#[test]
fn file_list_root_commit_root_semantics() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("x.txt", "x\n");
    repo.write("y.txt", "y\n");
    let hash = repo.commit_all("root");

    let detail = read_commit(&repo.runner, &repo.path(), None, &hash).expect("读取成功");

    assert_eq!(
        detail.files,
        vec![
            changed_file(TrackedStatus::Added, None, "x.txt", 1, 0, false),
            changed_file(TrackedStatus::Added, None, "y.txt", 1, 0, false),
        ]
    );
}

#[test]
fn file_list_sorted_by_path_bytes() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("a.txt", "a\n");
    repo.write("B.txt", "B\n");
    repo.write("_z.txt", "z\n");
    let hash = repo.commit_all("byte order");

    let detail = read_commit(&repo.runner, &repo.path(), None, &hash).expect("读取成功");

    let paths: Vec<&str> = detail.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["B.txt", "_z.txt", "a.txt"]);
}

// ---- AC3 整提交 patch ----

#[test]
fn patch_returns_unified_text_all_files() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("a.txt", "one\ntwo\n");
    let _first = repo.commit_all("first");
    repo.write("a.txt", "one\nthree\nfour\n");
    repo.write("b.txt", "b1\nb2\n");
    let hash = repo.commit_all("second");

    let detail = read_commit(&repo.runner, &repo.path(), None, &hash).expect("读取成功");

    assert!(detail.patch.contains("diff --git a/a.txt b/a.txt"));
    assert!(detail.patch.contains("+++ b/b.txt"));
    assert!(detail.patch.contains("+three"));
    assert!(detail.patch.contains("@@"));
}

#[test]
fn patch_binary_keeps_differ_line_only() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write_bytes("bin.dat", &[0x00, 0xFF, 0x01, 0xFE, 0x00, 0x7F]);
    repo.write("t.txt", "text\n");
    let hash = repo.commit_all("binary and text");

    let detail = read_commit(&repo.runner, &repo.path(), None, &hash).expect("读取成功");

    let binary_section = detail
        .patch
        .split("diff --git ")
        .find(|section| section.contains("bin.dat"))
        .expect("patch 应含 bin.dat 段");
    let binary_line = binary_section
        .lines()
        .find(|line| line.starts_with("Binary files "))
        .expect("二进制文件应只保留 Binary files differ 行");
    assert!(binary_line.ends_with("differ"));
    assert!(
        !binary_section.lines().any(|line| line.starts_with("@@")),
        "二进制文件不得有 hunk 内容"
    );
    assert!(!detail.patch.contains('\u{FFFD}'), "不得出现二进制内容");
}

#[test]
fn patch_truncates_with_marker_parseable() {
    use gpui_kit::component::diff::{DiffFile, DiffParseOptions};

    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("big.txt", "old\n");
    let _first = repo.commit_all("first");
    let big = format!("{}\n", "x".repeat(60)).repeat(25_000);
    repo.write("big.txt", &big);
    let hash = repo.commit_all("oversize");

    let detail = read_commit(&repo.runner, &repo.path(), None, &hash).expect("读取成功");

    assert!(detail.patch.len() <= forge_project::commit_detail::PATCH_MAX_BYTES);
    assert!(
        detail.patch.ends_with("…（patch 已截断）\n"),
        "patch 应以截断标记行收尾"
    );
    let parsed = DiffFile::parse_with(&detail.patch, DiffParseOptions::new().truncated_hunks(true))
        .expect("截断 patch 在 truncated_hunks(true) 下可解析");
    assert!(parsed.iter().any(DiffFile::is_truncated));
    assert!(
        parsed.iter().any(|file| file
            .source_lines()
            .any(|(_, text)| text.contains("…（patch 已截断）"))),
        "截断标记文本必须出现在解析输出的行里"
    );
    let strict_failed = DiffFile::parse(&detail.patch).is_err();
    assert!(strict_failed, "严格 parse 对截断 patch 必须失败");
}

// ---- AC4 非 UTF-8 ----

#[test]
fn non_utf8_path_lossy_no_panic() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("seed.txt", "seed\n");
    let blob = repo
        .git(&["hash-object", "-w", "seed.txt"])
        .trim()
        .to_owned();
    let tree = repo
        .git_stdin(
            &["mktree"],
            &format!("100644 blob {blob}\t\"bad\\377name.txt\"\n"),
        )
        .trim()
        .to_owned();
    let hash = repo
        .git(&["commit-tree", &tree, "-m", "non-utf8 path"])
        .trim()
        .to_owned();

    let detail = read_commit(&repo.runner, &repo.path(), None, &hash)
        .expect("非 UTF-8 路径不得 panic 且应成功返回");

    assert_eq!(detail.files.len(), 1);
    assert!(
        detail.files[0].path.contains('\u{FFFD}'),
        "路径应为 lossy 呈现：{:?}",
        detail.files[0].path
    );
}

// ---- AC5 六类错误码 ----

#[test]
fn err_hash_not_found() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("a.txt", "a\n");
    let _first = repo.commit_all("first");
    let missing = "f".repeat(40);

    let error =
        read_commit(&repo.runner, &repo.path(), None, &missing).expect_err("不存在的哈希应报错");

    assert_eq!(error.code(), COMMIT_CODE);
    assert!(matches!(error, CommitReadError::HashNotFound { .. }));
}

#[test]
fn err_not_git_dir() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("a.txt", "a\n");
    let _first = repo.commit_all("first");
    let plain = repo.ledgerless_root();

    let error =
        read_commit(&repo.runner, &plain, None, &"a".repeat(40)).expect_err("非 git 目录应报错");

    assert_eq!(error.code(), NOT_GIT_DIR_CODE);
    let CommitReadError::NotGitDir { path } = error else {
        panic!("应为 NotGitDir 变体：{error:?}");
    };
    assert!(path.ends_with("plain"));
}

#[test]
fn err_git_unavailable() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("a.txt", "a\n");
    let hash = repo.commit_all("first");
    let runner = TestRunner::fail_all("git 不存在", false);

    let error = read_commit(&runner, &repo.path(), None, &hash).expect_err("git 不可用应报错");

    assert_eq!(error.code(), GIT_UNAVAILABLE_CODE);
}

#[test]
fn err_nonzero_exit_carries_stderr() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("a.txt", "a\n");
    let hash = repo.commit_all("first");
    let runner = TestRunner::exit(1, "fatal: bad object abc");

    let error = read_commit(&runner, &repo.path(), None, &hash).expect_err("非零退出应报错");

    assert_eq!(error.code(), GIT_FAILED_CODE);
    let CommitReadError::GitFailed { stderr } = error else {
        panic!("应为 GitFailed 变体");
    };
    assert!(stderr.contains("fatal: bad object abc"));
}

#[test]
fn err_timeout() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("a.txt", "a\n");
    let hash = repo.commit_all("first");
    let runner = TestRunner::fail_all("超时", true);

    let error = read_commit(&runner, &repo.path(), None, &hash).expect_err("超时应报错");

    assert_eq!(error.code(), TIMEOUT_CODE);
    assert!(matches!(error, CommitReadError::Timeout));
}

#[test]
fn err_ambiguous_candidates() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("a.txt", "a\n");
    let hash = repo.commit_all("first");
    repo.worktree_add_detached("wt1", &hash);
    repo.worktree_add_detached("wt2", &hash);
    repo.write("b.txt", "b\n");
    let _newer = repo.commit_all("second");

    let error =
        read_commit(&repo.runner, &repo.path(), None, &hash).expect_err("双 worktree 歧义应报错");

    assert_eq!(error.code(), AMBIGUOUS_CODE);
}

// ---- AC6 哈希归一化与 fail-closed ----

#[test]
fn invalid_hash_rejected_fail_closed() {
    let repo = init_repo();
    let runner = TestRunner::fail_all("不应有任何调用", false);
    let invalid = ["abc".to_owned(), "g".repeat(40), "   ".to_owned()];

    for input in &invalid {
        let error = read_commit(&runner, &repo.path(), None, input)
            .expect_err("非法哈希应 fail-closed 拒收");
        assert_eq!(error.code(), HASH_INVALID_CODE);
        assert!(matches!(error, CommitReadError::HashInvalid(_)));
    }

    assert_eq!(runner.recorded_args().len(), 0);
}

#[test]
fn uppercase_hash_normalized_and_resolved() {
    if !ensure_git() {
        return;
    }
    let repo = init_repo();
    repo.write("a.txt", "a\n");
    let hash = repo.commit_all("first");
    repo.write("b.txt", "b\n");
    let _newer = repo.commit_all("second");
    let padded_upper = format!(" {} ", hash.to_ascii_uppercase());

    let detail = read_commit(&repo.runner, &repo.path(), None, padded_upper.as_str())
        .expect("大写与空白哈希应归一化后命中");

    assert_eq!(detail.hash, hash);
    let calls = repo.runner.recorded_args();
    assert!(
        calls
            .iter()
            .any(|args| args.as_slice() == ["cat-file", "-t", hash.as_str()]),
        "归一化后的小写哈希应进入 git 调用"
    );
}
