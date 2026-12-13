//! 任务域 typed 错误码，错误码词表与参照对齐：
//! dsh-forge@91a4736d `plugins/task-loop/host/domain/tasks/errors.ts`。

#[derive(Debug, thiserror::Error)]
pub enum TaskError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("task not found: `{project_key}/{task_id}`")]
    TaskNotFound {
        project_key: String,
        task_id: String,
    },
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
}

impl TaskError {
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Sqlite(_) => "ERR_DB_ERROR",
            Self::TaskNotFound { .. } => "ERR_TASK_NOT_FOUND",
            Self::InvalidTransition { .. } => "ERR_INVALID_TRANSITION",
            Self::ReasonRequired => "ERR_REASON_REQUIRED",
            Self::ActionNotAllowed { .. } => "ERR_ACTION_NOT_ALLOWED",
            Self::InvalidStoredStatus(_) => "ERR_INVALID_STORED_STATUS",
            Self::TaskLocked { .. } => "ERR_TASK_LOCKED",
            Self::TaskInFlight(_) => "ERR_TASK_IN_FLIGHT",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TaskError;

    #[test]
    fn error_codes_are_stable_labels() {
        let cases: [(TaskError, &str); 8] = [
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
        ];
        for (error, code) in cases {
            assert_eq!(error.code(), code);
        }
    }
}
