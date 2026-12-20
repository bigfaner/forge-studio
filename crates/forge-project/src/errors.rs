#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("sqlite busy: {0}")]
    Busy(rusqlite::Error),
    #[error("db open failed: {0}")]
    DbOpen(String),
    #[error("connection lock poisoned: previous panic left the shared connection untrusted")]
    LockPoisoned,
    #[error("project `{project_key}` does not exist")]
    ProjectKeyMissing { project_key: String },
    #[error("migration digest mismatch at version {version}")]
    MigrationDigestMismatch { version: u32 },
    #[error("schema version {found} is ahead of supported maximum {max}")]
    SchemaVersionAhead { found: u32, max: u32 },
    #[error("bug not found: `{bug_id}`")]
    BugNotFound { bug_id: String },
    #[error("bug `{bug_id}` is not editable in status `{status}`")]
    BugNotOpen { bug_id: String, status: String },
    #[error("summary exceeds {max} chars")]
    BugSummaryTooLong { max: usize },
    #[error("required field `{field}` is missing or empty")]
    BugRequiredFieldMissing { field: &'static str },
    #[error("`{field}` is not a valid bug reference: `{value}`")]
    BugRefInvalid { field: &'static str, value: String },
    #[error("recurrence target `{bug_id}` does not exist")]
    RecurrenceTargetMissing { bug_id: String },
    #[error("recurrence target `{bug_id}` is already closed")]
    RecurrenceTargetClosed { bug_id: String },
    #[error("recurrence target must not be the bug itself")]
    RecurrenceSelfRef,
    #[error("recurrence chain cycle detected: {path}")]
    RecurrenceCycle { path: String },
    #[error("commit hash `{0}` is not a 40-char lowercase hex hash")]
    CommitHashInvalid(String),
    #[error("resolution of `{outcome}` requires field `{field}`")]
    ResolutionFieldMissing {
        outcome: String,
        field: &'static str,
    },
    #[error("duplicate target `{bug_id}` does not exist")]
    DuplicateTargetMissing { bug_id: String },
    #[error("duplicate target `{bug_id}` is already closed")]
    DuplicateTargetClosed { bug_id: String },
    #[error("duplicate target must not be the bug itself")]
    DuplicateSelfRef,
    #[error("field `{field}` does not belong to resolution outcome `{outcome}`")]
    ResolutionFieldConflict {
        outcome: String,
        field: &'static str,
    },
    #[error("json serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

impl ProjectError {
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Sqlite(_) => "ERR_DB_ERROR",
            Self::Busy(_) => "ERR_DB_BUSY",
            Self::DbOpen(_) => "ERR_DB_OPEN_IO",
            Self::LockPoisoned => "ERR_DB_LOCK_POISONED",
            Self::ProjectKeyMissing { .. } => "ERR_PROJECT_KEY_MISSING",
            Self::MigrationDigestMismatch { .. } => "ERR_DB_OPEN_DIGEST_MISMATCH",
            Self::SchemaVersionAhead { .. } => "ERR_DB_OPEN_VERSION_AHEAD",
            Self::BugNotFound { .. } => "ERR_BUG_NOT_FOUND",
            Self::BugNotOpen { .. } => "ERR_BUG_NOT_OPEN",
            Self::BugSummaryTooLong { .. } => "ERR_BUG_SUMMARY_TOO_LONG",
            Self::BugRequiredFieldMissing { .. } => "ERR_BUG_REQUIRED_FIELD_MISSING",
            Self::BugRefInvalid { .. } => "ERR_BUG_ID_INVALID",
            Self::RecurrenceTargetMissing { .. } => "ERR_BUG_RECURRENCE_TARGET_MISSING",
            Self::RecurrenceTargetClosed { .. } => "ERR_BUG_RECURRENCE_TARGET_CLOSED",
            Self::RecurrenceSelfRef => "ERR_BUG_RECURRENCE_SELF_REF",
            Self::RecurrenceCycle { .. } => "ERR_BUG_RECURRENCE_CYCLE",
            Self::CommitHashInvalid(_) => "ERR_BUG_COMMIT_HASH_INVALID",
            Self::ResolutionFieldMissing { .. } => "ERR_BUG_RESOLUTION_FIELD_MISSING",
            Self::DuplicateTargetMissing { .. } => "ERR_BUG_DUPLICATE_TARGET_MISSING",
            Self::DuplicateTargetClosed { .. } => "ERR_BUG_DUPLICATE_TARGET_CLOSED",
            Self::DuplicateSelfRef => "ERR_BUG_DUPLICATE_SELF_REF",
            Self::ResolutionFieldConflict { .. } => "ERR_BUG_RESOLUTION_FIELD_CONFLICT",
            Self::Json(_) => "ERR_JSON_SERIALIZATION",
        }
    }
}
