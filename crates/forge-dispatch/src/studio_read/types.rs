//! studio_read typed 契约：入参、返回体与 typed 错误码。
//!
//! 入参一律 typed 结构体，JSON 边界 `deny_unknown_fields`；未知字段、
//! 非法枚举与坏字段分别给出 typed 码，不静默忽略、不回退全量。

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::error::Category;

pub use forge_project::ProjectPaths;
pub type HistoryRow = forge_spec::service::ProjectTransitionRow;

/// 首页 Bug 卡的本地投影：字段镜像 bug 台账 `BugRow` 全量，
/// 实现切片直读共享库 bug 表产出（forge-dispatch 无 forge-project 边）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BugCard {
    pub id: String,
    pub project_key: String,
    pub summary: String,
    pub bug_desc: String,
    pub trigger_desc: String,
    pub expected: String,
    pub actual: String,
    pub suspected: Option<String>,
    pub error_type: Option<String>,
    pub bug_status: String,
    pub commit_hash: Option<String>,
    pub worktree: Option<String>,
    pub branch: Option<String>,
    pub unresolved_reason: Option<String>,
    pub fix_approach: Option<String>,
    pub close_kind: Option<String>,
    pub close_reason: Option<String>,
    pub duplicate_of: Option<String>,
    pub source_task_id: Option<String>,
    pub recurrence_of: Option<String>,
    pub container_slug: Option<String>,
    pub report_session_id: Option<String>,
    pub fix_session_id: Option<String>,
    pub fixer: Option<String>,
    pub reporter: String,
    pub created_at: String,
    pub updated_at: String,
}

pub trait StudioReadInput: DeserializeOwned {
    const NAME: &'static str;
}

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("input `{on}`: unknown field — {detail}")]
    UnknownField { on: &'static str, detail: String },
    #[error("input `{on}`: value outside the closed vocabulary — {detail}")]
    InvalidEnum { on: &'static str, detail: String },
    #[error("input `{on}`: invalid field — {detail}")]
    InvalidField { on: &'static str, detail: String },
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

impl ReadError {
    /// 错误码契约：程序分支只按 typed code 判断，不按 message 匹配。
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownField { .. } => "ERR_STUDIO_READ_UNKNOWN_FIELD",
            Self::InvalidEnum { .. } => "ERR_STUDIO_READ_INVALID_ENUM",
            Self::InvalidField { .. } => "ERR_STUDIO_READ_INPUT_INVALID",
            Self::Sqlite(_) => "ERR_STUDIO_READ_INTERNAL",
        }
    }
}

pub fn parse_input<T: StudioReadInput>(json: &str) -> Result<T, ReadError> {
    serde_json::from_str::<T>(json).map_err(|error| {
        let on = T::NAME;
        let detail = error.to_string();
        match error.classify() {
            Category::Data => {
                // serde_json 对数据类错误无结构化分类，按其稳定的 display
                // 前缀分派（第三方错误映射，非我方错误码的 message 分支）。
                if detail.starts_with("unknown field") {
                    ReadError::UnknownField { on, detail }
                } else if detail.starts_with("unknown variant") {
                    ReadError::InvalidEnum { on, detail }
                } else {
                    ReadError::InvalidField { on, detail }
                }
            }
            Category::Syntax | Category::Eof | Category::Io => {
                ReadError::InvalidField { on, detail }
            }
        }
    })
}

macro_rules! studio_input {
    ($(#[$doc:meta])* $name:ident { $($(#[$field_doc:meta])* $field:ident : $ty:ty),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $name {
            $($(#[$field_doc])* pub $field: $ty,)+
        }

        impl StudioReadInput for $name {
            const NAME: &'static str = stringify!($name);
        }
    };
}

studio_input! {
    /// api-usage §1.1：壳与全局状态（全项目求和的徽标口径）。
    ShellStatusInput {
        project_keys: Vec<String>,
    }
}

studio_input! {
    /// api-usage §2.1：概览页 KPI。
    OverviewInput {
        project_key: String,
    }
}

studio_input! {
    /// api-usage §2.7：规格进度列表；`milestone_id` 为 None 时跨全部里程碑。
    SpecCardsInput {
        project_key: String,
        milestone_id: Option<String>,
        offset: u64,
        limit: u64,
    }
}

studio_input! {
    /// api-usage §3.1：左树一次拉全树。
    ProjectTreeInput {
        project_key: String,
    }
}

studio_input! {
    /// api-usage §4.1：Roadmap 透视。
    RoadmapXrayInput {
        roadmap_slug: String,
    }
}

studio_input! {
    /// api-usage §4.2：单里程碑视图。
    MilestoneViewInput {
        milestone_id: String,
    }
}

studio_input! {
    /// api-usage §5.1：规格详情卡。
    SpecDetailInput {
        slug: String,
    }
}

studio_input! {
    /// api-usage §5.2：任务详情卡（点开任务弹窗时调用）。
    TaskDetailCardInput {
        slug: String,
        local_id: String,
    }
}

studio_input! {
    /// api-usage §2.3：进行中工人分段（与概览共用的项目入参）。
    ProjectInput {
        project_key: String,
    }
}

studio_input! {
    /// api-usage §2.4：右栏工人态。
    WorkerDetailInput {
        session_id: String,
    }
}

studio_input! {
    /// api-usage §2.5：进行中「尝试」分段。
    AttemptPageInput {
        project_key: String,
        offset: u64,
        limit: u64,
    }
}

studio_input! {
    /// api-usage §6：Bug 台账三图聚合（内核 `bug_stats` 投影）。
    BugStatsInput {
        project_key: String,
        status: Vec<String>,
        search: Option<String>,
        error_types: Vec<String>,
        recurrence_only: Option<bool>,
    }
}

studio_input! {
    /// api-usage §6：Bug 全表分页；`sort` 只收 `active` / `created`。
    ListBugsInput {
        project_key: String,
        status: Vec<String>,
        search: Option<String>,
        error_types: Vec<String>,
        recurrence_only: Option<bool>,
        sort: BugSort,
        offset: u64,
        limit: Option<u64>,
    }
}

studio_input! {
    /// api-usage §6：Bug 详情（按需点开时调用）。
    BugIdInput {
        bug_id: String,
    }
}

/// Bug 全表排序：未闭环在前（active）或新建在前（created）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BugSort {
    Active,
    Created,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellStatus {
    pub pending_total: u64,
    pub projects: Vec<ProjectStatus>,
    pub workers_running: u64,
    pub max_slots: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectStatus {
    pub project_key: String,
    pub pending: u64,
    pub open_bugs: u64,
    pub running_workers: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverviewSummary {
    pub pending_decisions: u64,
    pub awaiting_acceptance_specs: u64,
    pub active_specs: u64,
    pub ac_met: u64,
    pub ac_total: u64,
    pub open_bugs: u64,
    pub running_workers: u64,
    pub max_slots: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerCard {
    pub session_id: String,
    pub expert: String,
    pub task_id: String,
    pub task_title: String,
    pub status: String,
    pub started_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceEvent {
    pub tool: String,
    pub target: String,
    pub out: String,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerDetail {
    pub status: String,
    pub task_id: String,
    pub session_id: String,
    pub started_at: String,
    pub events: Vec<TraceEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptRow {
    pub attempt_id: String,
    pub task_id: String,
    pub expert: String,
    pub created_at: String,
    pub result: String,
    pub status: String,
    pub worker_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptPage {
    pub rows: Vec<AttemptRow>,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecCard {
    pub slug: String,
    pub title: String,
    pub status: String,
    pub roadmap_slug: Option<String>,
    pub milestone_title: Option<String>,
    pub tasks_done: u64,
    pub tasks_total: u64,
    pub debt_count: u64,
    pub ac_met: u64,
    pub ac_total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecCardPage {
    pub rows: Vec<SpecCard>,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecNode {
    pub slug: String,
    pub title: String,
    pub status: String,
    pub ac_done: u64,
    pub ac_total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestoneNode {
    pub id: String,
    pub seq: i64,
    pub title: String,
    pub status: String,
    pub ac_done: u64,
    pub ac_total: u64,
    pub specs: Vec<SpecNode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoadmapNode {
    pub slug: String,
    pub title: String,
    pub status: String,
    pub milestones: Vec<MilestoneNode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectTree {
    pub pending_count: u64,
    pub open_bug_count: u64,
    pub bug_total: u64,
    pub spec_total: u64,
    pub roadmaps: Vec<RoadmapNode>,
    pub standalone_specs: Vec<SpecNode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcNode {
    pub id: String,
    pub text: String,
    pub met: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleAc {
    pub id: String,
    pub text: String,
    pub address: String,
    pub met: bool,
    pub spec_slugs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoadmapHead {
    pub slug: String,
    pub title: String,
    pub brief: Option<String>,
    pub status: String,
    pub product_acs: Vec<AcNode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestoneXray {
    pub id: String,
    pub title: String,
    pub status: String,
    pub brief: Option<String>,
    pub module_acs: Vec<ModuleAc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecXray {
    pub slug: String,
    pub title: String,
    pub status: String,
    pub milestone_id: Option<String>,
    pub acs: Vec<AcNode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskXray {
    pub slug: String,
    pub local_id: String,
    pub title: String,
    pub status: String,
    pub expert: String,
    pub ac_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XrayCounts {
    pub product_acs: u64,
    pub milestones: u64,
    pub specs: u64,
    pub tasks: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoadmapXray {
    pub roadmap: RoadmapHead,
    pub milestones: Vec<MilestoneXray>,
    pub specs: Vec<SpecXray>,
    pub tasks: Vec<TaskXray>,
    pub counts: XrayCounts,
    pub history: Vec<HistoryRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecProgress {
    pub slug: String,
    pub title: String,
    pub status: String,
    pub ac_met: u64,
    pub ac_total: u64,
    pub tasks_done: u64,
    pub tasks_total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestoneView {
    pub milestone: MilestoneHead,
    pub product_acs: Vec<AcNode>,
    pub module_acs: Vec<MilestoneModuleAc>,
    pub bugs: Vec<BugCard>,
    pub history: Vec<HistoryRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestoneHead {
    pub id: String,
    pub title: String,
    pub note: Option<String>,
    pub status: String,
    pub ac_done: u64,
    pub ac_total: u64,
    pub roadmap_slug: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestoneModuleAc {
    pub id: String,
    pub text: String,
    pub address: String,
    pub met: bool,
    pub spec_slugs: Vec<String>,
    pub spec_progress: Vec<SpecProgress>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcTaskRef {
    pub task_id: String,
    pub commit: Option<String>,
    pub gate: Option<String>,
    pub artifacts: Vec<String>,
    pub debt: Option<String>,
    pub evidence: Option<String>,
    pub settlement_seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcEvidence {
    pub id: String,
    pub text: String,
    pub status: String,
    pub tasks: Vec<AcTaskRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoalNode {
    pub id: String,
    pub title: String,
    pub acs: Vec<AcEvidence>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskCard {
    pub id: String,
    pub slug: String,
    pub local_id: String,
    pub title: String,
    pub status: String,
    pub expert: Option<String>,
    pub deps: Vec<String>,
    pub waiting_on_me: Vec<String>,
}

/// 检查点四快照（最新一条 `task_checkpoints` 行投影）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckpointSnapshot {
    pub tasks_total: u64,
    pub commits_total: u64,
    pub fixes_total: u64,
    pub evidence_debts_total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointMetrics {
    pub total: u64,
    pub completed: u64,
    pub snapshots: Option<CheckpointSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocRef {
    pub name: String,
    pub dir: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inspector {
    pub checkpoints: CheckpointMetrics,
    pub docs: Vec<DocRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecDetailHead {
    pub slug: String,
    pub title: String,
    pub roadmap_slug: Option<String>,
    pub milestone_title: Option<String>,
    pub status: String,
    pub tiers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecKpi {
    pub tasks_total: u64,
    pub tasks_done: u64,
    pub in_progress: u64,
    pub blocked: u64,
    pub ac_met: u64,
    pub ac_total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecDetailCard {
    pub head: SpecDetailHead,
    pub kpi: SpecKpi,
    pub goals: Vec<GoalNode>,
    pub standalone_evidence: Vec<AcTaskRef>,
    pub tasks: Vec<TaskCard>,
    pub bugs: Vec<BugCard>,
    pub history: Vec<HistoryRow>,
    pub inspector: Inspector,
}

/// 任务详情卡（G4）：内核 `query_task`（include 四节全开）与 `task_detail` 组合 + 最新一条结算。
#[derive(Debug)]
pub struct TaskDetailCard {
    pub query: forge_task::query::QueryTaskResult,
    pub detail: forge_task::query::TaskDetail,
    pub settlement: Option<SettlementCard>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettlementCard {
    pub seq: u64,
    pub result: String,
    pub commit_hash: Option<String>,
    pub evidence_json: Option<String>,
    pub ac_results: Vec<(String, bool)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleNodeView {
    pub slug: String,
    pub title: String,
    pub spec_status: Option<String>,
    pub task_done: u64,
    pub task_total: u64,
    pub done: bool,
    pub is_head: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenScheduleView {
    pub chain_id: String,
    pub created_at: String,
    pub head: Option<String>,
    pub worktree: Option<String>,
    pub worktree_conflict: bool,
    pub nodes: Vec<ScheduleNodeView>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosedScheduleSummary {
    pub chain_id: String,
    pub slugs: Vec<String>,
    pub done: Vec<String>,
    pub created_at: String,
    pub stopped_at: String,
    pub reason: Option<String>,
    pub close_kind: crate::schedule::ScheduleCloseKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectScheduleView {
    pub open: Vec<OpenScheduleView>,
    pub history: Vec<ClosedScheduleSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchedulableSpecRow {
    pub slug: String,
    pub title: String,
    pub status: String,
    pub task_done: u64,
    pub task_total: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageCursorScope {
    Overview {
        project_key: String,
    },
    SpecDetail {
        project_key: String,
        slug: String,
    },
    Ledger {
        project_key: String,
    },
    Milestone {
        project_key: String,
        roadmap_slug: String,
        milestone_id: String,
    },
    RoadmapXray {
        project_key: String,
        roadmap_slug: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageCursor {
    pub primary: String,
    pub secondary: u64,
}
