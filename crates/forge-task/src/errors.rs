//! 任务域 typed 错误码，错误码词表与参照对齐：
//! dsh-forge@91a4736d `plugins/task-loop/host/domain/tasks/errors.ts`。

use crate::submit::DebtSpecViolation;

#[derive(Debug, thiserror::Error)]
pub enum TaskError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("task not found: `{project_key}/{task_id}`")]
    TaskNotFound {
        project_key: String,
        task_id: String,
    },
    #[error("no claimable task in container `{project_key}/{slug}`")]
    NoClaimableTask { project_key: String, slug: String },
    #[error("claim rejected by the caller-supplied predicate on `{project_key}/{slug}`")]
    ClaimPredicateRejected { project_key: String, slug: String },
    #[error("invalid transition `{from}` -> `{to}` on {face} face")]
    InvalidTransition {
        from: String,
        to: String,
        face: &'static str,
    },
    #[error("reason required")]
    ReasonRequired,
    #[error("action `{action}` is not allowed on program edge `{from}` -> `{to}`")]
    ActionNotAllowed {
        action: String,
        from: String,
        to: String,
    },
    #[error("unknown task status `{0}` in storage")]
    InvalidStoredStatus(String),
    #[error("task `{task_id}` is not editable in status `{status}`")]
    TaskLocked { task_id: String, status: String },
    #[error("task `{0}` currently has an in-flight worker")]
    TaskInFlight(String),
    #[error("container slug `{slug}` is invalid")]
    ContainerSlugInvalid { project_key: String, slug: String },
    #[error("task already exists: `{project_key}/{slug}/{local_id}`")]
    TaskExists {
        project_key: String,
        slug: String,
        local_id: String,
    },
    #[error("task `{task_id}` dependencies unmet: {}", fmt_unmet(unmet))]
    DependenciesUnmet {
        task_id: String,
        unmet: Vec<PrerequisiteUnmet>,
    },
    #[error("batch invalid: {} problem(s)", errors.len())]
    BatchInvalid {
        project_key: String,
        slug: String,
        errors: Vec<BatchItemError>,
    },
    #[error("summary required")]
    SummaryRequired,
    #[error("task `{task_id}` has acceptance criteria but the settlement carries no ac_results")]
    AcRequired { task_id: String },
    #[error("fix task `{task_id}` has acceptance criteria that were not settled via ac_results")]
    FixTaskAcRequired { task_id: String },
    #[error("ac_results criteria mismatch against the definition side: {detail}")]
    AcCriteriaMismatch { detail: String },
    #[error("ac_results criterion not met: {detail}")]
    AcNotMet { detail: String },
    #[error(
        "runtime evidence required for tiers: {}\n修法：最小形态：{}（骨架见 preflight）",
        fmt_list(faces),
        fmt_min_shape(faces)
    )]
    RuntimeEvidenceRequired { faces: Vec<String> },
    #[error(
        "evidence tier paths missing from artifacts: {}\n修法：把该路径同时加入 evidence.artifacts（骨架见 preflight）",
        fmt_list(paths)
    )]
    EvidenceTierNotInArtifacts { paths: Vec<String> },
    #[error("evidence artifacts missing from disk: {}", fmt_list(paths))]
    EvidenceArtifactMissing { paths: Vec<String> },
    #[error("checkout root unavailable for evidence artifacts")]
    EvidenceCheckoutRootUnavailable,
    #[error("commit hash required when changed files are declared")]
    DeliveryCommitRequired,
    #[error(
        "files top list must equal the group union minus removals: missing [{}], unexpected [{}]",
        fmt_list(missing),
        fmt_list(unexpected)
    )]
    FilesUnionMismatch {
        missing: Vec<String>,
        unexpected: Vec<String>,
    },
    #[error("evidence debt only open to e2e-observable tiers: {}", fmt_list(faces))]
    EvidenceDebtNotE2eObservable { faces: Vec<String> },
    #[error("evidence debt specs are not journey specs: {}", fmt_list(specs))]
    EvidenceDebtSpecNotE2e { specs: Vec<String> },
    #[error("checkout root unavailable for evidence debt specs")]
    EvidenceDebtCheckoutRootUnavailable,
    #[error(
        "evidence debt spec files invalid: {}",
        fmt_debt_violations(violations)
    )]
    EvidenceDebtSpecFileInvalid { violations: Vec<DebtSpecViolation> },
    #[error("tool args invalid: {detail}")]
    ToolArgsInvalid { detail: String },
    #[error("fix chain depth exceeded: new task at depth {depth} (limit {limit})")]
    ChainDepthExceeded { depth: u64, limit: u64 },
    #[error(
        "checkpoint already exists: {mark} on `{project_key}/{slug}` (milestone uniqueness key hit)"
    )]
    CheckpointAlreadyExists {
        project_key: String,
        slug: String,
        mark: String,
        wave_seq: Option<u32>,
    },
    #[error("wave_seq only applies to `review-wave-N`: `{mark}` must not carry a wave sequence")]
    CheckpointWaveSeqInvalid { mark: String },
    #[error("review_task_ac is restricted to the main agent; workers must not run ac review")]
    ReviewCallerForbidden,
    #[error("task `{task_id}` update rejected: {detail}")]
    UpdateFieldInvalid {
        task_id: String,
        code: &'static str,
        detail: String,
    },
    #[error("task `{task_id}` dependency change invalid: {detail}")]
    DependencyContractInvalid { task_id: String, detail: String },
    #[error("task `{task_id}` dependency cycle detected: {}", fmt_cycle(path))]
    CycleDetected { task_id: String, path: Vec<String> },
    #[error("task `{task_id}` fix source and chain depth are immutable")]
    FixFieldsImmutable { task_id: String },
    #[error("migration digest mismatch at version {version}")]
    MigrationDigestMismatch { version: u32 },
    #[error("schema version {found} is ahead of supported maximum {max}")]
    SchemaVersionAhead { found: u32, max: u32 },
    #[error("db open failed: {0}")]
    DbOpen(String),
    #[error("结算后处理诊断（结算已落账，不回滚）：{}", fmt_list(.diagnostics))]
    SettleHookDiagnostics { diagnostics: Vec<String> },
}

fn fmt_list(values: &[String]) -> String {
    values.join(", ")
}

fn fmt_min_shape(tiers: &[String]) -> String {
    crate::submit::expected_shape(tiers, 0)
        .min_evidence_json()
        .map_or_else(String::new, |value| value.to_string())
}

fn fmt_cycle(path: &[String]) -> String {
    path.join(" -> ")
}

fn fmt_debt_violations(violations: &[DebtSpecViolation]) -> String {
    violations
        .iter()
        .map(|v| format!("{} ({})", v.spec, v.reasons.join("+")))
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrerequisiteUnmet {
    pub slug: String,
    pub local_id: String,
    pub task_status: String,
}

/// 照 dsh-forge@91a4736d `state-machine.ts` 的 `SATISFYING_TASK_STATUSES`。
pub const SATISFYING_TASK_STATUSES: [&str; 2] = ["completed", "skipped"];

fn fmt_unmet(unmet: &[PrerequisiteUnmet]) -> String {
    unmet
        .iter()
        .map(|u| format!("{}/{} {}", u.slug, u.local_id, u.task_status))
        .collect::<Vec<_>>()
        .join("; ")
}

#[derive(Debug, Clone)]
pub struct BatchItemError {
    pub index: usize,
    pub field: &'static str,
    pub code: &'static str,
    pub message: String,
    pub fix_hint: &'static str,
}

impl TaskError {
    /// SQLite 约束兜底判定：仅按错误码与扩展码（UNIQUE）识别任务唯一键冲突；主键是随机 id，主键冲突不属任务已存在，上抛内部错误。
    /// 不读报错文本（SQLite 约束消息措辞不是契约）。
    #[must_use]
    pub fn is_task_exists_constraint(err: &rusqlite::Error) -> bool {
        let rusqlite::Error::SqliteFailure(ffi_err, _) = err else {
            return false;
        };
        if ffi_err.code != rusqlite::ffi::ErrorCode::ConstraintViolation {
            return false;
        }
        matches!(
            ffi_err.extended_code.get(),
            rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
        )
    }

    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Sqlite(_) => "ERR_DB_ERROR",
            Self::TaskNotFound { .. } => "ERR_TASK_NOT_FOUND",
            Self::NoClaimableTask { .. } => "ERR_NO_CLAIMABLE_TASK",
            Self::ClaimPredicateRejected { .. } => "ERR_CLAIM_PREDICATE_REJECTED",
            Self::InvalidTransition { .. } => "ERR_INVALID_TRANSITION",
            Self::ReasonRequired => "ERR_REASON_REQUIRED",
            Self::ActionNotAllowed { .. } => "ERR_ACTION_NOT_ALLOWED",
            Self::InvalidStoredStatus(_) => "ERR_INVALID_STORED_STATUS",
            Self::TaskLocked { .. } => "ERR_TASK_LOCKED",
            Self::TaskInFlight(_) => "ERR_TASK_IN_FLIGHT",
            Self::DependenciesUnmet { .. } => "ERR_DEPENDENCIES_UNMET",
            Self::ContainerSlugInvalid { .. } => "ERR_CONTAINER_SLUG_INVALID",
            Self::TaskExists { .. } => "ERR_TASK_EXISTS",
            Self::BatchInvalid { .. } => "ERR_BATCH_INVALID",
            Self::SummaryRequired => "ERR_SUMMARY_REQUIRED",
            Self::AcRequired { .. } => "ERR_AC_REQUIRED",
            Self::FixTaskAcRequired { .. } => "ERR_FIX_TASK_AC_REQUIRED",
            Self::AcCriteriaMismatch { .. } => "ERR_AC_CRITERIA_MISMATCH",
            Self::AcNotMet { .. } => "ERR_AC_NOT_MET",
            Self::RuntimeEvidenceRequired { .. } => "ERR_RUNTIME_EVIDENCE_REQUIRED",
            Self::EvidenceTierNotInArtifacts { .. } => "ERR_EVIDENCE_TIER_NOT_IN_ARTIFACTS",
            Self::EvidenceArtifactMissing { .. } => "ERR_EVIDENCE_ARTIFACT_MISSING",
            Self::EvidenceCheckoutRootUnavailable => "ERR_EVIDENCE_CHECKOUT_ROOT_UNAVAILABLE",
            Self::DeliveryCommitRequired => "ERR_DELIVERY_COMMIT_REQUIRED",
            Self::FilesUnionMismatch { .. } => "ERR_FILES_UNION_MISMATCH",
            Self::EvidenceDebtNotE2eObservable { .. } => "ERR_EVIDENCE_DEBT_NOT_E2E_OBSERVABLE",
            Self::EvidenceDebtSpecNotE2e { .. } => "ERR_EVIDENCE_DEBT_SPEC_NOT_E2E",
            Self::EvidenceDebtCheckoutRootUnavailable => {
                "ERR_EVIDENCE_DEBT_CHECKOUT_ROOT_UNAVAILABLE"
            }
            Self::EvidenceDebtSpecFileInvalid { .. } => "ERR_EVIDENCE_DEBT_SPEC_FILE_INVALID",
            Self::ToolArgsInvalid { .. } => "ERR_TOOL_ARGS_INVALID",
            Self::ChainDepthExceeded { .. } => "ERR_CHAIN_DEPTH_EXCEEDED",
            Self::CheckpointAlreadyExists { .. } => "ERR_CHECKPOINT_ALREADY_EXISTS",
            Self::CheckpointWaveSeqInvalid { .. } => "ERR_CHECKPOINT_WAVE_SEQ_INVALID",
            Self::UpdateFieldInvalid { code, .. } => code,
            Self::ReviewCallerForbidden => "ERR_REVIEW_CALLER_FORBIDDEN",
            Self::DependencyContractInvalid { .. } => "ERR_INPUT_CONTRACT",
            Self::CycleDetected { .. } => "ERR_CYCLE_DETECTED",
            Self::FixFieldsImmutable { .. } => "ERR_FIX_FIELDS_IMMUTABLE",
            Self::MigrationDigestMismatch { .. } => "ERR_DB_OPEN_DIGEST_MISMATCH",
            Self::SchemaVersionAhead { .. } => "ERR_DB_OPEN_VERSION_AHEAD",
            Self::DbOpen(_) => "ERR_DB_OPEN_IO",
            Self::SettleHookDiagnostics { .. } => "ERR_SETTLE_HOOK_DIAGNOSTICS",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TaskError;

    #[test]
    fn constraint_unique_maps_to_task_exists_primarykey_does_not() {
        let ffi = |extended_code: i32| {
            rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error {
                    code: rusqlite::ffi::ErrorCode::ConstraintViolation,
                    extended_code: std::num::NonZero::new(extended_code).unwrap(),
                },
                Some("UNIQUE constraint failed: task_tasks.slug, task_tasks.local_id".to_string()),
            )
        };
        assert!(TaskError::is_task_exists_constraint(&ffi(
            rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
        )));
        assert!(!TaskError::is_task_exists_constraint(&ffi(
            rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY
        )));
        assert!(!TaskError::is_task_exists_constraint(&ffi(
            rusqlite::ffi::SQLITE_CONSTRAINT_CHECK
        )));
        assert!(!TaskError::is_task_exists_constraint(
            &rusqlite::Error::QueryReturnedNoRows
        ));
    }

    #[test]
    fn error_codes_are_stable_labels() {
        let cases: [(TaskError, &str); 15] = [
            (
                TaskError::Sqlite(rusqlite::Error::QueryReturnedNoRows),
                "ERR_DB_ERROR",
            ),
            (
                TaskError::TaskNotFound {
                    project_key: "p".into(),
                    task_id: "t".into(),
                },
                "ERR_TASK_NOT_FOUND",
            ),
            (
                TaskError::InvalidTransition {
                    from: "pending".into(),
                    to: "skipped".into(),
                    face: "program",
                },
                "ERR_INVALID_TRANSITION",
            ),
            (TaskError::ReasonRequired, "ERR_REASON_REQUIRED"),
            (
                TaskError::ActionNotAllowed {
                    action: "claimTask".into(),
                    from: "pending".into(),
                    to: "blocked".into(),
                },
                "ERR_ACTION_NOT_ALLOWED",
            ),
            (
                TaskError::InvalidStoredStatus("weird".into()),
                "ERR_INVALID_STORED_STATUS",
            ),
            (
                TaskError::TaskLocked {
                    task_id: "t".into(),
                    status: "pending".into(),
                },
                "ERR_TASK_LOCKED",
            ),
            (TaskError::TaskInFlight("t".into()), "ERR_TASK_IN_FLIGHT"),
            (
                TaskError::DependenciesUnmet {
                    task_id: "t".into(),
                    unmet: Vec::new(),
                },
                "ERR_DEPENDENCIES_UNMET",
            ),
            (
                TaskError::ContainerSlugInvalid {
                    project_key: "p".into(),
                    slug: "fix-1".into(),
                },
                "ERR_CONTAINER_SLUG_INVALID",
            ),
            (
                TaskError::TaskExists {
                    project_key: "p".into(),
                    slug: "s".into(),
                    local_id: "1.1".into(),
                },
                "ERR_TASK_EXISTS",
            ),
            (
                TaskError::BatchInvalid {
                    project_key: "p".into(),
                    slug: "s".into(),
                    errors: Vec::new(),
                },
                "ERR_BATCH_INVALID",
            ),
            (TaskError::SummaryRequired, "ERR_SUMMARY_REQUIRED"),
            (
                TaskError::ToolArgsInvalid {
                    detail: "gate".into(),
                },
                "ERR_TOOL_ARGS_INVALID",
            ),
            (
                TaskError::ChainDepthExceeded { depth: 7, limit: 6 },
                "ERR_CHAIN_DEPTH_EXCEEDED",
            ),
        ];
        for (error, code) in cases {
            assert_eq!(error.code(), code);
        }
    }

    #[test]
    fn claim_predicate_rejection_has_its_own_code() {
        let error = TaskError::ClaimPredicateRejected {
            project_key: "p".into(),
            slug: "s".into(),
        };
        assert_eq!(error.code(), "ERR_CLAIM_PREDICATE_REJECTED");
    }
}
