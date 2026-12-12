#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("foreign keys unavailable")]
    ForeignKeysUnavailable,
    #[error("pragma {name} was not applied")]
    PragmaUnapplied { name: &'static str },
    #[error("migration digest mismatch at version {version}")]
    DigestMismatch {
        version: u32,
        expected: String,
        found: String,
    },
    #[error("schema version {found} is ahead of supported maximum {max}")]
    VersionAhead { found: u32, max: u32 },
    #[error("backup before migration failed: {0}")]
    Backup(String),
}
