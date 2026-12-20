#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BugStatus {
    Open,
    Fixed,
    Unresolved,
    Closed,
}

impl BugStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Fixed => "fixed",
            Self::Unresolved => "unresolved",
            Self::Closed => "closed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseKind {
    NotABug,
    Duplicate,
    WontFix,
}

impl CloseKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotABug => "not-a-bug",
            Self::Duplicate => "duplicate",
            Self::WontFix => "wont-fix",
        }
    }
}

#[derive(Debug, Clone)]
pub struct BugRow {
    pub id: String,
    pub project_key: String,
    pub summary: String,
    pub bug_desc: String,
    pub trigger_desc: String,
    pub expected: String,
    pub actual: String,
    pub suspected: Option<String>,
    pub error_type: Option<String>,
    pub bug_status: BugStatus,
    pub commit_hash: Option<String>,
    pub worktree: Option<String>,
    pub branch: Option<String>,
    pub unresolved_reason: Option<String>,
    pub fix_approach: Option<String>,
    pub close_kind: Option<CloseKind>,
    pub close_reason: Option<String>,
    pub duplicate_of: Option<String>,
    pub source_task_id: Option<String>,
    pub recurrence_of: Option<String>,
    pub container_slug: Option<String>,
    pub report_session_id: Option<String>,
    pub fix_session_id: Option<String>,
    pub fixer: Option<String>,
    pub reporter: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct BugRevisionRow {
    pub bug_id: String,
    pub revised_at: String,
    pub revision_seq: i64,
    pub fields_changed_json: String,
    pub note: String,
    pub session_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ProjectRow {
    pub id: String,
    pub project_key: String,
    pub title: String,
    pub forge_dir: String,
    pub forge_dir_external: bool,
    pub worktree_dir: String,
    pub sort_order: Option<i64>,
    pub archived: bool,
    pub created_at: String,
    pub updated_at: String,
}
