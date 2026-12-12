//! 规格域错误单源：typed 码制（`ERR_SPEC_*`），按码判断、不按 message 文案。

use std::fmt;

/// 错误码封闭集（参照 29 码按本切片裁剪）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecErrorCode {
    /// Spec 必含至少一个 Goal（含 Goal 标题缺失）。
    GoalsEmpty,
    /// AC 判据文本缺失。
    CriterionEmpty,
    /// tiers 越界值。
    TiersInvalid,
    /// slug 非法（空、含路径分隔符或 ..）。
    SlugInvalid,
    /// slug 重复。
    DuplicateSlug,
    /// 文档路径已被占用。
    DuplicateDocPath,
    /// 挂链 milestone 缺席。
    MilestoneUnknown,
    /// 挂链 milestone 不属于同一项目。
    MilestoneProjectMismatch,
    /// spec 缺席。
    NotFound,
    /// 冻结态（completed / discarded）写面拒绝。
    ArchivedFrozen,
    /// roadmap 缺席。
    RoadmapUnknown,
    /// AC 条目结构非法。
    AcInvalid,
    /// 非法状态流转。
    IllegalTransition,
    /// 须理由边缺理由。
    RejectNoteRequired,
    /// 非法操作者通道。
    ActorInvalid,
    /// 文档路径非法（非相对、含 .. 段、含盘符或根锚）。
    DocPathInvalid,
    /// 文档写盘失败。
    DocWrite,
    /// 库级写失败。
    DbWrite,
}

impl SpecErrorCode {
    /// 码字符串（与参照 `ERR_SPEC_*` 命名逐字一致）。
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

/// 规格域 typed 错误：code 是唯一判据，message 仅人读。
#[derive(Debug, thiserror::Error)]
#[error("[{code}] {message}")]
pub struct SpecError {
    /// 错误码（唯一判据）。
    pub code: SpecErrorCode,
    /// 人读消息。
    pub message: String,
}

impl SpecError {
    /// 构造指定码与消息的错误。
    #[must_use]
    pub fn new(code: SpecErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}
