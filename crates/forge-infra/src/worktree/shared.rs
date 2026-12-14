use std::path::{Path, PathBuf};

use super::decision::{DecisionReject, RepoHead};
use super::paths::{effective_worktrees_root, resolve_target};
use super::{WorktreeDeps, WorktreeError};
use crate::project_key::{
    WorktreeEntry, find_enclosing_worktree_entry, find_exact_worktree_entry,
    parse_worktree_porcelain,
};

pub(crate) fn list_entries(
    deps: &WorktreeDeps<'_>,
    cwd: &Path,
) -> Result<Vec<WorktreeEntry>, WorktreeError> {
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

pub(crate) fn main_checkout_root(
    deps: &WorktreeDeps<'_>,
    entries: &[WorktreeEntry],
) -> Result<PathBuf, WorktreeError> {
    deps.canonicalize
        .canonical(Path::new(&entries[0].path))
        .map_err(|_| WorktreeError::NotAGitRepository)
}

pub(crate) fn canonicalize_existing_ancestor(deps: &WorktreeDeps<'_>, path: &Path) -> PathBuf {
    if let Ok(resolved) = deps.canonicalize.canonical(path) {
        return resolved;
    }
    let mut suffix = Vec::new();
    let mut current = path;
    while let (Some(parent), Some(name)) = (current.parent(), current.file_name()) {
        suffix.push(name.to_os_string());
        if let Ok(mut resolved) = deps.canonicalize.canonical(parent) {
            for segment in suffix.into_iter().rev() {
                resolved.push(segment);
            }
            return resolved;
        }
        current = parent;
    }
    path.to_path_buf()
}

pub(crate) fn canonical_worktrees_root(
    deps: &WorktreeDeps<'_>,
    main_root: &Path,
    worktrees_root: Option<&Path>,
) -> PathBuf {
    match worktrees_root {
        Some(root) => canonicalize_existing_ancestor(deps, root),
        None => effective_worktrees_root(main_root, None),
    }
}

pub(crate) fn resolve_target_entry<'a>(
    deps: &WorktreeDeps<'_>,
    entries: &'a [WorktreeEntry],
    effective_root: &Path,
    target: &str,
) -> Result<&'a WorktreeEntry, WorktreeError> {
    if let Ok(entry) = resolve_target(entries, effective_root, target) {
        return Ok(entry);
    }
    let canonical = canonicalize_existing_ancestor(deps, Path::new(target));
    find_exact_worktree_entry(entries, canonical.to_string_lossy().as_ref())
        .ok_or(WorktreeError::TargetNotRegistered)
}

pub(crate) fn locate_target<'a>(
    deps: &WorktreeDeps<'_>,
    entries: &'a [WorktreeEntry],
    worktrees_root: Option<&Path>,
    target: Option<&str>,
    cwd: &Path,
    missing: WorktreeError,
) -> Result<&'a WorktreeEntry, WorktreeError> {
    let main_root = main_checkout_root(deps, entries)?;
    let effective_root = canonical_worktrees_root(deps, &main_root, worktrees_root);
    if let Some(target) = target {
        resolve_target_entry(deps, entries, &effective_root, target)
    } else {
        let canonical_cwd = canonicalize_existing_ancestor(deps, cwd);
        find_enclosing_worktree_entry(entries, &canonical_cwd.to_string_lossy()).ok_or(missing)
    }
}

pub(crate) fn verify_source(
    deps: &WorktreeDeps<'_>,
    cwd: &Path,
    source: &str,
) -> Result<(), WorktreeError> {
    let args = ["rev-parse", "--verify", source];
    let output = deps.runner.run("git", &args, Some(cwd)).map_err(|error| {
        WorktreeError::GitCommandFailed {
            reason: super::git_spawn_reason(&error.message),
        }
    })?;
    if output.code == 0 {
        Ok(())
    } else {
        Err(WorktreeError::SourceBranchMissing)
    }
}

pub(crate) fn validate_branch_name(
    deps: &WorktreeDeps<'_>,
    cwd: &Path,
    branch: &str,
) -> Result<(), WorktreeError> {
    let args = ["check-ref-format", "--branch", branch];
    let output = deps.runner.run("git", &args, Some(cwd)).map_err(|error| {
        WorktreeError::GitCommandFailed {
            reason: super::git_spawn_reason(&error.message),
        }
    })?;
    if output.code == 0 {
        Ok(())
    } else {
        Err(WorktreeError::BranchNameInvalid)
    }
}

pub(crate) fn probe_head(deps: &WorktreeDeps<'_>, cwd: &Path) -> Result<RepoHead, WorktreeError> {
    let rev = deps
        .runner
        .run("git", &["rev-parse", "HEAD"], Some(cwd))
        .map_err(|error| WorktreeError::GitCommandFailed {
            reason: super::git_spawn_reason(&error.message),
        })?;
    if rev.code != 0 {
        return Ok(RepoHead::Unborn);
    }
    let sha = rev.stdout.trim().to_owned();
    let symbolic = deps
        .runner
        .run("git", &["symbolic-ref", "--quiet", "HEAD"], Some(cwd))
        .map_err(|error| WorktreeError::GitCommandFailed {
            reason: super::git_spawn_reason(&error.message),
        })?;
    if symbolic.code == 0 {
        Ok(RepoHead::OnBranch(symbolic.stdout.trim().to_owned()))
    } else {
        Ok(RepoHead::Detached { sha })
    }
}

pub(crate) fn local_checked_out_elsewhere(entries: &[WorktreeEntry], branch: &str) -> bool {
    let full_ref = format!("refs/heads/{branch}");
    entries
        .iter()
        .any(|entry| entry.branch.as_deref() == Some(full_ref.as_str()))
}

pub(crate) fn layer3_source(head: &RepoHead, from: Option<&str>) -> String {
    match from {
        Some(source) => source.to_owned(),
        None => match head {
            RepoHead::Detached { sha } => sha.clone(),
            RepoHead::OnBranch(_) | RepoHead::Unborn => "HEAD".to_owned(),
        },
    }
}

pub(crate) fn map_decision_reject(reject: &DecisionReject) -> WorktreeError {
    match reject {
        DecisionReject::BranchCheckedOut => WorktreeError::BranchCheckedOut,
        DecisionReject::SourceMissing => WorktreeError::SourceBranchMissing,
        DecisionReject::Unborn => WorktreeError::UnbornRepository,
    }
}
