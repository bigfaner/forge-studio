use std::path::{Path, PathBuf};

use super::paths::{effective_worktrees_root, resolve_target};
use super::{RemoveOutcome, RemoveRequest, WorktreeDeps, WorktreeError};
use crate::project_key::{WorktreeEntry, parse_worktree_porcelain};

pub fn remove(
    deps: &WorktreeDeps<'_>,
    request: &RemoveRequest<'_>,
) -> Result<RemoveOutcome, WorktreeError> {
    let entries = list_entries(deps, request.cwd)?;
    let main_root = deps
        .canonicalize
        .canonical(Path::new(&entries[0].path))
        .map_err(|_| WorktreeError::NotAGitRepository)?;
    let effective_root = effective_worktrees_root(&main_root, request.worktrees_root);
    let entry = resolve_target(&entries, &effective_root, request.target)?;
    if is_main_entry(entry, &entries[0]) {
        return Err(WorktreeError::MainCheckoutProtected);
    }
    if !entry.prunable && !request.force {
        reject_dirty(deps, entry)?;
    }
    run_git(
        deps,
        Some(&main_root),
        &worktree_remove_args(entry, request.force),
    )?;
    Ok(RemoveOutcome {
        path: PathBuf::from(&entry.path),
        branch_deleted: false,
        diagnostics: Vec::new(),
    })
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

fn is_main_entry(entry: &WorktreeEntry, main: &WorktreeEntry) -> bool {
    path_key(&entry.path) == path_key(&main.path)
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

fn worktree_remove_args(entry: &WorktreeEntry, force: bool) -> Vec<&str> {
    let mut args = vec!["worktree", "remove", entry.path.as_str()];
    if force {
        args.push("--force");
    }
    args
}

fn run_git(
    deps: &WorktreeDeps<'_>,
    cwd: Option<&Path>,
    args: &[&str],
) -> Result<(), WorktreeError> {
    let output = deps
        .runner
        .run("git", args, cwd)
        .map_err(|_| WorktreeError::GitCommandFailed)?;
    if output.code == 0 {
        Ok(())
    } else {
        Err(WorktreeError::GitCommandFailed)
    }
}

fn path_key(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_lowercase()
}
