use std::path::Path;

use super::paths::{effective_worktrees_root, resolve_target};
use super::{PushOutcome, WorktreeDeps, WorktreeError};
use crate::project_key::{WorktreeEntry, find_enclosing_worktree_entry, parse_worktree_porcelain};

const PROTECTED_BRANCHES: [&str; 2] = ["main", "master"];

pub fn push(
    deps: &WorktreeDeps<'_>,
    cwd: &Path,
    worktrees_root: Option<&Path>,
    target: Option<&str>,
) -> Result<PushOutcome, WorktreeError> {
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
    push_entry(deps, Path::new(&entry.path))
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

fn push_entry(deps: &WorktreeDeps<'_>, target: &Path) -> Result<PushOutcome, WorktreeError> {
    if head_is_unborn(deps, target) {
        return Err(WorktreeError::UnbornRepository);
    }
    let Some(branch) = current_branch_short_name(deps, target)? else {
        return Err(WorktreeError::PushDetached);
    };
    if PROTECTED_BRANCHES.contains(&branch.as_str()) {
        return Err(WorktreeError::PushProtectedBranch);
    }
    let (remote, refspec) = match upstream(deps, target)? {
        Some(upstream) => (upstream.remote, format!("{branch}:{}", upstream.branch)),
        None => ("origin".to_owned(), branch.clone()),
    };
    let output = deps
        .runner
        .run("git", &["push", &remote, &refspec], Some(target))
        .map_err(|_| WorktreeError::GitCommandFailed)?;
    if output.code != 0 {
        return Err(WorktreeError::GitCommandFailed);
    }
    Ok(PushOutcome {
        pushed: true,
        remote,
        refspec,
    })
}

struct Upstream {
    remote: String,
    branch: String,
}

fn head_is_unborn(deps: &WorktreeDeps<'_>, target: &Path) -> bool {
    let output = deps.runner.run(
        "git",
        &["rev-parse", "--verify", "--quiet", "HEAD"],
        Some(target),
    );
    match output {
        Ok(output) => output.code != 0,
        Err(_) => true,
    }
}

fn current_branch_short_name(
    deps: &WorktreeDeps<'_>,
    target: &Path,
) -> Result<Option<String>, WorktreeError> {
    let output = deps
        .runner
        .run("git", &["branch", "--show-current"], Some(target))
        .map_err(|_| WorktreeError::GitCommandFailed)?;
    if output.code != 0 {
        return Err(WorktreeError::GitCommandFailed);
    }
    let branch = output.stdout.trim();
    if branch.is_empty() {
        Ok(None)
    } else {
        Ok(Some(branch.to_owned()))
    }
}

fn upstream(deps: &WorktreeDeps<'_>, target: &Path) -> Result<Option<Upstream>, WorktreeError> {
    let output = deps
        .runner
        .run(
            "git",
            &["rev-parse", "--symbolic-full-name", "@{upstream}"],
            Some(target),
        )
        .map_err(|_| WorktreeError::GitCommandFailed)?;
    if output.code != 0 {
        return Ok(None);
    }
    let full = output.stdout.trim().strip_prefix("refs/remotes/");
    let Some(full) = full else {
        return Ok(None);
    };
    let Some((remote, branch)) = full.split_once('/') else {
        return Ok(None);
    };
    Ok(Some(Upstream {
        remote: remote.to_owned(),
        branch: branch.to_owned(),
    }))
}
