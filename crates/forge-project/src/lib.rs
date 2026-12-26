pub mod commit_detail;
pub mod errors;
pub mod filter;
pub mod git;
pub mod migrations;
pub mod projects;
pub mod recurrence;
pub mod repos;
pub mod revision;
pub mod service;
pub mod suggestions;

pub use commit_detail::{
    ChangedFile, CommitDetail, CommitReadError, CommitSummary, FileStatus, read_commit,
    read_commit_summaries,
};
pub use forge_infra::ports::CommandRunner;
pub use git::{WorktreeEntry, list_worktree_entries};

pub use errors::ProjectError;
pub use filter::{BugCard, BugListPage, ListSort};
pub use projects::{
    CountsSource, ProjectCounters, ProjectPaths, ProjectSummary, list_projects, project_paths,
};
pub use repos::{BugRevisionRow, BugRow, BugStatus, CloseKind, ProjectRow};
pub use service::{
    BugChainContext, BugErrorTypeAggregate, BugOutcome, BugRevision, BugService, BugStats,
    BugStatsInput, GetBugResponse, ListBugsInput, RecordBugInput, RecordBugResult, RecurrenceSplit,
    ResolveBugInput, SessionContext, UpdateBugInput, bug_stats, get_bug, list_bugs,
};
