use std::path::Path;

use super::paths::{effective_worktrees_root, resolve_target};
use super::{CheckoutOutcome, CheckoutRequest, WorktreeDeps, WorktreeError};
use crate::project_key::{WorktreeEntry, find_enclosing_worktree_entry, parse_worktree_porcelain};

pub fn checkout(
    deps: &WorktreeDeps<'_>,
    request: &CheckoutRequest<'_>,
) -> Result<CheckoutOutcome, WorktreeError> {
    let entries = list_entries(deps, request.cwd)?;
    let main_root = deps
        .canonicalize
        .canonical(Path::new(&entries[0].path))
        .map_err(|_| WorktreeError::NotAGitRepository)?;
    let effective_root = effective_worktrees_root(&main_root, request.worktrees_root);
    let entry = locate_target(&entries, &effective_root, request.target, request.cwd)?;
    reject_dirty(deps, entry)?;
    Err(WorktreeError::GitCommandFailed)
}

fn list_entries(deps: &WorktreeDeps<'_>, cwd: &Path) -> Result<Vec<WorktreeEntry>, WorktreeError> {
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
    Ok(entries)
}

fn locate_target<'a>(
    entries: &'a [WorktreeEntry],
    effective_root: &Path,
    target: Option<&str>,
    cwd: &Path,
) -> Result<&'a WorktreeEntry, WorktreeError> {
    match target {
        Some(target) => resolve_target(entries, effective_root, target),
        None => find_enclosing_worktree_entry(entries, &cwd.to_string_lossy())
            .ok_or(WorktreeError::TargetNotRegistered),
    }
}

fn reject_dirty(deps: &WorktreeDeps<'_>, entry: &WorktreeEntry) -> Result<(), WorktreeError> {
    let cwd = Path::new(&entry.path);
    let output = deps
        .runner
        .run("git", &["status", "--porcelain"], Some(cwd))
        .map_err(|_| WorktreeError::GitCommandFailed)?;
    if output.code != 0 {
        return Err(WorktreeError::GitCommandFailed);
    }
    if output.stdout.trim().is_empty() {
        Ok(())
    } else {
        Err(WorktreeError::WorktreeDirty)
    }
}
