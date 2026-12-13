use std::path::Path;

use super::paths::{effective_worktrees_root, resolve_target};
use super::{BranchState, HeadCommit, StatusReport, WorktreeDeps, WorktreeError};
use crate::project_key::{WorktreeEntry, find_enclosing_worktree_entry, parse_worktree_porcelain};

pub fn status(
    deps: &WorktreeDeps<'_>,
    cwd: &Path,
    worktrees_root: Option<&Path>,
    target: Option<&str>,
) -> Result<StatusReport, WorktreeError> {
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
    let entry = locate_target(&entries, &effective_root, target, cwd)?;
    collect_report(deps, Path::new(&entry.path))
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
            .ok_or(WorktreeError::NotAGitRepository),
    }
}

fn collect_report(deps: &WorktreeDeps<'_>, target: &Path) -> Result<StatusReport, WorktreeError> {
    let branch = current_branch(deps, target)?;
    let head = head_commit(deps, target)?;
    let uncommitted = porcelain_lines(deps, target)?;
    let upstream = upstream_short_name(deps, target)?;
    let unpushed = match upstream {
        Some(_) => Some(unpushed_count(deps, target)?),
        None => None,
    };
    Ok(StatusReport {
        branch,
        head,
        uncommitted,
        upstream,
        unpushed,
    })
}

fn run_git(deps: &WorktreeDeps<'_>, target: &Path, args: &[&str]) -> Result<String, WorktreeError> {
    let output = deps
        .runner
        .run("git", args, Some(target))
        .map_err(|error| WorktreeError::GitCommandFailed {
            reason: super::git_spawn_reason(&error.message),
        })?;
    if output.code != 0 {
        return Err(WorktreeError::GitCommandFailed {
            reason: super::git_failure_reason(&output.stderr, output.code, args),
        });
    }
    Ok(output.stdout)
}

fn current_branch(deps: &WorktreeDeps<'_>, target: &Path) -> Result<BranchState, WorktreeError> {
    let branch = run_git(deps, target, &["branch", "--show-current"])?;
    let trimmed = branch.trim();
    if trimmed.is_empty() {
        Ok(BranchState::Detached)
    } else {
        Ok(BranchState::On(trimmed.to_owned()))
    }
}

fn head_commit(deps: &WorktreeDeps<'_>, target: &Path) -> Result<HeadCommit, WorktreeError> {
    let rev = deps
        .runner
        .run("git", &["rev-parse", "HEAD"], Some(target))
        .map_err(|error| WorktreeError::GitCommandFailed {
            reason: super::git_spawn_reason(&error.message),
        })?;
    if rev.code != 0 {
        return Ok(HeadCommit::Unborn);
    }
    Ok(HeadCommit::Commit(rev.stdout.trim().to_owned()))
}

fn porcelain_lines(deps: &WorktreeDeps<'_>, target: &Path) -> Result<Vec<String>, WorktreeError> {
    let stdout = run_git(deps, target, &["status", "--porcelain"])?;
    Ok(stdout
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(str::to_owned)
        .collect())
}

fn upstream_short_name(
    deps: &WorktreeDeps<'_>,
    target: &Path,
) -> Result<Option<String>, WorktreeError> {
    let full = deps
        .runner
        .run(
            "git",
            &["rev-parse", "--symbolic-full-name", "@{upstream}"],
            Some(target),
        )
        .map_err(|error| WorktreeError::GitCommandFailed {
            reason: super::git_spawn_reason(&error.message),
        })?;
    if full.code != 0 {
        return Ok(None);
    }
    Ok(full
        .stdout
        .trim()
        .strip_prefix("refs/remotes/")
        .map(str::to_owned))
}

fn unpushed_count(deps: &WorktreeDeps<'_>, target: &Path) -> Result<u64, WorktreeError> {
    let stdout = run_git(deps, target, &["rev-list", "--count", "@{upstream}..HEAD"])?;
    stdout
        .trim()
        .parse::<u64>()
        .map_err(|_| WorktreeError::GitCommandFailed {
            reason: "git rev-list --count 输出无法解析为计数".to_owned(),
        })
}
