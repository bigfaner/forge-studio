//! 调度域 typed 错误码。

use crate::events::Stream;

#[derive(Debug, thiserror::Error)]
pub enum DispatchError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("task domain error: {0}")]
    Task(#[from] forge_task::errors::TaskError),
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
    #[error("编排链节点清单为空")]
    EmptyChain,
    #[error("编排链已关闭，本次操作不生效")]
    ScheduleClosed,
    #[error("停链原因必填")]
    ReasonRequired,
    #[error("容器 slug 非法：{0}")]
    SlugInvalid(String),
}

impl DispatchError {
    /// 错误码契约：程序分支只按 typed code 判断，不按 message 匹配。
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Sqlite(_) | Self::PayloadJson(_) => "ERR_DISPATCH_INTERNAL",
            Self::Task(error) => error.code(),
            Self::SlugConstraint(_) => "ERR_DISPATCH_SLUG_CONSTRAINT",
            Self::InvalidStoredValue { .. } => "ERR_DISPATCH_INVALID_STORED_VALUE",
            Self::PoisonedLock => "ERR_MCP_LOCK_POISONED",
            Self::EmptyChain => "ERR_SCHEDULE_EMPTY",
            Self::ScheduleClosed => "ERR_SCHEDULE_CLOSED",
            Self::ReasonRequired => "ERR_REASON_REQUIRED",
            Self::SlugInvalid(_) => "ERR_CONTAINER_SLUG_INVALID",
        }
    }
}
