use std::path::Path;
use std::time::Duration;

use forge_infra::ports::{CommandRunner, RunError, RunOutput, RunSpec};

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
        "--format=%s%n%an%n%aI".into(),
        hash.into(),
    ]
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

#[must_use]
pub fn truncate_patch(patch: String) -> String {
    if patch.len() <= PATCH_MAX_BYTES {
        return patch;
    }
    let bytes = patch.as_bytes();
    let body_budget = PATCH_MAX_BYTES.saturating_sub(TRUNCATION_MARKER.len() + 1);
    let mut end = bytes[..body_budget]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1);
    if let Some(start) = last_line_start(&patch[..end])
        && patch[start..end].starts_with("--- ")
    {
        end = start;
    }
    format!("{}{TRUNCATION_MARKER}\n", &patch[..end])
}

fn last_line_start(text: &str) -> Option<usize> {
    let without_final_newline = &text[..text.len().saturating_sub(1)];
    match without_final_newline.rfind('\n') {
        Some(i) => Some(i + 1),
        None => (!text.is_empty()).then_some(0),
    }
}

#[must_use]
pub fn parse_commit_meta(stdout: &str) -> (String, String, String) {
    let mut lines = stdout.lines();
    let title = lines.next().unwrap_or_default().to_owned();
    let author = lines.next().unwrap_or_default().to_owned();
    let time = lines.next().unwrap_or_default().to_owned();
    (title, author, time)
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
        env_overrides: &[],
    })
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
            ["show", "-s", "--format=%s%n%an%n%aI", HASH]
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
        let body = truncated
            .strip_suffix(&format!("{TRUNCATION_MARKER}\n"))
            .expect("marker present");
        assert!(body.ends_with('\n'), "不切半行");
        assert!(!last_line(body).starts_with("--- "));
    }

    fn last_line(text: &str) -> &str {
        let without_marker = &text[..text.len().saturating_sub(1)];
        match without_marker.rfind('\n') {
            Some(i) => &without_marker[i + 1..],
            None => without_marker,
        }
    }

    #[test]
    fn parse_commit_meta_three_lines() {
        let stdout = "fix: bug\n张三\n2026-01-02T03:04:05+08:00\n";
        assert_eq!(
            parse_commit_meta(stdout),
            (
                "fix: bug".to_owned(),
                "张三".to_owned(),
                "2026-01-02T03:04:05+08:00".to_owned()
            )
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
        assert_eq!(spec.env_override_count, 0);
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
        env_override_count: usize,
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
                env_override_count: spec.env_overrides.len(),
            });
            Ok(RunOutput {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
            })
        }
    }
}
