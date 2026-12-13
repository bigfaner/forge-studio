use std::path::Path;

use super::paths::effective_worktrees_root;
use super::{ListOutcome, WorktreeDeps, WorktreeError, WorktreeItem};
use crate::project_key::{WorktreeEntry, branch_short_name, parse_worktree_porcelain};

pub fn list(
    deps: &WorktreeDeps<'_>,
    cwd: &Path,
    worktrees_root: Option<&Path>,
) -> Result<ListOutcome, WorktreeError> {
    let output = deps
        .runner
        .run("git", &["worktree", "list", "--porcelain"], Some(cwd))
        .map_err(|_| WorktreeError::NotAGitRepository)?;
    if output.code != 0 {
        return Err(WorktreeError::NotAGitRepository);
    }
    let entries = parse_worktree_porcelain(&output.stdout);
    if entries.is_empty() {
        return Err(WorktreeError::NotAGitRepository);
    }
    let main_root = deps
        .canonicalize
        .canonical(Path::new(&entries[0].path))
        .map_err(|_| WorktreeError::NotAGitRepository)?;
    let effective_root = effective_worktrees_root(&main_root, worktrees_root);
    let worktrees = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| to_item(entry, index == 0, &effective_root))
        .collect();
    Ok(ListOutcome { worktrees })
}

fn to_item(entry: &WorktreeEntry, is_main: bool, effective_root: &Path) -> WorktreeItem {
    WorktreeItem {
        name: relative_name(entry, effective_root),
        path: entry.path.clone(),
        branch: branch_short_name(entry).map(str::to_owned),
        head: entry.head.clone(),
        is_main,
        detached: entry.detached,
        bare: entry.bare,
        prunable: entry.prunable,
    }
}

fn relative_name(entry: &WorktreeEntry, effective_root: &Path) -> Option<String> {
    let entry_path = entry.path.as_str();
    let entry_key = path_key(entry_path);
    let prefix = format!("{}/", path_key(&effective_root.to_string_lossy()));
    let suffix_len = entry_key.strip_prefix(&prefix)?.len();
    Some(entry_path[entry_path.len() - suffix_len..].to_owned())
}

fn path_key(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_lowercase()
}
