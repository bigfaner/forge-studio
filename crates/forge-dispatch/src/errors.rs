//! 调度域 typed 错误码。

use crate::events::Stream;

#[derive(Debug, thiserror::Error)]
pub enum DispatchError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("payload serialization failed: {0}")]
    PayloadJson(#[from] serde_json::Error),
    #[error(
        "slug constraint violated for stream `{0}`: schedule takes NULL, the other five streams take a non-empty slug"
    )]
    SlugConstraint(Stream),
    #[error("stored `{field}` value `{value}` is not in the closed vocabulary")]
    InvalidStoredValue { field: &'static str, value: String },
    #[error("service lock poisoned: internal state untrusted after panic, call rejected")]
    PoisonedLock,
}
