use std::path::Path;

use super::shared::{canonical_worktrees_root, list_entries, main_checkout_root};
use super::{ListOutcome, WorktreeDeps, WorktreeError, WorktreeItem};
use crate::project_key::{WorktreeEntry, branch_short_name, exact_path_key};

pub fn list(
    deps: &WorktreeDeps<'_>,
    cwd: &Path,
    worktrees_root: Option<&Path>,
) -> Result<ListOutcome, WorktreeError> {
    let entries = list_entries(deps, cwd)?;
    let main_root = main_checkout_root(deps, &entries)?;
    let effective_root = canonical_worktrees_root(deps, &main_root, worktrees_root);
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
    let entry_key = exact_path_key(entry_path);
    let prefix = format!("{}/", exact_path_key(&effective_root.to_string_lossy()));
    let suffix_len = entry_key.strip_prefix(&prefix)?.len();
    Some(entry_path[entry_path.len() - suffix_len..].to_owned())
}
