use std::fs;
use std::path::{Path, PathBuf};

use super::decision::{BranchDecision, BranchFacts, DecisionReject, RepoHead, decide_branch};
use super::paths::{derive_default_worktree_path, effective_worktrees_root};
use super::{CreateOutcome, CreateRequest, WorktreeDeps, WorktreeError};
use crate::project_key::{WorktreeEntry, find_exact_worktree_entry, parse_worktree_porcelain};

pub fn create(
    deps: &WorktreeDeps<'_>,
    request: &CreateRequest<'_>,
) -> Result<CreateOutcome, WorktreeError> {
    let entries = list_worktrees(deps, request.cwd)?;
    let main_root = main_checkout_root(deps, &entries)?;
    let branch = request.branch.unwrap_or(request.name);
    let target = resolve_target_path(&main_root, request)?;
    reject_non_empty_unregistered(&target, &entries)?;
    validate_branch_name(deps, request.cwd, branch)?;
    let head = probe_head(deps, request.cwd)?;
    let decision = decide_branch(&BranchFacts {
        branch,
        local_exists: false,
        local_checked_out_elsewhere: false,
        explicit_from: request.from,
        head,
    })
    .map_err(|reject| map_decision_reject(&reject))?;
    let source = layer3_source(&decision, request.from);
    run_git(
        deps,
        Some(&main_root),
        &[
            "worktree",
            "add",
            "-b",
            branch,
            target.to_string_lossy().as_ref(),
            source.as_str(),
        ],
    )?;
    Ok(CreateOutcome {
        path: target,
        created: true,
        diagnostics: Vec::new(),
    })
}

fn list_worktrees(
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

fn main_checkout_root(
    deps: &WorktreeDeps<'_>,
    entries: &[WorktreeEntry],
) -> Result<PathBuf, WorktreeError> {
    deps.canonicalize
        .canonical(Path::new(&entries[0].path))
        .map_err(|_| WorktreeError::NotAGitRepository)
}

fn resolve_target_path(
    main_root: &Path,
    request: &CreateRequest<'_>,
) -> Result<PathBuf, WorktreeError> {
    match request.path {
        Some(explicit) => Ok(explicit.to_path_buf()),
        None => derive_default_worktree_path(
            &effective_worktrees_root(main_root, request.worktrees_root),
            request.name,
        ),
    }
}

fn reject_non_empty_unregistered(
    target: &Path,
    entries: &[WorktreeEntry],
) -> Result<(), WorktreeError> {
    if !target.exists() {
        return Ok(());
    }
    let empty_dir = fs::read_dir(target).is_ok_and(|mut listing| listing.next().is_none());
    if empty_dir {
        return Ok(());
    }
    if find_exact_worktree_entry(entries, target.to_string_lossy().as_ref()).is_some() {
        return Ok(());
    }
    Err(WorktreeError::DirectoryNotEmpty)
}

fn validate_branch_name(
    deps: &WorktreeDeps<'_>,
    cwd: &Path,
    branch: &str,
) -> Result<(), WorktreeError> {
    let output = deps
        .runner
        .run("git", &["check-ref-format", "--branch", branch], Some(cwd))
        .map_err(|_| WorktreeError::GitCommandFailed)?;
    if output.code == 0 {
        Ok(())
    } else {
        Err(WorktreeError::BranchNameInvalid)
    }
}

fn probe_head(deps: &WorktreeDeps<'_>, cwd: &Path) -> Result<RepoHead, WorktreeError> {
    let rev = deps
        .runner
        .run("git", &["rev-parse", "HEAD"], Some(cwd))
        .map_err(|_| WorktreeError::GitCommandFailed)?;
    if rev.code != 0 {
        return Ok(RepoHead::Unborn);
    }
    let sha = rev.stdout.trim().to_owned();
    let symbolic = deps
        .runner
        .run("git", &["symbolic-ref", "--quiet", "HEAD"], Some(cwd))
        .map_err(|_| WorktreeError::GitCommandFailed)?;
    if symbolic.code == 0 {
        Ok(RepoHead::OnBranch(symbolic.stdout.trim().to_owned()))
    } else {
        Ok(RepoHead::Detached { sha })
    }
}

// 第一层（本地分支复用）与第二层（origin 探测）的落地由后续任务承接，当前统一走第三层来源。
fn layer3_source(decision: &BranchDecision, from: Option<&str>) -> String {
    match decision {
        BranchDecision::NewFrom { source } => source.clone(),
        BranchDecision::UseLocal | BranchDecision::ProbeOrigin | BranchDecision::TrackOrigin => {
            from.map_or_else(|| "HEAD".to_owned(), str::to_owned)
        }
    }
}

fn map_decision_reject(reject: &DecisionReject) -> WorktreeError {
    match reject {
        DecisionReject::BranchCheckedOut => WorktreeError::BranchCheckedOut,
        DecisionReject::SourceMissing => WorktreeError::SourceBranchMissing,
        DecisionReject::Unborn => WorktreeError::UnbornRepository,
    }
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
