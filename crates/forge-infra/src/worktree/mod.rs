use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::ports::{Canonicalize, CommandRunner};

pub mod completion;
pub mod create;
pub mod decision;
pub(crate) mod fetch;
pub mod include_paths;
pub mod paths;
mod shared;

pub use completion::{
    CompletionInputs, CompletionRole, collect_candidates, probe_completion_inputs,
};
pub use create::create;
pub use decision::{
    BranchDecision, BranchFacts, DecisionReject, OriginOutcome, RepoHead, decide_after_fetch,
    decide_branch,
};
pub use include_paths::validate_include_path;
pub use paths::{derive_default_worktree_path, effective_worktrees_root, resolve_target};

#[derive(Debug, Error)]
pub enum WorktreeError {
    #[error("worktree 名称非法：空、空白、绝对路径或含 .. 路径段")]
    WorktreeNameInvalid,
    #[error("分支名非法：git check-ref-format 拒绝")]
    BranchNameInvalid,
    #[error("目标分支已被其他 worktree 检出")]
    BranchCheckedOut,
    #[error("来源分支不存在")]
    SourceBranchMissing,
    #[error("仓库为无提交的 unborn 空仓")]
    UnbornRepository,
    #[error("目标目录已登记为其他分支或 detached 状态的 worktree")]
    WorktreePathConflict,
    #[error("目标目录非空且未登记为 worktree")]
    DirectoryNotEmpty,
    #[error("目标未在 worktree 清单中登记")]
    TargetNotRegistered,
    #[error("主检出受保护，禁止该操作")]
    MainCheckoutProtected,
    #[error("目标工作区存在未提交变更或未跟踪文件")]
    WorktreeDirty,
    #[error("分支不存在且未指定建分支来源")]
    BranchNotFound,
    #[error("分支未合入，安全删除被拒")]
    BranchNotMerged,
    #[error("includes 路径为绝对路径")]
    IncludePathAbsolute,
    #[error("includes 路径含 .. 路径段")]
    IncludePathTraversal,
    #[error("includes 指名路径在主检出中不存在")]
    IncludeSourceMissing,
    #[error("includes 指名路径为目录")]
    IncludeSourceDirectory,
    #[error("includes 路径经 canonicalize 后越出主检出根")]
    IncludeEscapeRoot,
    #[error("includes 文件拷贝失败")]
    IncludeCopyFailed,
    #[error("目标不在 git 仓库内")]
    NotAGitRepository,
    #[error("当前分支为 main/master 保护分支，禁止推送")]
    PushProtectedBranch,
    #[error("当前处于 detached HEAD，禁止推送")]
    PushDetached,
    #[error("git 子进程执行失败：{reason}")]
    GitCommandFailed { reason: String },
    #[error("创建失败（{original}），回滚自身也失败：{rollback}")]
    CreateRollbackFailed {
        original: Box<WorktreeError>,
        rollback: String,
    },
}

impl WorktreeError {
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::WorktreeNameInvalid => "ERR_WORKTREE_NAME_INVALID",
            Self::BranchNameInvalid => "ERR_BRANCH_NAME_INVALID",
            Self::BranchCheckedOut => "ERR_BRANCH_CHECKED_OUT",
            Self::SourceBranchMissing => "ERR_SOURCE_BRANCH_MISSING",
            Self::UnbornRepository => "ERR_UNBORN_REPOSITORY",
            Self::WorktreePathConflict => "ERR_WORKTREE_ALREADY_EXISTS",
            Self::DirectoryNotEmpty => "ERR_DIRECTORY_NOT_EMPTY",
            Self::TargetNotRegistered => "ERR_TARGET_NOT_REGISTERED",
            Self::MainCheckoutProtected => "ERR_MAIN_CHECKOUT_PROTECTED",
            Self::WorktreeDirty => "ERR_WORKTREE_DIRTY",
            Self::BranchNotFound => "ERR_BRANCH_NOT_FOUND",
            Self::BranchNotMerged => "ERR_BRANCH_NOT_MERGED",
            Self::IncludePathAbsolute => "ERR_INCLUDE_PATH_ABSOLUTE",
            Self::IncludePathTraversal => "ERR_INCLUDE_PATH_TRAVERSAL",
            Self::IncludeSourceMissing => "ERR_INCLUDE_SOURCE_MISSING",
            Self::IncludeSourceDirectory => "ERR_INCLUDE_SOURCE_DIRECTORY",
            Self::IncludeEscapeRoot => "ERR_INCLUDE_ESCAPE_ROOT",
            Self::IncludeCopyFailed => "ERR_INCLUDE_COPY_FAILED",
            Self::NotAGitRepository => "ERR_NOT_A_GIT_REPOSITORY",
            Self::PushProtectedBranch => "ERR_PUSH_PROTECTED_BRANCH",
            Self::PushDetached => "ERR_PUSH_DETACHED",
            Self::GitCommandFailed { .. } => "ERR_GIT_COMMAND_FAILED",
            Self::CreateRollbackFailed { .. } => "ERR_CREATE_ROLLBACK_FAILED",
        }
    }
}

const GIT_REASON_MAX_CHARS: usize = 400;

pub(crate) fn git_failure_reason(stderr: &str, code: i32, args: &[&str]) -> String {
    let trimmed = stderr.trim();
    if trimmed.is_empty() {
        truncate_reason(&format!("git {} 以退出码 {code} 失败", args.join(" ")))
    } else {
        truncate_reason(trimmed)
    }
}

pub(crate) fn git_spawn_reason(message: &str) -> String {
    truncate_reason(message.trim())
}

fn truncate_reason(text: &str) -> String {
    text.chars().take(GIT_REASON_MAX_CHARS).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeDiagnostic {
    FetchPruneFailed { reason: String },
    IdempotentIncludesIgnored { count: usize },
    RemoveDetachedBranchSkipped { branch: String },
    BranchStillCheckedOut { branch: String },
}

impl WorktreeDiagnostic {
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::FetchPruneFailed { .. } => "fetch_prune_failed",
            Self::IdempotentIncludesIgnored { .. } => "idempotent_includes_ignored",
            Self::RemoveDetachedBranchSkipped { .. } => "remove_detached_branch_skipped",
            Self::BranchStillCheckedOut { .. } => "branch_still_checked_out",
        }
    }
}

pub struct WorktreeDeps<'a> {
    pub runner: &'a dyn CommandRunner,
    pub canonicalize: &'a dyn Canonicalize,
}

impl std::fmt::Debug for WorktreeDeps<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorktreeDeps").finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct CreateRequest<'a> {
    pub cwd: &'a Path,
    pub name: &'a str,
    pub branch: Option<&'a str>,
    pub path: Option<&'a Path>,
    pub worktrees_root: Option<&'a Path>,
    pub from: Option<&'a str>,
    pub includes: &'a [String],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateOutcome {
    pub path: PathBuf,
    pub created: bool,
    pub diagnostics: Vec<WorktreeDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "list 契约字段全集：is_main/detached/bare/prunable 为 porcelain 状态位直传"
)]
pub struct WorktreeItem {
    pub name: Option<String>,
    pub path: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub is_main: bool,
    pub detached: bool,
    pub bare: bool,
    pub prunable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListOutcome {
    pub worktrees: Vec<WorktreeItem>,
}

#[derive(Debug)]
pub struct RemoveRequest<'a> {
    pub cwd: &'a Path,
    pub target: &'a str,
    pub worktrees_root: Option<&'a Path>,
    pub force: bool,
    pub delete_branch: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveOutcome {
    pub path: PathBuf,
    pub branch_deleted: bool,
    pub diagnostics: Vec<WorktreeDiagnostic>,
}

#[derive(Debug)]
pub struct CheckoutRequest<'a> {
    pub cwd: &'a Path,
    pub branch: &'a str,
    pub target: Option<&'a str>,
    pub worktrees_root: Option<&'a Path>,
    pub from: Option<&'a str>,
    pub create: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckoutOutcome {
    pub path: PathBuf,
    pub branch: String,
    pub created_branch: bool,
    pub diagnostics: Vec<WorktreeDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchState {
    On(String),
    Detached,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadCommit {
    Commit(String),
    Unborn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusReport {
    pub branch: BranchState,
    pub head: HeadCommit,
    pub uncommitted: Vec<String>,
    pub upstream: Option<String>,
    pub unpushed: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushOutcome {
    pub pushed: bool,
    pub remote: String,
    pub refspec: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_match_authority_table() {
        let cases: [(WorktreeError, &str); 23] = [
            (
                WorktreeError::WorktreeNameInvalid,
                "ERR_WORKTREE_NAME_INVALID",
            ),
            (WorktreeError::BranchNameInvalid, "ERR_BRANCH_NAME_INVALID"),
            (WorktreeError::BranchCheckedOut, "ERR_BRANCH_CHECKED_OUT"),
            (
                WorktreeError::SourceBranchMissing,
                "ERR_SOURCE_BRANCH_MISSING",
            ),
            (WorktreeError::UnbornRepository, "ERR_UNBORN_REPOSITORY"),
            (
                WorktreeError::WorktreePathConflict,
                "ERR_WORKTREE_ALREADY_EXISTS",
            ),
            (WorktreeError::DirectoryNotEmpty, "ERR_DIRECTORY_NOT_EMPTY"),
            (
                WorktreeError::TargetNotRegistered,
                "ERR_TARGET_NOT_REGISTERED",
            ),
            (
                WorktreeError::MainCheckoutProtected,
                "ERR_MAIN_CHECKOUT_PROTECTED",
            ),
            (WorktreeError::WorktreeDirty, "ERR_WORKTREE_DIRTY"),
            (WorktreeError::BranchNotFound, "ERR_BRANCH_NOT_FOUND"),
            (WorktreeError::BranchNotMerged, "ERR_BRANCH_NOT_MERGED"),
            (
                WorktreeError::IncludePathAbsolute,
                "ERR_INCLUDE_PATH_ABSOLUTE",
            ),
            (
                WorktreeError::IncludePathTraversal,
                "ERR_INCLUDE_PATH_TRAVERSAL",
            ),
            (
                WorktreeError::IncludeSourceMissing,
                "ERR_INCLUDE_SOURCE_MISSING",
            ),
            (
                WorktreeError::IncludeSourceDirectory,
                "ERR_INCLUDE_SOURCE_DIRECTORY",
            ),
            (WorktreeError::IncludeEscapeRoot, "ERR_INCLUDE_ESCAPE_ROOT"),
            (WorktreeError::IncludeCopyFailed, "ERR_INCLUDE_COPY_FAILED"),
            (WorktreeError::NotAGitRepository, "ERR_NOT_A_GIT_REPOSITORY"),
            (
                WorktreeError::PushProtectedBranch,
                "ERR_PUSH_PROTECTED_BRANCH",
            ),
            (WorktreeError::PushDetached, "ERR_PUSH_DETACHED"),
            (
                WorktreeError::GitCommandFailed {
                    reason: "fatal: injected".to_owned(),
                },
                "ERR_GIT_COMMAND_FAILED",
            ),
            (
                WorktreeError::CreateRollbackFailed {
                    original: Box::new(WorktreeError::IncludeSourceMissing),
                    rollback: "prune blocked".to_owned(),
                },
                "ERR_CREATE_ROLLBACK_FAILED",
            ),
        ];
        for (variant, code) in cases {
            assert_eq!(variant.code(), code);
        }
    }

    #[test]
    fn diagnostic_codes_are_snake_case() {
        let cases: [(WorktreeDiagnostic, &str); 4] = [
            (
                WorktreeDiagnostic::FetchPruneFailed {
                    reason: "offline".to_owned(),
                },
                "fetch_prune_failed",
            ),
            (
                WorktreeDiagnostic::IdempotentIncludesIgnored { count: 2 },
                "idempotent_includes_ignored",
            ),
            (
                WorktreeDiagnostic::RemoveDetachedBranchSkipped {
                    branch: "feature".to_owned(),
                },
                "remove_detached_branch_skipped",
            ),
            (
                WorktreeDiagnostic::BranchStillCheckedOut {
                    branch: "wt-occ".to_owned(),
                },
                "branch_still_checked_out",
            ),
        ];
        for (variant, code) in cases {
            assert_eq!(variant.code(), code);
        }
    }
}

pub mod checkout;
pub mod listing;
pub mod remove;

pub use checkout::checkout;
pub use listing::list;
pub use remove::remove;

pub mod push;
pub mod status;

pub use push::push;
pub use status::status;
