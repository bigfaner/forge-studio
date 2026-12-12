use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecErrorCode {
    GoalsEmpty,
    CriterionEmpty,
    TiersInvalid,
    SlugInvalid,
    DuplicateSlug,
    DuplicateDocPath,
    MilestoneUnknown,
    MilestoneProjectMismatch,
    NotFound,
    ArchivedFrozen,
    RoadmapUnknown,
    AcInvalid,
    IllegalTransition,
    RejectNoteRequired,
    ActorInvalid,
    DocPathInvalid,
    DocWrite,
    DbWrite,
}

impl SpecErrorCode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GoalsEmpty => "ERR_SPEC_GOALS_EMPTY",
            Self::CriterionEmpty => "ERR_SPEC_CRITERION_EMPTY",
            Self::TiersInvalid => "ERR_SPEC_TIERS_INVALID",
            Self::SlugInvalid => "ERR_SPEC_SLUG_INVALID",
            Self::DuplicateSlug => "ERR_SPEC_DUPLICATE_SLUG",
            Self::DuplicateDocPath => "ERR_SPEC_DUPLICATE_DOC_PATH",
            Self::MilestoneUnknown => "ERR_SPEC_MILESTONE_UNKNOWN",
            Self::MilestoneProjectMismatch => "ERR_SPEC_MILESTONE_PROJECT_MISMATCH",
            Self::NotFound => "ERR_SPEC_NOT_FOUND",
            Self::ArchivedFrozen => "ERR_SPEC_ARCHIVED_FROZEN",
            Self::RoadmapUnknown => "ERR_SPEC_ROADMAP_UNKNOWN",
            Self::AcInvalid => "ERR_SPEC_AC_INVALID",
            Self::IllegalTransition => "ERR_SPEC_ILLEGAL_TRANSITION",
            Self::RejectNoteRequired => "ERR_SPEC_REJECT_NOTE_REQUIRED",
            Self::ActorInvalid => "ERR_SPEC_ACTOR_INVALID",
            Self::DocPathInvalid => "ERR_SPEC_DOC_PATH_INVALID",
            Self::DocWrite => "ERR_SPEC_DOC_WRITE",
            Self::DbWrite => "ERR_SPEC_DB_WRITE",
        }
    }
}

impl fmt::Display for SpecErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// `code` 为唯一判据，调用方按码分支而非匹配 `message`。
#[derive(Debug, thiserror::Error)]
#[error("[{code}] {message}")]
pub struct SpecError {
    pub code: SpecErrorCode,
    pub message: String,
}

impl SpecError {
    #[must_use]
    pub fn new(code: SpecErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}
