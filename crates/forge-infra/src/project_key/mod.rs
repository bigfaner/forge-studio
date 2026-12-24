use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::ports::{Canonicalize, CommandRunner, RunError};

#[derive(Debug, Error)]
pub enum KeyError {
    #[error("project_path 必须是绝对路径，收到相对路径：{0}")]
    RelativePath(String),
    #[error("project_path 指向的路径不可达：{0}")]
    Unreachable(String),
    #[error("项目键派生失败：路径为空或空白")]
    Derivation,
}

impl KeyError {
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            KeyError::RelativePath(_) | KeyError::Unreachable(_) => "ERR_PROJECT_PATH_UNRESOLVABLE",
            KeyError::Derivation => "ERR_PROJECT_KEY_DERIVATION",
        }
    }
}

// 跨平台无条件将 `/` 归一为 `\` 且不折叠大小写，与 dsh-forge@91a4736d 的 normalizeDirSpelling
// 保持一致；单边改动会导致两侧为同一工作区派生出不同项目键。
#[must_use]
pub fn normalize_dir_spelling(path: &str) -> String {
    let normalized = path.replace('/', "\\");
    normalized.trim_end_matches('\\').to_owned()
}

#[must_use]
pub fn flatten_workspace_path(path: &str) -> String {
    let normalized = normalize_dir_spelling(path);
    let de_colonized = strip_drive_colon(&normalized);
    de_colonized.replace('\\', "-")
}

#[must_use]
pub fn hash8_of_path(path: &str) -> String {
    let digest = Sha256::digest(normalize_dir_spelling(path).as_bytes());
    let mut hex = String::with_capacity(8);
    for byte in &digest[..4] {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

#[must_use]
pub fn derive_dir_name(canonical: &str) -> String {
    format!(
        "{}@{}",
        flatten_workspace_path(canonical),
        hash8_of_path(canonical)
    )
}

#[must_use]
pub fn is_in_worktree_marker(path: &str) -> bool {
    let bytes = path.as_bytes();
    let needle = [".forge", "worktrees"];
    let mut cursor = 0;
    for part in needle {
        let Some(found) = find_segment(bytes, cursor, part) else {
            return false;
        };
        cursor = found + part.len();
    }
    true
}

fn find_segment(bytes: &[u8], from: usize, part: &str) -> Option<usize> {
    let part_bytes = part.as_bytes();
    let mut start = from;
    while start < bytes.len() {
        let candidate = &bytes[start..];
        let rel = find_subslice(candidate, part_bytes)?;
        let before_ok = rel > 0 && matches!(candidate[rel - 1], b'/' | b'\\');
        let after_idx = rel + part_bytes.len();
        let after_ok = candidate
            .get(after_idx)
            .is_some_and(|b| matches!(b, b'/' | b'\\'));
        if before_ok && after_ok {
            return Some(start + rel);
        }
        start += rel + 1;
    }
    None
}

fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).find(|i| &hay[*i..*i + needle.len()] == needle)
}

#[derive(Debug, Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "porcelain 协议字段全集：detached/bare/prunable/locked 均为规范要求的状态位"
)]
pub struct WorktreeEntry {
    pub path: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub detached: bool,
    pub bare: bool,
    pub prunable: bool,
    pub locked: bool,
}

#[must_use]
pub fn parse_worktree_porcelain(output: &str) -> Vec<WorktreeEntry> {
    let mut entries = Vec::new();
    let mut current: Option<WorktreeEntry> = None;
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if let Some(entry) = current.take() {
                entries.push(entry);
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("worktree ") {
            if let Some(entry) = current.take() {
                entries.push(entry);
            }
            current = Some(WorktreeEntry {
                path: rest.to_owned(),
                branch: None,
                head: None,
                detached: false,
                bare: false,
                prunable: false,
                locked: false,
            });
        } else if let Some(rest) = trimmed.strip_prefix("branch ")
            && let Some(entry) = current.as_mut()
        {
            entry.branch = Some(rest.to_owned());
        } else if let Some(rest) = trimmed.strip_prefix("HEAD ")
            && let Some(entry) = current.as_mut()
        {
            entry.head = Some(rest.to_owned());
        } else if trimmed == "detached"
            && let Some(entry) = current.as_mut()
        {
            entry.detached = true;
        } else if trimmed == "bare"
            && let Some(entry) = current.as_mut()
        {
            entry.bare = true;
        } else if let Some(_) = trimmed.strip_prefix("prunable")
            && let Some(entry) = current.as_mut()
        {
            entry.prunable = true;
        } else if let Some(_) = trimmed.strip_prefix("locked")
            && let Some(entry) = current.as_mut()
        {
            entry.locked = true;
        }
    }
    if let Some(entry) = current.take() {
        entries.push(entry);
    }
    entries
}

#[must_use]
pub fn is_in_worktree_tree(entries: &[WorktreeEntry], dir: &str) -> bool {
    let dir_key = normalize_fs_path(dir);
    entries.iter().any(|entry| {
        let entry_key = normalize_fs_path(&entry.path);
        dir_key == entry_key || dir_key.starts_with(&format!("{entry_key}/"))
    })
}

fn normalize_fs_path(path: &str) -> String {
    let slashed = path.replace('\\', "/");
    slashed.trim_end_matches('/').to_lowercase()
}

// 精确匹配专用键：与 normalize_fs_path 的大小写口径独立——Windows 文件系统大小写不敏感故折叠，
// Unix 保持大小写敏感，两侧都只归一分隔符与尾斜杠。
#[must_use]
pub fn exact_path_key(path: &str) -> String {
    let slashed = path.replace('\\', "/");
    let trimmed = slashed.trim_end_matches('/');
    #[cfg(windows)]
    {
        trimmed.to_lowercase()
    }
    #[cfg(unix)]
    {
        trimmed.to_owned()
    }
}

#[must_use]
pub fn find_exact_worktree_entry<'a>(
    entries: &'a [WorktreeEntry],
    dir: &str,
) -> Option<&'a WorktreeEntry> {
    let key = exact_path_key(dir);
    entries
        .iter()
        .find(|entry| exact_path_key(&entry.path) == key)
}

#[must_use]
pub fn find_enclosing_worktree_entry<'a>(
    entries: &'a [WorktreeEntry],
    dir: &str,
) -> Option<&'a WorktreeEntry> {
    let key = exact_path_key(dir);
    entries
        .iter()
        .filter(|entry| {
            let entry_key = exact_path_key(&entry.path);
            key == entry_key || key.starts_with(&format!("{entry_key}/"))
        })
        .max_by_key(|entry| exact_path_key(&entry.path).chars().count())
}

#[must_use]
pub fn branch_short_name(entry: &WorktreeEntry) -> Option<&str> {
    entry
        .branch
        .as_deref()
        .and_then(|branch| branch.strip_prefix("refs/heads/"))
}

#[must_use]
fn match_path_spelling(sample: &str, path: &str) -> String {
    if sample.contains('\\') {
        path.replace('/', "\\")
    } else {
        path.replace('\\', "/")
    }
}

pub struct ProjectKeyDeps<'a> {
    pub canonicalize: &'a dyn Canonicalize,
    pub runner: &'a dyn CommandRunner,
}

impl std::fmt::Debug for ProjectKeyDeps<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectKeyDeps").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
pub struct ProjectKeyResolution {
    pub key: String,
    pub main_root: Option<PathBuf>,
    pub rolled_up: bool,
    pub fallback_reason: Option<String>,
}

fn has_cross_platform_root(raw: &Path, raw_str: &str) -> bool {
    if raw.has_root() {
        return true;
    }
    let bytes = raw_str.as_bytes();
    raw_str.starts_with('\\')
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/'))
}

pub fn resolve_project_key(
    raw: &Path,
    deps: &ProjectKeyDeps<'_>,
) -> Result<ProjectKeyResolution, KeyError> {
    let raw_str = raw.to_string_lossy();
    if raw_str.trim().is_empty() {
        return Err(KeyError::Derivation);
    }
    if !has_cross_platform_root(raw, &raw_str) {
        return Err(KeyError::RelativePath(raw_str.into_owned()));
    }
    let canonical = deps
        .canonicalize
        .canonical(raw)
        .map_err(|_| KeyError::Unreachable(raw_str.into_owned()))?;
    let canonical_str = canonical.to_string_lossy().into_owned();
    let canonical_str = if canonical_str.trim().is_empty() {
        return Err(KeyError::Derivation);
    } else {
        canonical_str
    };

    if !is_in_worktree_marker(&canonical_str) {
        return Ok(ProjectKeyResolution {
            key: derive_dir_name(&canonical_str),
            main_root: None,
            rolled_up: false,
            fallback_reason: None,
        });
    }

    let run = deps.runner.run(
        "git",
        &["worktree", "list", "--porcelain"],
        Some(&canonical),
    );
    let (entries, run_failure) = match run {
        Ok(output) if output.code == 0 => (parse_worktree_porcelain(&output.stdout), None),
        Ok(output) => (
            Vec::new(),
            Some(fallback_from_run_error(&RunError {
                message: format!(
                    "git worktree list --porcelain 退出码 {}：{}",
                    output.code,
                    output.stderr.trim()
                ),
                timed_out: false,
            })),
        ),
        Err(err) => (Vec::new(), Some(fallback_from_run_error(&err))),
    };

    if run_failure.is_some() || entries.is_empty() {
        return Ok(fallback_resolution(
            &canonical_str,
            run_failure.unwrap_or_else(|| "porcelain 清单为空（非 git 检出）".to_owned()),
        ));
    }
    if !is_in_worktree_tree(&entries, &canonical_str) {
        return Ok(fallback_resolution(
            &canonical_str,
            "porcelain 清单不含 cwd（非本仓 worktree）——回退 cwd 键".to_owned(),
        ));
    }

    // git worktree list --porcelain 保证首条目恒为主检出；按样本路径分隔符风格还原拼写以匹配键口径。
    let main = match_path_spelling(&canonical_str, &entries[0].path);
    let main_path = PathBuf::from(&main);
    let main_canonical = deps.canonicalize.canonical(&main_path).unwrap_or(main_path);
    let main_str = main_canonical.to_string_lossy().into_owned();
    Ok(ProjectKeyResolution {
        key: derive_dir_name(&main_str),
        main_root: Some(main_canonical),
        rolled_up: true,
        fallback_reason: None,
    })
}

fn fallback_from_run_error(err: &RunError) -> String {
    format!("git porcelain 探针失败 fail-soft：{}", err.message)
}

fn fallback_resolution(canonical: &str, reason: String) -> ProjectKeyResolution {
    ProjectKeyResolution {
        key: derive_dir_name(canonical),
        main_root: None,
        rolled_up: false,
        fallback_reason: Some(reason),
    }
}

fn strip_drive_colon(normalized: &str) -> String {
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        format!("{}{}", bytes[0] as char, &normalized[2..])
    } else {
        normalized.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, branch: Option<&str>) -> WorktreeEntry {
        WorktreeEntry {
            path: path.to_owned(),
            branch: branch.map(str::to_owned),
            head: None,
            detached: false,
            bare: false,
            prunable: false,
            locked: false,
        }
    }

    #[test]
    fn porcelain_parses_new_field_lines() {
        let output = "worktree /repo/main\nHEAD abcdef0\nbranch refs/heads/main\n\nworktree /repo/wt\nHEAD 1234567\ndetached\nprunable worktree missing\nlocked because why\n\nworktree /repo/bare\nbare\n";
        let entries = parse_worktree_porcelain(output);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].head.as_deref(), Some("abcdef0"));
        assert_eq!(entries[0].branch.as_deref(), Some("refs/heads/main"));
        assert!(!entries[0].detached);
        assert!(!entries[0].prunable);
        assert!(!entries[0].locked);
        assert_eq!(entries[1].head.as_deref(), Some("1234567"));
        assert!(entries[1].detached);
        assert!(entries[1].prunable);
        assert!(entries[1].locked);
        assert_eq!(entries[1].branch, None);
        assert!(entries[2].bare);
        assert_eq!(entries[2].head, None);
        assert!(!entries[2].detached);
    }

    #[test]
    fn branch_short_name_strips_refs_heads_prefix() {
        let mut e = entry("/repo/wt", Some("refs/heads/feature/x"));
        assert_eq!(branch_short_name(&e), Some("feature/x"));
        e.branch = Some("refs/remotes/origin/main".to_owned());
        assert_eq!(branch_short_name(&e), None);
        e.branch = None;
        assert_eq!(branch_short_name(&e), None);
    }

    #[test]
    fn exact_entry_matches_across_separator_spellings() {
        assert_eq!(exact_path_key(r"Z:\repo\wt\"), exact_path_key("Z:/repo/wt"));
        let entries = vec![entry(r"Z:\repo\wt", Some("refs/heads/main"))];
        let hit = find_exact_worktree_entry(&entries, "Z:/repo/wt").expect("斜杠拼写须精确命中");
        assert_eq!(hit.path, r"Z:\repo\wt");
        let hit_trailing =
            find_exact_worktree_entry(&entries, "Z:/repo/wt/").expect("尾斜杠须精确命中");
        assert_eq!(hit_trailing.path, r"Z:\repo\wt");
        assert!(find_exact_worktree_entry(&entries, "Z:/repo/wtx").is_none());
        assert!(find_exact_worktree_entry(&entries, "Z:/repo").is_none());
    }

    #[cfg(windows)]
    #[test]
    fn exact_path_key_folds_case_on_windows() {
        assert_eq!(exact_path_key(r"Z:\Repo\WT"), exact_path_key("z:/repo/wt/"));
        assert_eq!(exact_path_key("/Repo/WT"), exact_path_key("/repo/wt"));
    }

    #[cfg(unix)]
    #[test]
    fn exact_path_key_keeps_case_on_unix() {
        assert_eq!(exact_path_key("/Repo/WT/"), "/Repo/WT");
        assert_ne!(exact_path_key("/Repo/WT"), exact_path_key("/repo/wt"));
        assert_eq!(exact_path_key(r"\Repo\WT"), "/Repo/WT");
    }

    #[cfg(windows)]
    #[test]
    fn exact_entry_folds_case_on_windows() {
        let entries = vec![entry(r"Z:\Repo\WT", Some("refs/heads/main"))];
        let hit = find_exact_worktree_entry(&entries, r"z:\repo\wt").expect("Windows 须折叠大小写");
        assert_eq!(hit.path, r"Z:\Repo\WT");
    }

    #[cfg(unix)]
    #[test]
    fn exact_entry_keeps_case_on_unix() {
        let entries = vec![entry("/repo/WT", Some("refs/heads/main"))];
        assert!(find_exact_worktree_entry(&entries, "/repo/wt").is_none());
        let hit = find_exact_worktree_entry(&entries, "/repo/WT").expect("Unix 须保持大小写敏感");
        assert_eq!(hit.path, "/repo/WT");
    }

    #[test]
    fn enclosing_entry_prefers_longest_prefix() {
        let entries = vec![
            entry("/repo/main", None),
            entry("/repo/main/.forge/worktrees/wt", Some("refs/heads/feature")),
        ];
        let found =
            find_enclosing_worktree_entry(&entries, "/repo/main/.forge/worktrees/wt/sub/deep")
                .expect("子目录须命中最深 worktree");
        assert_eq!(found.path, "/repo/main/.forge/worktrees/wt");
        let self_hit = find_enclosing_worktree_entry(&entries, "/repo/main/.forge/worktrees/wt")
            .expect("树根本身须命中");
        assert_eq!(self_hit.path, "/repo/main/.forge/worktrees/wt");
        assert!(find_enclosing_worktree_entry(&entries, "/elsewhere").is_none());
    }
}
