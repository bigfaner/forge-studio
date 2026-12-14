use std::path::{Path, PathBuf};

use super::shared::{
    canonical_worktrees_root, list_entries, main_checkout_root, resolve_target_entry,
};
use super::{RemoveOutcome, RemoveRequest, WorktreeDeps, WorktreeDiagnostic, WorktreeError};
use crate::project_key::{WorktreeEntry, branch_short_name, exact_path_key};

pub fn remove(
    deps: &WorktreeDeps<'_>,
    request: &RemoveRequest<'_>,
) -> Result<RemoveOutcome, WorktreeError> {
    let entries = list_entries(deps, request.cwd)?;
    let main_root = main_checkout_root(deps, &entries)?;
    let effective_root = canonical_worktrees_root(deps, &main_root, request.worktrees_root);
    let entry = resolve_target_entry(deps, &entries, &effective_root, request.target)?;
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
    let mut diagnostics = Vec::new();
    let branch_deleted = if request.delete_branch {
        delete_checked_out_branch(
            deps,
            &main_root,
            &entries,
            entry,
            request.force,
            &mut diagnostics,
        )?
    } else {
        false
    };
    Ok(RemoveOutcome {
        path: PathBuf::from(&entry.path),
        branch_deleted,
        diagnostics,
    })
}

fn delete_checked_out_branch(
    deps: &WorktreeDeps<'_>,
    main_root: &Path,
    entries: &[WorktreeEntry],
    entry: &WorktreeEntry,
    force: bool,
    diagnostics: &mut Vec<WorktreeDiagnostic>,
) -> Result<bool, WorktreeError> {
    let Some(short) = branch_short_name(entry) else {
        diagnostics.push(WorktreeDiagnostic::RemoveDetachedBranchSkipped {
            branch: entry.head.clone().unwrap_or_default(),
        });
        return Ok(false);
    };
    let mut args = vec!["branch"];
    if force {
        args.push("-D");
    } else {
        args.push("-d");
    }
    args.push(short);
    let output = deps
        .runner
        .run("git", &args, Some(main_root))
        .map_err(|error| WorktreeError::GitCommandFailed {
            reason: super::git_spawn_reason(&error.message),
        })?;
    if output.code == 0 {
        return Ok(true);
    }
    let reason = super::git_failure_reason(&output.stderr, output.code, &args);
    if branch_still_exists(deps, main_root, short) {
        if branch_occupied_elsewhere(entries, entry, short) {
            diagnostics.push(WorktreeDiagnostic::BranchStillCheckedOut {
                branch: short.to_owned(),
            });
            return Ok(false);
        }
        return Err(WorktreeError::BranchNotMerged);
    }
    Err(WorktreeError::GitCommandFailed { reason })
}

fn branch_occupied_elsewhere(
    entries: &[WorktreeEntry],
    target: &WorktreeEntry,
    branch: &str,
) -> bool {
    let target_key = exact_path_key(&target.path);
    entries.iter().any(|entry| {
        exact_path_key(&entry.path) != target_key && branch_short_name(entry) == Some(branch)
    })
}

fn branch_still_exists(deps: &WorktreeDeps<'_>, main_root: &Path, branch: &str) -> bool {
    deps.runner
        .run(
            "git",
            &["rev-parse", "--verify", &format!("refs/heads/{branch}")],
            Some(main_root),
        )
        .is_ok_and(|output| output.code == 0)
}

fn is_main_entry(entry: &WorktreeEntry, main: &WorktreeEntry) -> bool {
    exact_path_key(&entry.path) == exact_path_key(&main.path)
}

fn reject_dirty(deps: &WorktreeDeps<'_>, entry: &WorktreeEntry) -> Result<(), WorktreeError> {
    let cwd = Path::new(&entry.path);
    let args = ["status", "--porcelain"];
    let output = deps.runner.run("git", &args, Some(cwd)).map_err(|error| {
        WorktreeError::GitCommandFailed {
            reason: super::git_spawn_reason(&error.message),
        }
    })?;
    if output.code != 0 {
        return Err(WorktreeError::GitCommandFailed {
            reason: super::git_failure_reason(&output.stderr, output.code, &args),
        });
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
    let output =
        deps.runner
            .run("git", args, cwd)
            .map_err(|error| WorktreeError::GitCommandFailed {
                reason: super::git_spawn_reason(&error.message),
            })?;
    if output.code == 0 {
        Ok(())
    } else {
        Err(WorktreeError::GitCommandFailed {
            reason: super::git_failure_reason(&output.stderr, output.code, args),
        })
    }
}
