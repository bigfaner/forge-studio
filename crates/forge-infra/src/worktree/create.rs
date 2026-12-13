use std::fs;
use std::path::{Path, PathBuf};

use super::decision::{BranchDecision, BranchFacts, DecisionReject, RepoHead, decide_branch};
use super::fetch::{fetch_prune_origin, origin_configured, ref_exists};
use super::include_paths::validate_include_path;
use super::paths::{derive_default_worktree_path, effective_worktrees_root};
use super::{CreateOutcome, CreateRequest, WorktreeDeps, WorktreeDiagnostic, WorktreeError};
use crate::project_key::{
    WorktreeEntry, branch_short_name, find_exact_worktree_entry, parse_worktree_porcelain,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BranchOwnership {
    ReuseExisting,
    NewLocal,
    NewTracking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetPreState {
    Absent,
    EmptyDir,
    Occupied,
}

struct AddPlan {
    args: Vec<String>,
    ownership: BranchOwnership,
}

struct AddContext<'a> {
    main_root: &'a Path,
    target_text: &'a str,
    branch: &'a str,
    head: &'a RepoHead,
    diagnostics: &'a mut Vec<WorktreeDiagnostic>,
}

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
    let pre_state = target_pre_state(&target);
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
    let mut ctx = AddContext {
        main_root: &main_root,
        target_text: &target_text,
        branch,
        head: &head,
        diagnostics: &mut diagnostics,
    };
    let plan = plan_add(deps, request, &mut ctx, &decision)?;
    if let Err(err) = run_git_argv(deps, Some(&main_root), &plan.args) {
        return Err(rollback_or_original(
            deps,
            &main_root,
            &target,
            pre_state,
            plan.ownership,
            branch,
            err,
        ));
    }
    if let Err(err) = copy_includes(deps, &main_root, &target, request.includes) {
        return Err(rollback_or_original(
            deps,
            &main_root,
            &target,
            pre_state,
            plan.ownership,
            branch,
            err,
        ));
    }
    Ok(CreateOutcome {
        path: target,
        created: true,
        diagnostics,
    })
}

fn plan_add(
    deps: &WorktreeDeps<'_>,
    request: &CreateRequest<'_>,
    ctx: &mut AddContext<'_>,
    decision: &BranchDecision,
) -> Result<AddPlan, WorktreeError> {
    match decision {
        BranchDecision::UseLocal => Ok(AddPlan {
            args: vec![
                "worktree".to_owned(),
                "add".to_owned(),
                ctx.target_text.to_owned(),
                ctx.branch.to_owned(),
            ],
            ownership: BranchOwnership::ReuseExisting,
        }),
        BranchDecision::TrackOrigin => Ok(track_plan(ctx.target_text, ctx.branch)),
        BranchDecision::ProbeOrigin => plan_probe_origin(deps, request, ctx),
        BranchDecision::NewFrom { source } => Ok(AddPlan {
            args: vec![
                "worktree".to_owned(),
                "add".to_owned(),
                "-b".to_owned(),
                ctx.branch.to_owned(),
                ctx.target_text.to_owned(),
                source.to_owned(),
            ],
            ownership: BranchOwnership::NewLocal,
        }),
    }
}

fn track_plan(target_text: &str, branch: &str) -> AddPlan {
    AddPlan {
        args: vec![
            "worktree".to_owned(),
            "add".to_owned(),
            "--track".to_owned(),
            "-b".to_owned(),
            branch.to_owned(),
            target_text.to_owned(),
            format!("origin/{branch}"),
        ],
        ownership: BranchOwnership::NewTracking,
    }
}

fn plan_probe_origin(
    deps: &WorktreeDeps<'_>,
    request: &CreateRequest<'_>,
    ctx: &mut AddContext<'_>,
) -> Result<AddPlan, WorktreeError> {
    if !origin_configured(deps, request.cwd)? {
        return layer3_plan(deps, ctx, request.from);
    }
    if let Err(reason) = fetch_prune_origin(deps, request.cwd) {
        ctx.diagnostics
            .push(WorktreeDiagnostic::FetchPruneFailed { reason });
        return layer3_plan(deps, ctx, request.from);
    }
    if ref_exists(
        deps,
        request.cwd,
        &format!("refs/remotes/origin/{}", ctx.branch),
    )? {
        return Ok(track_plan(ctx.target_text, ctx.branch));
    }
    layer3_plan(deps, ctx, request.from)
}

fn layer3_plan(
    deps: &WorktreeDeps<'_>,
    ctx: &mut AddContext<'_>,
    from: Option<&str>,
) -> Result<AddPlan, WorktreeError> {
    if let Some(explicit) = from {
        verify_source(deps, Some(ctx.main_root), explicit)?;
    }
    let source = layer3_source(ctx.head, from);
    Ok(AddPlan {
        args: vec![
            "worktree".to_owned(),
            "add".to_owned(),
            "-b".to_owned(),
            ctx.branch.to_owned(),
            ctx.target_text.to_owned(),
            source,
        ],
        ownership: BranchOwnership::NewLocal,
    })
}

fn copy_includes(
    deps: &WorktreeDeps<'_>,
    main_root: &Path,
    target: &Path,
    includes: &[String],
) -> Result<(), WorktreeError> {
    for relative in includes {
        validate_include_path(relative)?;
    }
    let mut sources = Vec::with_capacity(includes.len());
    for relative in includes {
        let source = main_root.join(relative);
        let canonical = deps
            .canonicalize
            .canonical(&source)
            .map_err(|_| WorktreeError::IncludeSourceMissing)?;
        if !canonical.starts_with(main_root) {
            return Err(WorktreeError::IncludeEscapeRoot);
        }
        if canonical.is_dir() {
            return Err(WorktreeError::IncludeSourceDirectory);
        }
        sources.push(source);
    }
    for (relative, source) in includes.iter().zip(sources) {
        let destination = target.join(relative);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(|_| WorktreeError::IncludeCopyFailed)?;
        }
        fs::copy(source, &destination).map_err(|_| WorktreeError::IncludeCopyFailed)?;
    }
    Ok(())
}

fn target_pre_state(target: &Path) -> TargetPreState {
    if !target.exists() {
        return TargetPreState::Absent;
    }
    let empty_dir = fs::read_dir(target).is_ok_and(|mut listing| listing.next().is_none());
    if empty_dir {
        TargetPreState::EmptyDir
    } else {
        TargetPreState::Occupied
    }
}

fn rollback_or_original(
    deps: &WorktreeDeps<'_>,
    main_root: &Path,
    target: &Path,
    pre_state: TargetPreState,
    ownership: BranchOwnership,
    branch: &str,
    original: WorktreeError,
) -> WorktreeError {
    if let Err(rollback) = rollback(deps, main_root, target, pre_state, ownership, branch) {
        return WorktreeError::CreateRollbackFailed {
            original: Box::new(original),
            rollback,
        };
    }
    original
}

fn rollback(
    deps: &WorktreeDeps<'_>,
    main_root: &Path,
    target: &Path,
    pre_state: TargetPreState,
    ownership: BranchOwnership,
    branch: &str,
) -> Result<(), String> {
    restore_target(target, pre_state).map_err(|()| "目标目录恢复失败".to_owned())?;
    run_step(deps, Some(main_root), &["worktree", "prune"])?;
    if ownership != BranchOwnership::ReuseExisting {
        delete_new_branch(deps, main_root, branch)?;
    }
    Ok(())
}

fn delete_new_branch(
    deps: &WorktreeDeps<'_>,
    main_root: &Path,
    branch: &str,
) -> Result<(), String> {
    if run_step(deps, Some(main_root), &["branch", "-D", branch]).is_ok() {
        return Ok(());
    }
    let listing = deps
        .runner
        .run("git", &["branch", "--list", branch], Some(main_root))
        .map_err(|error| super::git_spawn_reason(&error.message))?;
    if listing.code != 0 || listing.stdout.trim().is_empty() {
        Ok(())
    } else {
        Err(format!("分支 {branch} 删除失败"))
    }
}

fn restore_target(target: &Path, pre_state: TargetPreState) -> Result<(), ()> {
    match pre_state {
        TargetPreState::Absent => {
            if target.exists() {
                fs::remove_dir_all(target).map_err(|_| ())
            } else {
                Ok(())
            }
        }
        TargetPreState::EmptyDir => {
            fs::remove_dir_all(target).map_err(|_| ())?;
            fs::create_dir(target).map_err(|_| ())
        }
        TargetPreState::Occupied => Ok(()),
    }
}

fn run_step(deps: &WorktreeDeps<'_>, cwd: Option<&Path>, args: &[&str]) -> Result<(), String> {
    match deps.runner.run("git", args, cwd) {
        Ok(output) if output.code == 0 => Ok(()),
        Ok(output) => Err(super::git_failure_reason(&output.stderr, output.code, args)),
        Err(error) => Err(super::git_spawn_reason(&error.message)),
    }
}

fn verify_source(
    deps: &WorktreeDeps<'_>,
    cwd: Option<&Path>,
    source: &str,
) -> Result<(), WorktreeError> {
    let args = ["rev-parse", "--verify", source];
    let output =
        deps.runner
            .run("git", &args, cwd)
            .map_err(|error| WorktreeError::GitCommandFailed {
                reason: super::git_spawn_reason(&error.message),
            })?;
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

fn run_git_argv(
    deps: &WorktreeDeps<'_>,
    cwd: Option<&Path>,
    args: &[String],
) -> Result<(), WorktreeError> {
    let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = deps.runner.run("git", &borrowed, cwd).map_err(|error| {
        WorktreeError::GitCommandFailed {
            reason: super::git_spawn_reason(&error.message),
        }
    })?;
    if output.code == 0 {
        Ok(())
    } else {
        Err(WorktreeError::GitCommandFailed {
            reason: super::git_failure_reason(&output.stderr, output.code, &borrowed),
        })
    }
}
