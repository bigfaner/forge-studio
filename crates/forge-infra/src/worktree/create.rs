use std::fs;
use std::path::{Path, PathBuf};

use super::decision::{BranchDecision, BranchFacts, DecisionReject, RepoHead, decide_branch};
use super::fetch::{fetch_prune_origin, origin_configured, ref_exists};
use super::paths::{derive_default_worktree_path, effective_worktrees_root};
use super::{CreateOutcome, CreateRequest, WorktreeDeps, WorktreeDiagnostic, WorktreeError};
use crate::project_key::{
    WorktreeEntry, branch_short_name, find_exact_worktree_entry, parse_worktree_porcelain,
};

pub fn create(
    deps: &WorktreeDeps<'_>,
    request: &CreateRequest<'_>,
) -> Result<CreateOutcome, WorktreeError> {
    let entries = list_worktrees(deps, request.cwd)?;
    let main_root = main_checkout_root(deps, &entries)?;
    let branch = request.branch.unwrap_or(request.name);
    let target = resolve_target_path(&main_root, request)?;
    if let Some(idempotent) = idempotent_or_conflict(&target, &entries, branch, request.includes) {
        return idempotent;
    }
    reject_non_empty_unregistered(&target, &entries)?;
    validate_branch_name(deps, request.cwd, branch)?;
    let head = probe_head(deps, request.cwd)?;
    let local_exists = ref_exists(deps, request.cwd, &format!("refs/heads/{branch}"))?;
    let decision = decide_branch(&BranchFacts {
        branch,
        local_exists,
        local_checked_out_elsewhere: local_checked_out_elsewhere(&entries, branch),
        explicit_from: request.from,
        head: head.clone(),
    })
    .map_err(|reject| map_decision_reject(&reject))?;
    let target_text = target.to_string_lossy().into_owned();
    let mut diagnostics = Vec::new();
    match decision {
        BranchDecision::UseLocal => {
            run_git(
                deps,
                Some(&main_root),
                &["worktree", "add", &target_text, branch],
            )?;
        }
        BranchDecision::ProbeOrigin => {
            execute_probe_origin(
                deps,
                request,
                &main_root,
                &target_text,
                branch,
                &head,
                &mut diagnostics,
            )?;
        }
        BranchDecision::TrackOrigin => {
            run_git(
                deps,
                Some(&main_root),
                &[
                    "worktree",
                    "add",
                    "--track",
                    "-b",
                    branch,
                    &target_text,
                    &format!("origin/{branch}"),
                ],
            )?;
        }
        BranchDecision::NewFrom { source } => {
            run_git(
                deps,
                Some(&main_root),
                &["worktree", "add", "-b", branch, &target_text, &source],
            )?;
        }
    }
    Ok(CreateOutcome {
        path: target,
        created: true,
        diagnostics,
    })
}

fn execute_probe_origin(
    deps: &WorktreeDeps<'_>,
    request: &CreateRequest<'_>,
    main_root: &Path,
    target_text: &str,
    branch: &str,
    head: &RepoHead,
    diagnostics: &mut Vec<WorktreeDiagnostic>,
) -> Result<(), WorktreeError> {
    if !origin_configured(deps, request.cwd)? {
        return execute_layer3(deps, main_root, target_text, branch, head, request.from);
    }
    if let Err(reason) = fetch_prune_origin(deps, request.cwd) {
        diagnostics.push(WorktreeDiagnostic::FetchPruneFailed { reason });
        return execute_layer3(deps, main_root, target_text, branch, head, request.from);
    }
    if ref_exists(deps, request.cwd, &format!("refs/remotes/origin/{branch}"))? {
        run_git(
            deps,
            Some(main_root),
            &[
                "worktree",
                "add",
                "--track",
                "-b",
                branch,
                target_text,
                &format!("origin/{branch}"),
            ],
        )?;
        return Ok(());
    }
    execute_layer3(deps, main_root, target_text, branch, head, request.from)
}

fn execute_layer3(
    deps: &WorktreeDeps<'_>,
    main_root: &Path,
    target_text: &str,
    branch: &str,
    head: &RepoHead,
    from: Option<&str>,
) -> Result<(), WorktreeError> {
    let source = layer3_source(head, from);
    if let Some(explicit) = from {
        verify_source(deps, Some(main_root), explicit)?;
    }
    run_git(
        deps,
        Some(main_root),
        &["worktree", "add", "-b", branch, target_text, &source],
    )?;
    Ok(())
}

fn verify_source(
    deps: &WorktreeDeps<'_>,
    cwd: Option<&Path>,
    source: &str,
) -> Result<(), WorktreeError> {
    let output = deps
        .runner
        .run("git", &["rev-parse", "--verify", source], cwd)
        .map_err(|_| WorktreeError::GitCommandFailed)?;
    if output.code == 0 {
        Ok(())
    } else {
        Err(WorktreeError::SourceBranchMissing)
    }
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

fn idempotent_or_conflict(
    target: &Path,
    entries: &[WorktreeEntry],
    branch: &str,
    includes: &[String],
) -> Option<Result<CreateOutcome, WorktreeError>> {
    let entry = find_exact_worktree_entry(entries, target.to_string_lossy().as_ref())?;
    if entry.detached || branch_short_name(entry) != Some(branch) {
        return Some(Err(WorktreeError::WorktreePathConflict));
    }
    let mut diagnostics = Vec::new();
    if !includes.is_empty() {
        diagnostics.push(WorktreeDiagnostic::IdempotentIncludesIgnored {
            count: includes.len(),
        });
    }
    Some(Ok(CreateOutcome {
        path: target.to_path_buf(),
        created: false,
        diagnostics,
    }))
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

fn local_checked_out_elsewhere(entries: &[WorktreeEntry], branch: &str) -> bool {
    let full_ref = format!("refs/heads/{branch}");
    entries
        .iter()
        .any(|entry| entry.branch.as_deref() == Some(full_ref.as_str()))
}

fn layer3_source(head: &RepoHead, from: Option<&str>) -> String {
    match from {
        Some(source) => source.to_owned(),
        None => match head {
            RepoHead::Detached { sha } => sha.clone(),
            RepoHead::OnBranch(_) | RepoHead::Unborn => "HEAD".to_owned(),
        },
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
