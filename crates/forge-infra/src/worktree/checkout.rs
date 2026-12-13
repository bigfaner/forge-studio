use std::path::Path;

use super::decision::{BranchDecision, BranchFacts, RepoHead, decide_after_fetch, decide_branch};
use super::fetch::{fetch_prune_origin, origin_configured, ref_exists};
use super::shared::{
    layer3_source, list_entries, local_checked_out_elsewhere, locate_target, map_decision_reject,
    probe_head, validate_branch_name, verify_source,
};
use super::{CheckoutOutcome, CheckoutRequest, WorktreeDeps, WorktreeDiagnostic, WorktreeError};
use crate::project_key::branch_short_name;

pub fn checkout(
    deps: &WorktreeDeps<'_>,
    request: &CheckoutRequest<'_>,
) -> Result<CheckoutOutcome, WorktreeError> {
    let entries = list_entries(deps, request.cwd)?;
    let entry = locate_target(
        deps,
        &entries,
        request.worktrees_root,
        request.target,
        request.cwd,
        WorktreeError::TargetNotRegistered,
    )?;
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
    dispatch_switch(deps, &target, request, &head, decision, Vec::new())
}

fn dispatch_switch(
    deps: &WorktreeDeps<'_>,
    target: &Path,
    request: &CheckoutRequest<'_>,
    head: &RepoHead,
    decision: BranchDecision,
    mut diagnostics: Vec<WorktreeDiagnostic>,
) -> Result<CheckoutOutcome, WorktreeError> {
    match decision {
        BranchDecision::UseLocal => {
            run_switch(deps, target, &["switch", request.branch])?;
            Ok(outcome(target, request.branch, false, diagnostics))
        }
        BranchDecision::TrackOrigin => switch_tracking(deps, target, request.branch, diagnostics),
        BranchDecision::NewFrom { source } => {
            switch_new_branch(deps, target, request, &source, diagnostics)
        }
        BranchDecision::ProbeOrigin => {
            let resolved = probe_switch_decision(deps, target, request, head, &mut diagnostics)?;
            dispatch_switch(deps, target, request, head, resolved, diagnostics)
        }
    }
}

fn probe_switch_decision(
    deps: &WorktreeDeps<'_>,
    target: &Path,
    request: &CheckoutRequest<'_>,
    head: &RepoHead,
    diagnostics: &mut Vec<WorktreeDiagnostic>,
) -> Result<BranchDecision, WorktreeError> {
    if origin_configured(deps, target)? {
        if let Err(reason) = fetch_prune_origin(deps, target) {
            diagnostics.push(WorktreeDiagnostic::FetchPruneFailed { reason });
            return Ok(layer3_fallback(head, request.from));
        }
        let origin_ref = format!("refs/remotes/origin/{}", request.branch);
        let exists = ref_exists(deps, target, &origin_ref)?;
        return decide_after_fetch(exists, layer3_fallback(head, request.from))
            .map_err(|reject| map_decision_reject(&reject));
    }
    Ok(layer3_fallback(head, request.from))
}

fn layer3_fallback(head: &RepoHead, from: Option<&str>) -> BranchDecision {
    BranchDecision::NewFrom {
        source: layer3_source(head, from),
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

fn switch_new_branch(
    deps: &WorktreeDeps<'_>,
    target: &Path,
    request: &CheckoutRequest<'_>,
    source: &str,
    diagnostics: Vec<WorktreeDiagnostic>,
) -> Result<CheckoutOutcome, WorktreeError> {
    if !(request.create || request.from.is_some()) {
        return Err(WorktreeError::BranchNotFound);
    }
    if let Some(explicit) = request.from {
        verify_source(deps, target, explicit)?;
    }
    let switch = run_switch(
        deps,
        target,
        &["switch", "--create", request.branch, source],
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
