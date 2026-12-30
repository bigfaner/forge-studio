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
    #[error("重排清单与当前编排链节点集合不一致")]
    ScheduleReorderMismatch,
    #[error("容器 `{slug}` 已在活跃执行队列 `{chain_id}` 中，禁止跨队列重复编组")]
    ScheduleSlugConflict { slug: String, chain_id: String },
    #[error("当前项目存在多条活跃执行队列，请显式指定 chain_id：{active_chains}")]
    ScheduleAmbiguous { active_chains: String },
    #[error(
        "越权处置动作——{0}（封闭五动作枚举 add-fix/expand-scope/wait-external/escalate/split-remainder 之外）"
    )]
    TriageActionInvalid(String),
    #[error("处置决策/报告不合格——{0}")]
    TriageDecisionInvalid(String),
    #[error("调用会话既非容器活跃驱动也非原 triage.requested 归属会话，拒绝提交")]
    TriageSessionMismatch,
    #[error("任务当前不处于处置待提交状态，拒绝提交")]
    TriageNotPending,
    #[error("处置提交已用尽 3 次上限，任务已标为待裁决（triage_over_limit）")]
    TriageAttemptsExceeded,
    #[error("wait-external 指向的外部容器不存在：{0}")]
    ExternalContainerNotFound(String),
    #[error("本会话没有活跃的 task-loop 绑定")]
    NotBound,
    #[error("结算后处理连接工厂打开库失败：{0}")]
    HookConnUnavailable(String),
    #[error("hook 派发对账失败：{0}")]
    DispatchReconciled(String),
    #[error("目录解析失败：{0}")]
    DirResolution(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

impl DispatchError {
    /// 错误码契约：程序分支只按 typed code 判断，不按 message 匹配。
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Sqlite(_) | Self::PayloadJson(_) | Self::Io(_) => "ERR_DISPATCH_INTERNAL",
            Self::Task(error) => error.code(),
            Self::SlugConstraint(_) => "ERR_DISPATCH_SLUG_CONSTRAINT",
            Self::InvalidStoredValue { .. } => "ERR_DISPATCH_INVALID_STORED_VALUE",
            Self::PoisonedLock => "ERR_MCP_LOCK_POISONED",
            Self::EmptyChain => "ERR_SCHEDULE_EMPTY",
            Self::ScheduleClosed => "ERR_SCHEDULE_CLOSED",
            Self::ReasonRequired => "ERR_REASON_REQUIRED",
            Self::SlugInvalid(_) => "ERR_CONTAINER_SLUG_INVALID",
            Self::ScheduleReorderMismatch => "ERR_SCHEDULE_REORDER_MISMATCH",
            Self::ScheduleSlugConflict { .. } => "ERR_SCHEDULE_SLUG_CONFLICT",
            Self::ScheduleAmbiguous { .. } => "ERR_SCHEDULE_AMBIGUOUS",
            Self::TriageActionInvalid(_) => "ERR_TRIAGE_ACTION_INVALID",
            Self::TriageDecisionInvalid(_) => "ERR_TRIAGE_REPORT_INVALID",
            Self::TriageSessionMismatch => "ERR_TRIAGE_SESSION_MISMATCH",
            Self::TriageNotPending => "ERR_TRIAGE_NOT_PENDING",
            Self::TriageAttemptsExceeded => "ERR_TRIAGE_ATTEMPTS_EXCEEDED",
            Self::ExternalContainerNotFound(_) => "ERR_EXTERNAL_CONTAINER_NOT_FOUND",
            Self::NotBound => "ERR_NOT_BOUND",
            Self::HookConnUnavailable(_) => "ERR_SETTLE_HOOK_CONN",
            Self::DispatchReconciled(_) => "ERR_DISPATCH_RECONCILE",
            Self::DirResolution(_) => "ERR_DIR_PATH_INVALID",
        }
    }
}
