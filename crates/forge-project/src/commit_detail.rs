//! 提交读面：`read_commit` 同步读取提交元信息、变更文件清单与整提交 patch。
//!
//! 错误分类全部走枚举 match；唯一一处按外部输出字符串分类的例外是 git 的
//! stderr 含 `not a git repository`（git 自身的错误归类协议）→ `NotGitDir`。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use forge_infra::ports::{CommandRunner, RunError, RunOutput, RunSpec};

use crate::git::{parse_worktree_porcelain, validate_commit_hash};

pub const GIT_TIMEOUT: Duration = Duration::from_secs(10);
pub const PATCH_MAX_BYTES: usize = 1024 * 1024;

const TRUNCATION_MARKER: &str = "…（patch 已截断）";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub status: FileStatus,
    pub old_path: Option<String>,
    pub path: String,
    pub additions: u64,
    pub deletions: u64,
    pub binary: bool,
}

#[must_use]
pub fn cat_file_args(hash: &str) -> Vec<String> {
    vec!["cat-file".into(), "-t".into(), hash.into()]
}

#[must_use]
pub fn worktree_list_args() -> Vec<String> {
    vec!["worktree".into(), "list".into(), "--porcelain".into()]
}

#[must_use]
pub fn commit_meta_args(hash: &str) -> Vec<String> {
    vec![
        "show".into(),
        "-s".into(),
        "--format=%s%x1f%an%x1f%aI%x1f%B".into(),
        hash.into(),
    ]
}

#[must_use]
pub fn commit_summaries_args(hashes: &[String]) -> Vec<String> {
    let mut args = vec![
        "show".to_owned(),
        "-s".to_owned(),
        "--no-patch".to_owned(),
        "--format=%H%x1f%an%x1f%aI%x1f%s%x1f%b%x1e".to_owned(),
    ];
    args.extend(hashes.iter().cloned());
    args
}

#[must_use]
pub fn parent_ids_args(hash: &str) -> Vec<String> {
    vec![
        "rev-list".into(),
        "--parents".into(),
        "-n".into(),
        "1".into(),
        hash.into(),
    ]
}

#[must_use]
pub fn numstat_args(hash: &str, parent_count: usize) -> Vec<String> {
    let mut args = vec![
        "diff".to_owned(),
        "--numstat".to_owned(),
        "--find-renames".to_owned(),
        "-z".to_owned(),
    ];
    if parent_count == 0 {
        args.push("--root".to_owned());
    } else {
        args.push(format!("{hash}^"));
    }
    args.push(hash.to_owned());
    args
}

// `git diff --root <hash>`（单提交形态）对比的是工作区，根提交清单恒空；
// `git show --numstat` 的单提交形态才真正对空树出 diff，根提交必须走这里。
#[must_use]
pub fn root_numstat_args(hash: &str) -> Vec<String> {
    vec![
        "show".into(),
        "--numstat".into(),
        "--format=".into(),
        "--find-renames".into(),
        "--root".into(),
        "-z".into(),
        hash.into(),
    ]
}

#[must_use]
pub fn patch_args(hash: &str) -> Vec<String> {
    vec![
        "show".into(),
        "--patch".into(),
        "--format=".into(),
        "--find-renames".into(),
        "--diff-merges=first-parent".into(),
        "--root".into(),
        hash.into(),
    ]
}

// Root cause: 截断标记曾作为裸文本行落在末 hunk 之外，Diff 解析器在 hunk
// 声明行数耗尽或遇到非 diff 行即停止，标记永远进不了正文。现改为在末 hunk
// 声明行数之内追加一行合法 diff 行承载标记，并保证末 hunk 保持「未满」，
// 以维持 truncated_hunks(true) 截断语义与严格 parse 必败的双向契约。
//
// 契约注记：截断后 patch 末尾多一行「+/-…（patch 已截断）」标记行，不再
// 与 git 原始截断输出逐字节一致；1 MiB 上限与行/hunk 边界截断行为不变。
#[must_use]
pub fn truncate_patch(patch: String) -> String {
    if patch.len() <= PATCH_MAX_BYTES {
        return patch;
    }
    let bytes = patch.as_bytes();
    let marker_line_budget = TRUNCATION_MARKER.len() + 2;
    let body_budget = PATCH_MAX_BYTES - marker_line_budget;
    let mut end = bytes[..body_budget]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1);
    if let Some(start) = last_line_start(&patch[..end])
        && patch[start..end].starts_with("--- ")
    {
        end = start;
    }
    let body = &patch[..end];
    let Some((header_start, header_end)) = last_hunk_header_span(body) else {
        return truncate_without_hunk(body);
    };
    let (old_declared, new_declared) = hunk_declared_counts(&body[header_start..header_end]);
    let body_text = &body[header_end..];
    let (mut old_used, mut new_used, mut len) = hunk_body_usage(body_text, body_text.len());
    let (tag, len) = loop {
        if new_used < new_declared && (old_used < old_declared || new_used + 1 < new_declared) {
            break ('+', len);
        }
        if new_used == new_declared && old_used + 1 < old_declared {
            break ('-', len);
        }
        if len == 0 {
            break ('+', len);
        }
        len = prev_line_start(body_text, len);
        (old_used, new_used, _) = hunk_body_usage(body_text, len);
    };
    format!("{}{tag}{TRUNCATION_MARKER}\n", &patch[..header_end + len])
}

// 超限落在首个文件头内、无任何 hunk 幸存的极端形态：收掉半截头部，
// 以合成 hunk 承载标记，保证标记仍在 hunk 内且解析输出可见。
fn truncate_without_hunk(body: &str) -> String {
    let kept = body.split_inclusive('\n').fold(0usize, |end, line| {
        if line.starts_with("+++ ") {
            end + line.len()
        } else {
            end
        }
    });
    if kept == 0 {
        return format!(
            "diff --git a/patch-truncated b/patch-truncated\n\
             --- a/patch-truncated\n\
             +++ b/patch-truncated\n\
             @@ -1,1 +1,2 @@\n+{TRUNCATION_MARKER}\n"
        );
    }
    format!("{}@@ -1,1 +1,2 @@\n+{TRUNCATION_MARKER}\n", &body[..kept])
}

fn last_hunk_header_span(text: &str) -> Option<(usize, usize)> {
    let mut found = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line.starts_with("@@ ") && line.contains(" @@") {
            found = Some((offset, offset + line.len()));
        }
        offset += line.len();
    }
    found
}

fn hunk_declared_counts(header: &str) -> (usize, usize) {
    let ranges = header
        .strip_prefix("@@ ")
        .and_then(|rest| rest.split_once(" @@"))
        .map_or("", |(ranges, _)| ranges);
    let mut fields = ranges.split_whitespace();
    let count = |field: &str| {
        field
            .split_once(',')
            .map_or(field, |(_, count)| count)
            .parse()
            .unwrap_or(0)
    };
    let old = fields.next().unwrap_or("");
    let new = fields.next().unwrap_or("");
    (count(old), count(new))
}

fn hunk_body_usage(body: &str, upto: usize) -> (usize, usize, usize) {
    let (mut old_used, mut new_used) = (0usize, 0usize);
    let mut len = 0usize;
    for line in body[..upto].split_inclusive('\n') {
        match line.as_bytes().first().copied() {
            Some(b'\\') => {}
            Some(b' ' | b'\n') | None => (old_used, new_used) = (old_used + 1, new_used + 1),
            Some(b'-') => old_used += 1,
            Some(b'+') => new_used += 1,
            _ => break,
        }
        len += line.len();
    }
    (old_used, new_used, len)
}

fn prev_line_start(text: &str, len: usize) -> usize {
    text[..len.saturating_sub(1)]
        .rfind('\n')
        .map_or(0, |i| i + 1)
}

fn last_line_start(text: &str) -> Option<usize> {
    let without_final_newline = &text[..text.len().saturating_sub(1)];
    match without_final_newline.rfind('\n') {
        Some(i) => Some(i + 1),
        None => (!text.is_empty()).then_some(0),
    }
}

#[must_use]
pub fn parse_commit_meta(stdout: &str) -> (String, String, String, String) {
    let mut fields = stdout.splitn(4, '\x1f');
    let title = fields.next().unwrap_or_default().to_owned();
    let author = fields.next().unwrap_or_default().to_owned();
    let time = fields.next().unwrap_or_default().to_owned();
    let message = fields
        .next()
        .unwrap_or_default()
        .trim_end_matches(&['\n', '\r'][..])
        .to_owned();
    (title, author, time, message)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitSummary {
    pub hash: String,
    pub author: String,
    pub time: String,
    pub subject: String,
    pub body: String,
}

#[must_use]
pub fn parse_commit_summaries(stdout: &str) -> Vec<CommitSummary> {
    stdout
        .split('\x1e')
        .filter_map(|record| {
            let record = record.trim_start_matches(&['\n', '\r'][..]);
            if record.is_empty() {
                return None;
            }
            let mut fields = record.splitn(5, '\x1f');
            let hash = fields.next()?.trim().to_owned();
            if hash.is_empty() {
                return None;
            }
            let author = fields.next().unwrap_or_default().to_owned();
            let time = fields.next().unwrap_or_default().to_owned();
            let subject = fields.next().unwrap_or_default().to_owned();
            let body = fields
                .next()
                .unwrap_or_default()
                .trim_end_matches(&['\n', '\r'][..])
                .to_owned();
            Some(CommitSummary {
                hash,
                author,
                time,
                subject,
                body,
            })
        })
        .collect()
}

#[must_use]
pub fn parse_parent_count(stdout: &str) -> usize {
    stdout
        .lines()
        .next()
        .map_or(0, |line| line.split_whitespace().count().saturating_sub(1))
}

#[must_use]
pub fn parse_numstat_z(stdout: &str) -> Vec<ChangedFile> {
    let mut files = Vec::new();
    let mut segments = stdout.split('\0');
    while let Some(header) = segments.next() {
        let Some((additions, deletions, binary, name)) = split_header(header) else {
            continue;
        };
        // git -z numstat 的 rename 条目为 `ins\tdel\t\0old\0new\0`（空名段后先旧路径再新路径）
        let (path, old_path) = if name.is_empty() {
            let old = segments.next().unwrap_or_default();
            let new = segments.next().unwrap_or_default();
            (new.to_owned(), Some(old.to_owned()))
        } else {
            (name.to_owned(), None)
        };
        files.push(ChangedFile {
            status: derive_status(old_path.as_deref(), additions, deletions),
            old_path,
            path,
            additions,
            deletions,
            binary,
        });
    }
    files.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
    files
}

fn split_header(header: &str) -> Option<(u64, u64, bool, &str)> {
    let mut fields = header.split('\t');
    let ins = fields.next()?;
    let del = fields.next()?;
    let binary = ins == "-" || del == "-";
    let additions = if binary { 0 } else { ins.parse().ok()? };
    let deletions = if binary { 0 } else { del.parse().ok()? };
    Some((
        additions,
        deletions,
        binary,
        fields.next().unwrap_or_default(),
    ))
}

fn derive_status(old_path: Option<&str>, additions: u64, deletions: u64) -> FileStatus {
    if old_path.is_some() {
        FileStatus::Renamed
    } else if additions == 0 && deletions > 0 {
        FileStatus::Deleted
    } else if deletions == 0 && additions > 0 {
        FileStatus::Added
    } else {
        FileStatus::Modified
    }
}

pub fn run_git(
    runner: &dyn CommandRunner,
    root: &Path,
    args: &[String],
) -> Result<RunOutput, RunError> {
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    runner.run_spec(&RunSpec {
        program: "git",
        args: &arg_refs,
        cwd: Some(root),
        timeout: Some(GIT_TIMEOUT),
        env_overrides: &[("LC_ALL", Some("C"))],
    })
}

const NOT_A_GIT_REPO_MARKER: &str = "not a git repository";

#[derive(Debug, Clone)]
pub struct CommitDetail {
    pub hash: String,
    pub title: String,
    pub message: String,
    pub author: String,
    pub time: String,
    pub files: Vec<ChangedFile>,
    pub patch: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitReadError {
    HashInvalid(String),
    HashNotFound { hash: String },
    NotGitDir { path: String },
    GitUnavailable { message: String },
    GitFailed { stderr: String },
    Timeout,
    AmbiguousRoot { candidates: Vec<String> },
}

impl CommitReadError {
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::HashInvalid(_) => "ERR_BUG_COMMIT_HASH_INVALID",
            Self::HashNotFound { .. } => "ERR_COMMIT_HASH_NOT_FOUND",
            Self::NotGitDir { .. } => "ERR_COMMIT_NOT_GIT_DIR",
            Self::GitUnavailable { .. } => "ERR_COMMIT_GIT_UNAVAILABLE",
            Self::GitFailed { .. } => "ERR_COMMIT_GIT_FAILED",
            Self::Timeout => "ERR_COMMIT_TIMEOUT",
            Self::AmbiguousRoot { .. } => "ERR_COMMIT_ROOT_AMBIGUOUS",
        }
    }
}

pub fn read_commit(
    runner: &dyn CommandRunner,
    project_root: &Path,
    ledger_worktree: Option<&str>,
    hash: &str,
) -> Result<CommitDetail, CommitReadError> {
    let normalized = hash.trim().to_ascii_lowercase();
    validate_commit_hash(&normalized)
        .map_err(|_| CommitReadError::HashInvalid(normalized.clone()))?;

    let root = resolve_root(runner, project_root, ledger_worktree, &normalized)?;

    let (title, author, time, message) = commit_meta(runner, &root, &normalized)?;
    let parent_count = parent_count(runner, &root, &normalized)?;
    let numstat_args = if parent_count == 0 {
        root_numstat_args(&normalized)
    } else {
        numstat_args(&normalized, parent_count)
    };
    let files = parse_numstat_z(&ensure_ok(runner, &root, &numstat_args)?.stdout);
    let patch = truncate_patch(ensure_ok(runner, &root, &patch_args(&normalized))?.stdout);

    Ok(CommitDetail {
        hash: normalized,
        title,
        message,
        author,
        time,
        files,
        patch,
    })
}

pub fn read_commit_summaries(
    runner: &dyn CommandRunner,
    project_root: &Path,
    ledger_worktree: Option<&str>,
    hashes: &[String],
) -> Result<Vec<CommitSummary>, CommitReadError> {
    let mut seen = HashSet::new();
    let mut normalized = Vec::new();
    for raw in hashes {
        let hash = raw.trim().to_ascii_lowercase();
        if hash.is_empty() {
            continue;
        }
        if !(4..=40).contains(&hash.len()) || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(CommitReadError::HashInvalid(hash));
        }
        if seen.insert(hash.clone()) {
            normalized.push(hash);
        }
    }
    if normalized.is_empty() {
        return Ok(Vec::new());
    }

    let root = if project_root.as_os_str().is_empty() {
        match ledger_worktree.map(str::trim).filter(|w| !w.is_empty()) {
            Some(wt) => Path::new(wt),
            None => {
                return Err(CommitReadError::NotGitDir {
                    path: String::new(),
                });
            }
        }
    } else {
        project_root
    };

    let output = ensure_ok(runner, root, &commit_summaries_args(&normalized))?;
    Ok(parse_commit_summaries(&output.stdout))
}

fn resolve_root(
    runner: &dyn CommandRunner,
    project_root: &Path,
    ledger_worktree: Option<&str>,
    hash: &str,
) -> Result<PathBuf, CommitReadError> {
    if let Some(worktree) = ledger_worktree.map(str::trim).filter(|w| !w.is_empty())
        && probe_commit(runner, Path::new(worktree), hash)?
    {
        return Ok(PathBuf::from(worktree));
    }

    let entries =
        parse_worktree_porcelain(&ensure_ok(runner, project_root, &worktree_list_args())?.stdout);
    let candidates: Vec<String> = entries
        .into_iter()
        .filter(|entry| entry.head.eq_ignore_ascii_case(hash))
        .map(|entry| entry.path)
        .collect();
    match candidates.as_slice() {
        [only] => return Ok(PathBuf::from(only)),
        [_, ..] => return Err(CommitReadError::AmbiguousRoot { candidates }),
        [] => {}
    }

    if probe_commit(runner, project_root, hash)? {
        Ok(project_root.to_path_buf())
    } else {
        Err(CommitReadError::HashNotFound {
            hash: hash.to_owned(),
        })
    }
}

fn probe_commit(
    runner: &dyn CommandRunner,
    root: &Path,
    hash: &str,
) -> Result<bool, CommitReadError> {
    match run_git(runner, root, &cat_file_args(hash)) {
        Ok(output) => Ok(output.code == 0 && output.stdout.trim() == "commit"),
        Err(err) if err.timed_out => Err(CommitReadError::Timeout),
        Err(err) => Err(CommitReadError::GitUnavailable {
            message: err.message,
        }),
    }
}

fn ensure_ok(
    runner: &dyn CommandRunner,
    root: &Path,
    args: &[String],
) -> Result<RunOutput, CommitReadError> {
    let output = run_git(runner, root, args).map_err(classify_run_error)?;
    if output.code == 0 {
        return Ok(output);
    }
    if output.stderr.contains(NOT_A_GIT_REPO_MARKER) {
        return Err(CommitReadError::NotGitDir {
            path: root.to_string_lossy().into_owned(),
        });
    }
    Err(CommitReadError::GitFailed {
        stderr: output.stderr.trim().to_owned(),
    })
}

fn classify_run_error(err: RunError) -> CommitReadError {
    if err.timed_out {
        CommitReadError::Timeout
    } else {
        CommitReadError::GitUnavailable {
            message: err.message,
        }
    }
}

fn commit_meta(
    runner: &dyn CommandRunner,
    root: &Path,
    hash: &str,
) -> Result<(String, String, String, String), CommitReadError> {
    let output = ensure_ok(runner, root, &commit_meta_args(hash))?;
    Ok(parse_commit_meta(&output.stdout))
}

fn parent_count(
    runner: &dyn CommandRunner,
    root: &Path,
    hash: &str,
) -> Result<usize, CommitReadError> {
    let output = ensure_ok(runner, root, &parent_ids_args(hash))?;
    Ok(parse_parent_count(&output.stdout))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";
    const ROOT: &str = "Z:\\workspaces\\demo";

    #[test]
    fn cat_file_args_exact() {
        assert_eq!(cat_file_args(HASH), ["cat-file", "-t", HASH]);
    }

    #[test]
    fn worktree_list_args_exact() {
        assert_eq!(worktree_list_args(), ["worktree", "list", "--porcelain"]);
    }

    #[test]
    fn commit_meta_args_exact() {
        assert_eq!(
            commit_meta_args(HASH),
            ["show", "-s", "--format=%s%x1f%an%x1f%aI%x1f%B", HASH]
        );
    }

    #[test]
    fn commit_summaries_args_exact() {
        let hashes = vec![HASH.to_owned(), "abcdef1".to_owned()];
        assert_eq!(
            commit_summaries_args(&hashes),
            [
                "show",
                "-s",
                "--no-patch",
                "--format=%H%x1f%an%x1f%aI%x1f%s%x1f%b%x1e",
                HASH,
                "abcdef1",
            ]
        );
    }

    #[test]
    fn parent_ids_args_exact() {
        assert_eq!(
            parent_ids_args(HASH),
            ["rev-list", "--parents", "-n", "1", HASH]
        );
    }

    #[test]
    fn numstat_args_normal() {
        assert_eq!(
            numstat_args(HASH, 1),
            vec![
                "diff",
                "--numstat",
                "--find-renames",
                "-z",
                &format!("{HASH}^"),
                HASH
            ]
        );
    }

    #[test]
    fn numstat_args_root_commit() {
        assert_eq!(
            numstat_args(HASH, 0),
            ["diff", "--numstat", "--find-renames", "-z", "--root", HASH]
        );
    }

    #[test]
    fn root_numstat_args_exact() {
        assert_eq!(
            root_numstat_args(HASH),
            [
                "show",
                "--numstat",
                "--format=",
                "--find-renames",
                "--root",
                "-z",
                HASH
            ]
        );
    }

    #[test]
    fn numstat_args_merge() {
        let args = numstat_args(HASH, 2);
        assert_eq!(
            args,
            vec![
                "diff",
                "--numstat",
                "--find-renames",
                "-z",
                &format!("{HASH}^"),
                HASH
            ]
        );
        assert!(!args.iter().any(|a| a == "-m" || a == "--first-parent"));
    }

    #[test]
    fn patch_args_exact() {
        assert_eq!(
            patch_args(HASH),
            [
                "show",
                "--patch",
                "--format=",
                "--find-renames",
                "--diff-merges=first-parent",
                "--root",
                HASH,
            ]
        );
    }

    #[test]
    fn patch_args_no_binary_flag() {
        let args = patch_args(HASH);
        assert!(!args.iter().any(|a| a == "--binary" || a == "--text"));
    }

    #[test]
    fn root_never_in_args() {
        let all = [
            cat_file_args(HASH),
            worktree_list_args(),
            commit_meta_args(HASH),
            parent_ids_args(HASH),
            numstat_args(HASH, 0),
            numstat_args(HASH, 1),
            numstat_args(HASH, 2),
            patch_args(HASH),
        ];
        for args in all {
            assert!(!args.iter().any(|arg| arg.contains(ROOT)));
        }
    }

    #[test]
    fn truncate_patch_within_limit() {
        let patch = "line\n".repeat(100);
        assert_eq!(truncate_patch(patch.clone()), patch);
    }

    #[test]
    fn truncate_patch_cut_at_line_boundary() {
        let patch = format!(
            "{}{}",
            "abcdefghij\n".repeat(95_324),
            "--- a.txt\n+++ b.txt\n@@ -1 +1 @@\n+x\n"
        );
        let truncated = truncate_patch(patch);
        assert!(truncated.len() <= PATCH_MAX_BYTES);
        assert!(truncated.ends_with(&format!("{TRUNCATION_MARKER}\n")));
        let body = &truncated[..truncated.len() - (TRUNCATION_MARKER.len() + 2)];
        assert!(body.ends_with('\n'), "不切半行");
        assert!(!last_line(body).starts_with("--- "));
    }

    fn build_oversized_patch(tail: &str) -> String {
        use std::fmt::Write as _;
        let mut patch =
            String::from("diff --git a/big.txt b/big.txt\n--- a/big.txt\n+++ b/big.txt\n");
        let mut old_start = 1usize;
        let mut new_start = 1usize;
        while patch.len() + tail.len() <= PATCH_MAX_BYTES {
            let _ = write!(
                patch,
                "@@ -{old_start},2 +{new_start},3 @@\n ctx\n-del\n+add\n+add2\n"
            );
            old_start += 2;
            new_start += 3;
        }
        patch.push_str(tail);
        patch
    }

    fn assert_truncation_marker_lands_inside_last_hunk(truncated: &str) {
        assert!(truncated.len() <= PATCH_MAX_BYTES);
        assert!(
            truncated.ends_with(&format!("{TRUNCATION_MARKER}\n")),
            "patch 应以截断标记行收尾"
        );
        let last_hunk = truncated.rfind("@@ ").expect("末 hunk 存活");
        for line in truncated[last_hunk..].lines().skip(1) {
            assert!(
                line.starts_with(' ')
                    || line.starts_with('+')
                    || line.starts_with('-')
                    || line.starts_with('\\'),
                "hunk 外出现孤立行: {line:?}"
            );
        }
    }

    #[test]
    fn truncate_patch_marker_inside_last_hunk_parses() {
        let truncated = truncate_patch(build_oversized_patch(""));
        assert_truncation_marker_lands_inside_last_hunk(&truncated);
    }

    #[test]
    fn truncate_patch_marker_when_cut_falls_past_last_hunk() {
        let long_path = "n".repeat(400);
        let tail = format!(
            "diff --git a/{long_path} b/{long_path}\n--- a/{long_path}\n+++ b/{long_path}\n\n\n\n"
        );
        let truncated = truncate_patch(build_oversized_patch(&tail));
        assert_truncation_marker_lands_inside_last_hunk(&truncated);
    }

    fn last_line(text: &str) -> &str {
        let without_marker = &text[..text.len().saturating_sub(1)];
        match without_marker.rfind('\n') {
            Some(i) => &without_marker[i + 1..],
            None => without_marker,
        }
    }

    #[test]
    fn parse_commit_meta_multiline_message() {
        let stdout =
            "fix: bug\x1f张三\x1f2026-01-02T03:04:05+08:00\x1ffix: bug\n\nline 1\n\nline 2\n";
        assert_eq!(
            parse_commit_meta(stdout),
            (
                "fix: bug".to_owned(),
                "张三".to_owned(),
                "2026-01-02T03:04:05+08:00".to_owned(),
                "fix: bug\n\nline 1\n\nline 2".to_owned(),
            )
        );
    }

    #[test]
    fn parse_commit_summaries_multiline_and_blank_lines() {
        let stdout = concat!(
            "0123456789abcdef0123456789abcdef01234567\x1fAlice\x1f2026-01-01T00:00:00Z\x1ffeat: one\x1ffirst line\n\nsecond line | special: \"quoted\"\n\x1e\n",
            "fedcba9876543210fedcba9876543210fedcba98\x1fBob\x1f2026-01-02T00:00:00Z\x1ffix: two\x1f\x1e\n"
        );
        assert_eq!(
            parse_commit_summaries(stdout),
            vec![
                CommitSummary {
                    hash: "0123456789abcdef0123456789abcdef01234567".to_owned(),
                    author: "Alice".to_owned(),
                    time: "2026-01-01T00:00:00Z".to_owned(),
                    subject: "feat: one".to_owned(),
                    body: "first line\n\nsecond line | special: \"quoted\"".to_owned(),
                },
                CommitSummary {
                    hash: "fedcba9876543210fedcba9876543210fedcba98".to_owned(),
                    author: "Bob".to_owned(),
                    time: "2026-01-02T00:00:00Z".to_owned(),
                    subject: "fix: two".to_owned(),
                    body: String::new(),
                },
            ]
        );
    }

    #[test]
    fn read_commit_summaries_empty_skips_git() {
        let runner = RecordingRunner::default();
        let out = read_commit_summaries(&runner, Path::new(ROOT), None, &[]).expect("empty ok");
        assert_eq!(out, Vec::new());
        assert_eq!(runner.records.lock().expect("lock").len(), 0);
    }

    #[test]
    fn read_commit_summaries_rejects_option_injection() {
        let runner = RecordingRunner::default();
        let err =
            read_commit_summaries(&runner, Path::new(ROOT), None, &["--exec=evil".to_owned()])
                .expect_err("option injection rejected");
        assert_eq!(err, CommitReadError::HashInvalid("--exec=evil".to_owned()));
        assert_eq!(runner.records.lock().expect("lock").len(), 0);
    }

    #[test]
    fn read_commit_summaries_single_git_call_dedupes() {
        let runner = RecordingRunner::default();
        let hashes = vec![
            HASH.to_owned(),
            HASH.to_ascii_uppercase(),
            "abcdef1".to_owned(),
        ];
        let _ = read_commit_summaries(&runner, Path::new(ROOT), None, &hashes).expect("ok");
        let specs = runner.records.lock().expect("lock");
        assert_eq!(specs.len(), 1);
        assert_eq!(
            specs[0].args,
            vec![
                "show",
                "-s",
                "--no-patch",
                "--format=%H%x1f%an%x1f%aI%x1f%s%x1f%b%x1e",
                HASH,
                "abcdef1",
            ]
        );
    }

    #[test]
    fn parse_parent_count_variants() {
        assert_eq!(parse_parent_count(&format!("{HASH} a b\n")), 2);
        assert_eq!(parse_parent_count(&format!("{HASH}\n")), 0);
        assert_eq!(parse_parent_count(""), 0);
    }

    #[test]
    fn parse_numstat_z_mixed_entries() {
        let stdout = concat!(
            "3\t1\tadded.txt\0",
            "0\t0\t\0old.txt\0renamed.txt\0-\t-\tbinary.bin\0",
            "0\t12\tdeleted.txt\0"
        );
        assert_eq!(
            parse_numstat_z(stdout),
            vec![
                ChangedFile {
                    status: FileStatus::Modified,
                    old_path: None,
                    path: "added.txt".to_owned(),
                    additions: 3,
                    deletions: 1,
                    binary: false,
                },
                ChangedFile {
                    status: FileStatus::Modified,
                    old_path: None,
                    path: "binary.bin".to_owned(),
                    additions: 0,
                    deletions: 0,
                    binary: true,
                },
                ChangedFile {
                    status: FileStatus::Deleted,
                    old_path: None,
                    path: "deleted.txt".to_owned(),
                    additions: 0,
                    deletions: 12,
                    binary: false,
                },
                ChangedFile {
                    status: FileStatus::Renamed,
                    old_path: Some("old.txt".to_owned()),
                    path: "renamed.txt".to_owned(),
                    additions: 0,
                    deletions: 0,
                    binary: false,
                },
            ]
        );
    }

    #[test]
    fn run_git_injects_cwd_args_and_timeout() {
        let runner = RecordingRunner::default();
        let args = patch_args(HASH);
        let root = Path::new(ROOT);

        run_git(&runner, root, &args).expect("run_git ok");

        let specs = runner.records.lock().expect("lock");
        assert_eq!(specs.len(), 1);
        let spec = &specs[0];
        assert_eq!(spec.program, "git");
        assert_eq!(spec.args, args);
        assert_eq!(spec.cwd.as_deref(), Some(root));
        assert_eq!(spec.timeout, Some(GIT_TIMEOUT));
        assert_eq!(
            spec.env_overrides,
            vec![("LC_ALL".to_owned(), Some("C".to_owned()))]
        );
    }

    #[derive(Default)]
    struct RecordingRunner {
        records: Mutex<Vec<RecordedSpec>>,
    }

    struct RecordedSpec {
        program: String,
        args: Vec<String>,
        cwd: Option<PathBuf>,
        timeout: Option<Duration>,
        env_overrides: Vec<(String, Option<String>)>,
    }

    impl CommandRunner for RecordingRunner {
        fn run(
            &self,
            _program: &str,
            _args: &[&str],
            _cwd: Option<&Path>,
        ) -> Result<RunOutput, RunError> {
            unreachable!("读面只走 run_spec");
        }

        fn run_spec(&self, spec: &RunSpec<'_>) -> Result<RunOutput, RunError> {
            self.records.lock().expect("lock").push(RecordedSpec {
                program: spec.program.to_owned(),
                args: spec.args.iter().map(|arg| (*arg).to_owned()).collect(),
                cwd: spec.cwd.map(Path::to_path_buf),
                timeout: spec.timeout,
                env_overrides: spec
                    .env_overrides
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), v.map(str::to_owned)))
                    .collect(),
            });
            Ok(RunOutput {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
            })
        }
    }
}
