#[derive(Debug, thiserror::Error)]
pub enum TaskError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

impl TaskError {
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Sqlite(_) => "ERR_DB_ERROR",
        }
    }
}
