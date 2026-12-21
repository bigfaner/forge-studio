//! UI 面读模型门面（spec G5）：trait 十方法经构造参数注入，实现体自 4.2 起。

pub mod types;

pub use types::{
    AcEvidence, AcNode, AcTaskRef, AttemptPage, AttemptPageInput, AttemptRow, BugCard,
    CheckpointMetrics, DocRef, GoalNode, HistoryRow, Inspector, MilestoneHead, MilestoneModuleAc,
    MilestoneNode, MilestoneView, MilestoneViewInput, MilestoneXray, ModuleAc, OverviewInput,
    OverviewSummary, ProjectInput, ProjectStatus, ProjectTree, ProjectTreeInput, ReadError,
    RoadmapHead, RoadmapNode, RoadmapXray, RoadmapXrayInput, ShellStatus, ShellStatusInput,
    SpecCard, SpecCardPage, SpecCardsInput, SpecDetailCard, SpecDetailHead, SpecDetailInput,
    SpecKpi, SpecNode, SpecProgress, SpecXray, StudioReadInput, TaskCard, TaskXray, TraceEvent,
    WorkerCard, WorkerDetail, WorkerDetailInput, XrayCounts, parse_input,
};

pub trait StudioReader {
    fn shell_status(&self, input: &ShellStatusInput) -> Result<ShellStatus, ReadError>;
    fn overview_summary(&self, input: &OverviewInput) -> Result<OverviewSummary, ReadError>;
    fn spec_cards(&self, input: &SpecCardsInput) -> Result<SpecCardPage, ReadError>;
    fn project_tree(&self, input: &ProjectTreeInput) -> Result<ProjectTree, ReadError>;
    fn roadmap_xray(&self, input: &RoadmapXrayInput) -> Result<RoadmapXray, ReadError>;
    fn milestone_view(&self, input: &MilestoneViewInput) -> Result<MilestoneView, ReadError>;
    fn spec_detail_card(&self, input: &SpecDetailInput) -> Result<SpecDetailCard, ReadError>;
    fn active_workers(&self, input: &ProjectInput) -> Result<Vec<WorkerCard>, ReadError>;
    fn worker_detail(&self, input: &WorkerDetailInput) -> Result<WorkerDetail, ReadError>;
    fn list_attempts(&self, input: &AttemptPageInput) -> Result<AttemptPage, ReadError>;
}
