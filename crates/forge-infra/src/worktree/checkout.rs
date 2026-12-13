use std::path::Path;

use super::decision::{BranchDecision, BranchFacts, DecisionReject, RepoHead, decide_branch};
use super::fetch::{fetch_prune_origin, origin_configured, ref_exists};
use super::paths::{effective_worktrees_root, resolve_target};
use super::{CheckoutOutcome, CheckoutRequest, WorktreeDeps, WorktreeDiagnostic, WorktreeError};
use crate::project_key::{
    WorktreeEntry, branch_short_name, find_enclosing_worktree_entry, parse_worktree_porcelain,
};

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
    let target = deps
        .canonicalize
        .canonical(Path::new(&entry.path))
        .map_err(|_| WorktreeError::NotAGitRepository)?;
    reject_dirty(deps, &target)?;
    validate_branch_name(deps, &target, request.branch)?;
    if branch_short_name(entry) == Some(request.branch) {
        return Ok(CheckoutOutcome {
            path: target,
            branch: request.branch.to_owned(),
            created_branch: false,
            diagnostics: Vec::new(),
        });
    }
    let head = probe_head(deps, &target)?;
    let local_exists = ref_exists(deps, &target, &format!("refs/heads/{}", request.branch))?;
    let decision = decide_branch(&BranchFacts {
        branch: request.branch,
        local_exists,
        local_checked_out_elsewhere: local_checked_out_elsewhere(&entries, request.branch),
        explicit_from: request.from,
        head: head.clone(),
    })
    .map_err(|reject| map_decision_reject(&reject))?;
    let diagnostics = Vec::new();
    match decision {
        BranchDecision::UseLocal => {
            run_switch(deps, &target, &["switch", request.branch])?;
            Ok(outcome(&target, request.branch, false, diagnostics))
        }
        BranchDecision::TrackOrigin => switch_tracking(deps, &target, request.branch, diagnostics),
        BranchDecision::ProbeOrigin => {
            switch_probe_origin(deps, &target, request, &head, diagnostics)
        }
        BranchDecision::NewFrom { .. } => switch_layer3(deps, &target, request, &head, diagnostics),
    }
}

fn switch_tracking(
    deps: &WorktreeDeps<'_>,
    target: &Path,
    branch: &str,
    diagnostics: Vec<WorktreeDiagnostic>,
) -> Result<CheckoutOutcome, WorktreeError> {
    let origin_ref = format!("origin/{branch}");
    let switch = run_switch(
        deps,
        target,
        &["switch", "--create", branch, "--track", &origin_ref],
    );
    if let Err(original) = switch {
        return Err(cleanup_new_branch(deps, target, branch, original));
    }
    Ok(outcome(target, branch, true, diagnostics))
}

fn switch_probe_origin(
    deps: &WorktreeDeps<'_>,
    target: &Path,
    request: &CheckoutRequest<'_>,
    head: &RepoHead,
    mut diagnostics: Vec<WorktreeDiagnostic>,
) -> Result<CheckoutOutcome, WorktreeError> {
    let origin_ref = format!("refs/remotes/origin/{}", request.branch);
    if origin_configured(deps, target)? {
        match fetch_prune_origin(deps, target) {
            Err(reason) => {
                diagnostics.push(WorktreeDiagnostic::FetchPruneFailed { reason });
            }
            Ok(()) if ref_exists(deps, target, &origin_ref)? => {
                return switch_tracking(deps, target, request.branch, diagnostics);
            }
            Ok(()) => {}
        }
    }
    switch_layer3(deps, target, request, head, diagnostics)
}

fn switch_layer3(
    deps: &WorktreeDeps<'_>,
    target: &Path,
    request: &CheckoutRequest<'_>,
    head: &RepoHead,
    diagnostics: Vec<WorktreeDiagnostic>,
) -> Result<CheckoutOutcome, WorktreeError> {
    if !(request.create || request.from.is_some()) {
        return Err(WorktreeError::BranchNotFound);
    }
    let source = match request.from {
        Some(explicit) => {
            verify_source(deps, target, explicit)?;
            explicit.to_owned()
        }
        None => default_source(head),
    };
    let switch = run_switch(
        deps,
        target,
        &["switch", "--create", request.branch, &source],
    );
    if let Err(original) = switch {
        return Err(cleanup_new_branch(deps, target, request.branch, original));
    }
    Ok(outcome(target, request.branch, true, diagnostics))
}

fn outcome(
    target: &Path,
    branch: &str,
    created_branch: bool,
    diagnostics: Vec<WorktreeDiagnostic>,
) -> CheckoutOutcome {
    CheckoutOutcome {
        path: target.to_path_buf(),
        branch: branch.to_owned(),
        created_branch,
        diagnostics,
    }
}

fn default_source(head: &RepoHead) -> String {
    match head {
        RepoHead::Detached { sha } => sha.clone(),
        RepoHead::OnBranch(_) | RepoHead::Unborn => "HEAD".to_owned(),
    }
}

fn verify_source(deps: &WorktreeDeps<'_>, cwd: &Path, source: &str) -> Result<(), WorktreeError> {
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

fn cleanup_new_branch(
    deps: &WorktreeDeps<'_>,
    target: &Path,
    branch: &str,
    original: WorktreeError,
) -> WorktreeError {
    let cleanup = match deps
        .runner
        .run("git", &["branch", "-D", branch], Some(target))
    {
        Ok(output) if output.code == 0 => None,
        Ok(output) => Some(super::git_failure_reason(
            &output.stderr,
            output.code,
            &["branch", "-D", branch],
        )),
        Err(error) => Some(super::git_spawn_reason(&error.message)),
    };
    let Some(cleanup) = cleanup else {
        return original;
    };
    let listing = deps
        .runner
        .run("git", &["branch", "--list", branch], Some(target))
        .is_ok_and(|output| output.code == 0 && !output.stdout.trim().is_empty());
    if !listing {
        return original;
    }
    append_cleanup_reason(original, branch, &cleanup)
}

fn append_cleanup_reason(original: WorktreeError, branch: &str, cleanup: &str) -> WorktreeError {
    match original {
        WorktreeError::GitCommandFailed { reason } => WorktreeError::GitCommandFailed {
            reason: format!("{reason}；新建分支 {branch} 清理失败：{cleanup}"),
        },
        other => other,
    }
}

fn run_switch(deps: &WorktreeDeps<'_>, cwd: &Path, args: &[&str]) -> Result<(), WorktreeError> {
    let output = deps.runner.run("git", args, Some(cwd)).map_err(|error| {
        WorktreeError::GitCommandFailed {
            reason: super::git_spawn_reason(&error.message),
        }
    })?;
    if output.code == 0 {
        Ok(())
    } else {
        Err(WorktreeError::GitCommandFailed {
            reason: super::git_failure_reason(&output.stderr, output.code, args),
        })
    }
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

fn reject_dirty(deps: &WorktreeDeps<'_>, target: &Path) -> Result<(), WorktreeError> {
    let args = ["status", "--porcelain"];
    let output = deps
        .runner
        .run("git", &args, Some(target))
        .map_err(|error| WorktreeError::GitCommandFailed {
            reason: super::git_spawn_reason(&error.message),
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

fn validate_branch_name(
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

fn probe_head(deps: &WorktreeDeps<'_>, cwd: &Path) -> Result<RepoHead, WorktreeError> {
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

fn local_checked_out_elsewhere(entries: &[WorktreeEntry], branch: &str) -> bool {
    let full_ref = format!("refs/heads/{branch}");
    entries
        .iter()
        .any(|entry| entry.branch.as_deref() == Some(full_ref.as_str()))
}

fn map_decision_reject(reject: &DecisionReject) -> WorktreeError {
    match reject {
        DecisionReject::BranchCheckedOut => WorktreeError::BranchCheckedOut,
        DecisionReject::SourceMissing => WorktreeError::SourceBranchMissing,
        DecisionReject::Unborn => WorktreeError::UnbornRepository,
    }
}
