use std::path::{Path, PathBuf};

use super::WorktreeError;
use crate::project_key::{WorktreeEntry, find_exact_worktree_entry};

#[must_use]
pub fn effective_worktrees_root(project_root: &Path, worktrees_root: Option<&Path>) -> PathBuf {
    worktrees_root.map_or_else(
        || project_root.join(".forge").join("worktrees"),
        Path::to_path_buf,
    )
}

// 外部路径入参 fail-closed：`/` 与 `\` 双口径判定绝对与 .. 段，不依赖 Path 解析的平台差异。
fn is_windows_drive_absolute(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn is_name_absolute(name: &str) -> bool {
    name.starts_with('/') || name.starts_with('\\') || is_windows_drive_absolute(name)
}

fn has_parent_segment(name: &str) -> bool {
    name.split(['/', '\\']).any(|segment| segment == "..")
}

pub(crate) fn join_relative_segments(base: &Path, relative: &str) -> PathBuf {
    base.join(relative.replace(['/', '\\'], std::path::MAIN_SEPARATOR_STR))
}

pub fn derive_default_worktree_path(
    worktrees_root: &Path,
    name: &str,
) -> Result<PathBuf, WorktreeError> {
    if name.trim().is_empty() || is_name_absolute(name) || has_parent_segment(name) {
        return Err(WorktreeError::WorktreeNameInvalid);
    }
    Ok(join_relative_segments(worktrees_root, name))
}

pub fn resolve_target<'a>(
    entries: &'a [WorktreeEntry],
    worktrees_root: &Path,
    target: &str,
) -> Result<&'a WorktreeEntry, WorktreeError> {
    let name_form_valid =
        !target.trim().is_empty() && !is_name_absolute(target) && !has_parent_segment(target);
    if name_form_valid
        && let Some(entry) = find_exact_worktree_entry(
            entries,
            join_relative_segments(worktrees_root, target)
                .to_string_lossy()
                .as_ref(),
        )
    {
        return Ok(entry);
    }
    if let Some(entry) = find_exact_worktree_entry(entries, target) {
        return Ok(entry);
    }
    Err(WorktreeError::TargetNotRegistered)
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
    fn effective_root_defaults_to_forge_worktrees() {
        let root = effective_worktrees_root(Path::new("Z:/repo"), None);
        assert_eq!(
            root,
            PathBuf::from("Z:/repo/.forge/worktrees"),
            "缺省落点须为主检出下的 .forge/worktrees"
        );
    }

    #[test]
    fn effective_root_uses_explicit_root_verbatim() {
        let root = effective_worktrees_root(Path::new("Z:/repo"), Some(Path::new("D:/custom")));
        assert_eq!(root, PathBuf::from("D:/custom"));
    }

    #[test]
    fn derive_maps_multi_segment_name_under_root() {
        let path = derive_default_worktree_path(Path::new("Z:/repo/.forge/worktrees"), "feature/x")
            .expect("合法多段名");
        assert_eq!(path, PathBuf::from("Z:/repo/.forge/worktrees/feature/x"));
        let backslash =
            derive_default_worktree_path(Path::new("Z:/repo/.forge/worktrees"), r"feature\x")
                .expect("反斜杠多段名");
        assert_eq!(
            backslash,
            Path::new("Z:/repo/.forge/worktrees")
                .join("feature")
                .join("x")
        );
    }

    #[test]
    fn derive_rejects_invalid_name_universe() {
        let cases = [
            "",
            "   ",
            "/abs",
            r"\abs",
            r"C:\a",
            "C:/a",
            r"\\srv\share",
            "//srv/share",
            "..",
            "a/../b",
            r"a\..\b",
            "feature/../../x",
        ];
        for name in cases {
            let err = derive_default_worktree_path(Path::new("Z:/root"), name).expect_err(name);
            assert_eq!(err.code(), "ERR_WORKTREE_NAME_INVALID", "name={name:?}");
        }
    }

    #[test]
    fn derive_allows_lookalike_but_legal_names() {
        for name in ["feature/x", "a..b", "..hidden", "..hidden/a"] {
            derive_default_worktree_path(Path::new("Z:/root"), name)
                .unwrap_or_else(|_| panic!("name={name:?} 应放行"));
        }
    }

    #[test]
    fn resolve_target_matches_by_name_and_by_path() {
        let entries = vec![
            entry("/repo", None),
            entry("/repo/.forge/worktrees/wt1", Some("refs/heads/wt1")),
        ];
        let root = Path::new("/repo/.forge/worktrees");
        let by_name = resolve_target(&entries, root, "wt1").expect("按名称命中");
        assert_eq!(by_name.path, "/repo/.forge/worktrees/wt1");
        let by_path =
            resolve_target(&entries, root, "/repo/.forge/worktrees/wt1").expect("按路径命中");
        assert_eq!(by_path.path, "/repo/.forge/worktrees/wt1");
    }

    #[test]
    fn resolve_target_misses_return_typed_error() {
        let entries = vec![entry("/repo/.forge/worktrees/wt1", Some("refs/heads/wt1"))];
        let root = Path::new("/repo/.forge/worktrees");
        for target in [
            "nope",
            "/repo/.forge/worktrees/wt1/sub",
            "..",
            r"\\elsewhere\wt",
        ] {
            let err = resolve_target(&entries, root, target).expect_err(target);
            assert_eq!(err.code(), "ERR_TARGET_NOT_REGISTERED", "target={target:?}");
        }
    }
}
