//! 概览读面装配层（studio-project-list-overview G1）：概览页唯一的数据入口。
//! 待裁决行与 Bug 首页经注入缝装配，本层不开库、不取连接；分页游标归页面实体。

use std::sync::Arc;

use forge_dispatch::studio_read::{
    AttemptPage, AttemptPageInput, OverviewInput, OverviewSummary, ProjectInput, ProjectTree,
    ReadError, SpecCardPage, SpecCardsInput, TraceEvent, WorkerCard, WorkerDetail,
    WorkerDetailInput,
};
use forge_dispatch::timeline::{TimelineFilter, TimelinePage};

pub use forge_dispatch::timeline::{TimelineRow, TimelineStream};

use crate::studio_read::SharedReader;
pub use crate::studio_read::{
    BugTopPage, BugTopRow, DecisionItem, DecisionSource, KernelDecisions, KernelTimeline,
    LoadFailure, OpenBugSource, ProjectBugs, TimelineSource,
};

pub const SPEC_PAGE_SIZE: u64 = 10;
pub const ATTEMPT_PAGE_SIZE: u64 = 10;
pub const BUG_TOP_LIMIT: u64 = 3;

pub type KpiCounts = OverviewSummary;

pub type SharedDecisionSource = Arc<dyn DecisionSource>;

pub fn load_kpi(reader: &SharedReader, project_key: &str) -> Result<KpiCounts, LoadFailure> {
    reader
        .overview_summary(&OverviewInput {
            project_key: project_key.to_owned(),
        })
        .map_err(|error| LoadFailure::from_read(&error))
}

/// KPI 格 3 的跳转目标：首条 Roadmap——从挂载期同一份 `project_tree` 结果派生，
/// 不新增装配调用（api-usage §8 挂载契约）。
#[must_use]
pub fn first_roadmap_of(tree: &ProjectTree) -> Option<String> {
    tree.roadmaps.first().map(|roadmap| roadmap.slug.clone())
}

pub fn load_decisions(
    source: &dyn DecisionSource,
    project_key: &str,
) -> Result<Vec<DecisionItem>, LoadFailure> {
    source.decisions(project_key)
}

/// 排序（未完成在前）归读模型，页面不重排。
pub fn load_spec_page(
    reader: &SharedReader,
    project_key: &str,
    milestone_id: Option<&str>,
    offset: u64,
) -> Result<SpecCardPage, LoadFailure> {
    reader
        .spec_cards(&SpecCardsInput {
            project_key: project_key.to_owned(),
            milestone_id: milestone_id.map(str::to_owned),
            offset,
            limit: SPEC_PAGE_SIZE,
        })
        .map_err(|error| LoadFailure::from_read(&error))
}

pub fn load_workers(
    reader: &SharedReader,
    project_key: &str,
) -> Result<Vec<WorkerCard>, LoadFailure> {
    reader
        .active_workers(&ProjectInput {
            project_key: project_key.to_owned(),
        })
        .map_err(|error| LoadFailure::from_read(&error))
}

pub fn load_attempt_page(
    reader: &SharedReader,
    project_key: &str,
    offset: u64,
) -> Result<AttemptPage, LoadFailure> {
    reader
        .list_attempts(&AttemptPageInput {
            project_key: project_key.to_owned(),
            offset,
            limit: ATTEMPT_PAGE_SIZE,
        })
        .map_err(|error| LoadFailure::from_read(&error))
}

pub fn load_bug_top(
    source: &dyn OpenBugSource,
    project_key: &str,
) -> Result<BugTopPage, LoadFailure> {
    source.open_bugs_top(project_key, BUG_TOP_LIMIT)
}

/// 右栏工人态事件流行（ui-usage 右栏：工具名 + 时间 / stream=… / 详情块）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerEventLine {
    pub tool: String,
    pub at: String,
    pub stream: String,
    pub detail: String,
}

/// 右栏工人态：键值（状态 / 任务 / 会话号 / 开始时间）+ 事件流。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkerDetailView {
    pub status: String,
    pub task_id: String,
    pub session_id: String,
    pub started_at: String,
    pub events: Vec<WorkerEventLine>,
}

/// 不存在的会话按空结构收敛（右栏工人态只装饰，不阻断）；其余错误 typed 上抛。
pub fn load_worker_detail(
    reader: &SharedReader,
    session_id: &str,
) -> Result<WorkerDetailView, LoadFailure> {
    match reader.worker_detail(&WorkerDetailInput {
        session_id: session_id.to_owned(),
    }) {
        Ok(detail) => Ok(worker_view_from(&detail)),
        Err(ReadError::InvalidField {
            on: "session_id", ..
        }) => Ok(WorkerDetailView::default()),
        Err(error) => Err(LoadFailure::from_read(&error)),
    }
}

fn worker_view_from(detail: &WorkerDetail) -> WorkerDetailView {
    WorkerDetailView {
        status: detail.status.clone(),
        task_id: detail.task_id.clone(),
        session_id: detail.session_id.clone(),
        started_at: detail.started_at.clone(),
        events: detail.events.iter().map(worker_event_from).collect(),
    }
}

fn worker_event_from(event: &TraceEvent) -> WorkerEventLine {
    WorkerEventLine {
        tool: event.tool.clone(),
        at: event.at.clone(),
        // worker_detail 读面为 attempt 流折叠投影，事件行 stream 恒为 attempt。
        stream: "attempt".to_owned(),
        detail: event.out.clone(),
    }
}

/// 概览页直取读面的统一装配缝：KPI / 工人 / 尝试 / 规格进度 / 右栏工人态经此
/// trait 取数，页面实体只持有 Arc；走查与单元测试在组装根注入失败替身构造读失败，
/// 正式装配传 `KernelOverview`，生产路径零测试开关。
pub trait OverviewReadSource: Send + Sync {
    fn kpi(&self, project_key: &str) -> Result<KpiCounts, LoadFailure>;
    fn workers(&self, project_key: &str) -> Result<Vec<WorkerCard>, LoadFailure>;
    fn attempt_page(&self, project_key: &str, offset: u64) -> Result<AttemptPage, LoadFailure>;
    fn spec_page(
        &self,
        project_key: &str,
        milestone_id: Option<&str>,
        offset: u64,
    ) -> Result<SpecCardPage, LoadFailure>;
    fn worker_detail(&self, session_id: &str) -> Result<WorkerDetailView, LoadFailure>;
}

/// 生产实现：委托内核读面装配函数（SharedReader 独立只读连接池）。
pub struct KernelOverview {
    reader: SharedReader,
}

impl std::fmt::Debug for KernelOverview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KernelOverview").finish_non_exhaustive()
    }
}

impl KernelOverview {
    #[must_use]
    pub const fn new(reader: SharedReader) -> Self {
        Self { reader }
    }
}

impl OverviewReadSource for KernelOverview {
    fn kpi(&self, project_key: &str) -> Result<KpiCounts, LoadFailure> {
        load_kpi(&self.reader, project_key)
    }

    fn workers(&self, project_key: &str) -> Result<Vec<WorkerCard>, LoadFailure> {
        load_workers(&self.reader, project_key)
    }

    fn attempt_page(&self, project_key: &str, offset: u64) -> Result<AttemptPage, LoadFailure> {
        load_attempt_page(&self.reader, project_key, offset)
    }

    fn spec_page(
        &self,
        project_key: &str,
        milestone_id: Option<&str>,
        offset: u64,
    ) -> Result<SpecCardPage, LoadFailure> {
        load_spec_page(&self.reader, project_key, milestone_id, offset)
    }

    fn worker_detail(&self, session_id: &str) -> Result<WorkerDetailView, LoadFailure> {
        load_worker_detail(&self.reader, session_id)
    }
}

/// 读装配收敛：Err 存失败槽并弃数据，Ok 写数据并清失败——空态与读失败可区分的
/// 单一实现，页面 reload 各面共用。
pub fn settle_result<T>(
    failure: &mut Option<LoadFailure>,
    result: Result<T, LoadFailure>,
) -> Option<T> {
    match result {
        Ok(value) => {
            *failure = None;
            Some(value)
        }
        Err(loaded_failure) => {
            *failure = Some(loaded_failure);
            None
        }
    }
}

pub fn load_timeline(
    source: &dyn TimelineSource,
    project_key: &str,
    filter: &TimelineFilter,
    offset: u64,
    limit: u64,
) -> Result<TimelinePage, LoadFailure> {
    source.timeline(project_key, filter, offset, limit)
}

pub fn load_audit(
    source: &dyn TimelineSource,
    project_key: &str,
    offset: u64,
    limit: u64,
) -> Result<TimelinePage, LoadFailure> {
    source.audit(project_key, offset, limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_dispatch::pending::PendingDecision;
    use forge_project::{BugRow, BugStatus};

    fn decision_row(
        phase: &'static str,
        refs: &[&str],
        actions: &'static [&'static str],
    ) -> PendingDecision {
        PendingDecision {
            kind: forge_dispatch::pending::PendingKind::AwaitingAcceptance,
            key: "dec-1".to_owned(),
            title: "裁决标题".to_owned(),
            phase,
            reason: None,
            ref_paths: refs.iter().map(|path| (*path).to_owned()).collect(),
            actions: actions.to_vec(),
        }
    }

    #[test]
    fn decision_item_carries_phase_title_refs_and_actions() {
        let row = decision_row(
            "acceptance",
            &["specs/a.md", "specs/b.md"],
            &["验收通过", "打回"],
        );
        let item = DecisionItem::from(&row);
        assert_eq!(item.phase, "acceptance");
        assert_eq!(item.title, "裁决标题");
        assert_eq!(item.refs, vec!["specs/a.md", "specs/b.md"]);
        assert_eq!(item.actions, vec!["验收通过", "打回"]);
    }

    #[test]
    fn bug_top_row_maps_identity_summary_and_chain_fields() {
        let mut row = BugRow {
            id: "BUG-1".to_owned(),
            project_key: String::new(),
            summary: "摘要".to_owned(),
            bug_desc: String::new(),
            trigger_desc: String::new(),
            expected: String::new(),
            actual: String::new(),
            suspected: None,
            error_type: Some("test-red".to_owned()),
            bug_status: BugStatus::Open,
            commit_hash: None,
            worktree: None,
            branch: None,
            unresolved_reason: None,
            fix_approach: None,
            close_kind: None,
            close_reason: None,
            duplicate_of: None,
            source_task_id: Some("task-9".to_owned()),
            recurrence_of: Some("BUG-0".to_owned()),
            container_slug: None,
            report_session_id: None,
            fix_session_id: None,
            fixer: None,
            reporter: "reporter".to_owned(),
            created_at: String::new(),
            updated_at: String::new(),
        };
        let item = BugTopRow::from(&row);
        assert_eq!(item.id, "BUG-1");
        assert_eq!(item.summary, "摘要");
        assert_eq!(item.source_task_id.as_deref(), Some("task-9"));
        assert_eq!(item.reporter, "reporter");
        assert_eq!(item.previous.as_deref(), Some("BUG-0"));
        assert_eq!(item.error_type.as_deref(), Some("test-red"));
        assert_eq!(item.status, "open");
        row.bug_status = BugStatus::Fixed;
        assert_eq!(BugTopRow::from(&row).status, "fixed");
    }

    struct FailingRead;

    fn test_failure() -> LoadFailure {
        LoadFailure {
            code: "ERR_TEST_READ",
            detail: "读失败".to_owned(),
        }
    }

    impl OverviewReadSource for FailingRead {
        fn kpi(&self, _: &str) -> Result<KpiCounts, LoadFailure> {
            Err(test_failure())
        }

        fn workers(&self, _: &str) -> Result<Vec<WorkerCard>, LoadFailure> {
            Err(test_failure())
        }

        fn attempt_page(&self, _: &str, _: u64) -> Result<AttemptPage, LoadFailure> {
            Err(test_failure())
        }

        fn spec_page(&self, _: &str, _: Option<&str>, _: u64) -> Result<SpecCardPage, LoadFailure> {
            Err(test_failure())
        }

        fn worker_detail(&self, _: &str) -> Result<WorkerDetailView, LoadFailure> {
            Err(test_failure())
        }
    }

    #[test]
    fn failing_read_source_lands_in_failure_slot_not_empty_data() {
        let source = FailingRead;
        for (name, loaded) in [
            ("kpi", source.kpi("proj").map(|kpi| format!("{kpi:?}"))),
            (
                "workers",
                source.workers("proj").map(|rows| rows.len().to_string()),
            ),
            (
                "attempt_page",
                source
                    .attempt_page("proj", 0)
                    .map(|page| page.rows.len().to_string()),
            ),
            (
                "spec_page",
                source
                    .spec_page("proj", None, 0)
                    .map(|page| page.rows.len().to_string()),
            ),
            (
                "worker_detail",
                source
                    .worker_detail("s")
                    .map(|detail| detail.status.clone()),
            ),
        ] {
            let mut failure = None;
            let data = settle_result(&mut failure, loaded);
            assert!(data.is_none(), "{name} 读失败不得落空数据");
            let failure = failure.unwrap_or_else(|| panic!("{name} 读失败应落入失败槽"));
            assert_eq!(failure.code, "ERR_TEST_READ");
            assert_eq!(failure.detail, "读失败");
        }
    }

    #[test]
    fn ok_read_clears_failure_slot() {
        let mut failure: Option<LoadFailure> = Some(test_failure());
        let data = settle_result(&mut failure, Ok::<u64, LoadFailure>(7));
        assert_eq!(data, Some(7));
        assert!(failure.is_none(), "读成功应清空失败槽");
    }

    #[test]
    fn load_failure_preserves_typed_code_and_detail() {
        let read_error = ReadError::InvalidField {
            on: "db_path",
            detail: "missing".to_owned(),
        };
        let failure = LoadFailure::from_read(&read_error);
        assert_eq!(failure.code, "ERR_STUDIO_READ_INPUT_INVALID");
        assert_eq!(
            failure.to_string(),
            "[ERR_STUDIO_READ_INPUT_INVALID] input `db_path`: invalid field — missing"
        );
    }
}
