//! 概览读面装配层（studio-project-list-overview G1）：概览页唯一的数据入口。
//! 待裁决行与 Bug 首页经注入缝装配，本层不开库、不取连接；分页游标归页面实体。

use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::Arc;

use forge_dispatch::studio_read::{
    AttemptPage, AttemptPageInput, OverviewInput, OverviewSummary, ProjectInput, ProjectTree,
    ReadError, SpecCardPage, SpecCardsInput, TraceEvent, WorkerCard, WorkerDetail,
    WorkerDetailInput,
};
pub use forge_dispatch::studio_read::{
    ClosedScheduleSummary, OpenScheduleView, ProjectScheduleView, SchedulableSpecRow,
    ScheduleCloseKind, ScheduleNodeView,
};
use forge_dispatch::timeline::{TimelineFilter, TimelinePage};

pub use forge_dispatch::timeline::{TimelineRow, TimelineStream};

use crate::common::labels::{
    UNKNOWN_STATUS, schedule_node_state_label, short_id, spec_status_label,
};
use crate::studio_read::SharedReader;
pub use crate::studio_read::{
    BugTopPage, BugTopRow, DecisionItem, DecisionSource, KernelDecisions, KernelTimeline,
    LoadFailure, OpenBugSource, ProjectBugs, ScheduleWrite, SharedScheduleWrite, TimelineSource,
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

pub fn load_schedule(
    reader: &SharedReader,
    project_key: &str,
) -> Result<ProjectScheduleView, LoadFailure> {
    reader
        .project_schedule(&ProjectInput {
            project_key: project_key.to_owned(),
        })
        .map_err(|error| LoadFailure::from_read(&error))
}

pub fn load_schedulable_specs(
    reader: &SharedReader,
    project_key: &str,
) -> Result<Vec<SchedulableSpecRow>, LoadFailure> {
    reader
        .schedulable_specs(&ProjectInput {
            project_key: project_key.to_owned(),
        })
        .map_err(|error| LoadFailure::from_read(&error))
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
    fn schedule(&self, _project_key: &str) -> Result<ProjectScheduleView, LoadFailure> {
        Ok(ProjectScheduleView::default())
    }
    fn schedulable_specs(
        &self,
        _project_key: &str,
    ) -> Result<Vec<SchedulableSpecRow>, LoadFailure> {
        Ok(Vec::new())
    }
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

    fn schedule(&self, project_key: &str) -> Result<ProjectScheduleView, LoadFailure> {
        load_schedule(&self.reader, project_key)
    }

    fn schedulable_specs(&self, project_key: &str) -> Result<Vec<SchedulableSpecRow>, LoadFailure> {
        load_schedulable_specs(&self.reader, project_key)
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReorderDirection {
    Up,
    Down,
}

#[must_use]
pub fn format_schedule_copy_text(
    project_key: &str,
    project_name: Option<&str>,
    schedule: &OpenScheduleView,
) -> String {
    let display_name = project_name
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(project_key);
    let short_chain = short_id(&schedule.chain_id);
    let done_count = schedule.nodes.iter().filter(|node| node.done).count();
    let total_count = schedule.nodes.len();
    let head_slug = schedule.head.as_deref().filter(|slug| !slug.is_empty());
    let head_title = head_slug
        .and_then(|slug| schedule.nodes.iter().find(|node| node.slug == slug))
        .map(|node| node.title.trim())
        .filter(|title| !title.is_empty());
    let worktree = schedule
        .worktree
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty());

    let mut out = String::new();
    let _ = writeln!(out, "# 执行队列：{display_name}");
    let _ = writeln!(out);
    let _ = writeln!(out, "- 项目: `{project_key}`");
    let _ = writeln!(out, "- 队列 ID: `{short_chain}`");
    if let Some(path) = worktree {
        if schedule.worktree_conflict {
            let _ = writeln!(
                out,
                "- 当前 Worktree: `{path}`（同 Worktree 存在其他并行队列）"
            );
        } else {
            let _ = writeln!(out, "- 当前 Worktree: `{path}`");
        }
    }
    if let Some(head) = head_slug {
        if let Some(title) = head_title {
            let _ = writeln!(out, "- 当前执行: `{head}`（{title}）");
        } else {
            let _ = writeln!(out, "- 当前执行: `{head}`");
        }
        let _ = writeln!(out, "- 当前规格文档: `.forge/specs/{head}/spec.md`");
    }
    let _ = writeln!(out, "- 队列进度: {done_count}/{total_count} 已完成");
    let _ = writeln!(out);
    let _ = writeln!(out, "## 规格顺序");
    for (index, node) in schedule.nodes.iter().enumerate() {
        let state = schedule_node_state_label(node.done, node.is_head).label;
        let status = node
            .spec_status
            .as_deref()
            .map_or(UNKNOWN_STATUS, |raw| spec_status_label(raw).label);
        let _ = writeln!(
            out,
            "{}. [{}] `{}` {} — {} · {}/{} 任务 · `.forge/specs/{}/spec.md`",
            index + 1,
            state,
            node.slug,
            node.title,
            status,
            node.task_done,
            node.task_total,
            node.slug
        );
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "## 执行指引");
    if let Some(head) = head_slug {
        let _ = write!(
            out,
            "请在目标 Worktree 按上述执行队列顺序推进：当前放行的规格为 `{head}`，请先阅读 `.forge/specs/{head}/spec.md` 并推进其任务；领取任务后 Studio 将自动记录所在 Worktree，当前规格完成后队列自动放行下一个排队规格。"
        );
    } else {
        let _ = write!(
            out,
            "请在目标 Worktree 按上述执行队列顺序推进；领取任务后 Studio 将自动记录所在 Worktree。"
        );
    }
    out
}

#[must_use]
pub fn filter_schedulable_specs(
    candidates: &[SchedulableSpecRow],
    open_schedules: &[OpenScheduleView],
    target_chain_id: Option<&str>,
) -> Vec<SchedulableSpecRow> {
    let mut occupied = HashSet::new();
    for chain in open_schedules {
        let is_target = target_chain_id == Some(chain.chain_id.as_str());
        for node in &chain.nodes {
            if is_target || !node.done {
                occupied.insert(node.slug.as_str());
            }
        }
    }

    let mut filtered: Vec<SchedulableSpecRow> = candidates
        .iter()
        .filter(|row| {
            (row.status == "in_progress" || row.status == "approved")
                && !occupied.contains(row.slug.as_str())
        })
        .cloned()
        .collect();
    filtered.sort_by_key(|row| u8::from(row.status != "in_progress"));
    filtered
}

#[must_use]
pub fn reorder_pending_by_move(
    nodes: &[ScheduleNodeView],
    slug: &str,
    direction: ReorderDirection,
) -> Option<Vec<String>> {
    let mut pending: Vec<&str> = nodes
        .iter()
        .filter(|node| !node.done)
        .map(|node| node.slug.as_str())
        .collect();
    let pos = pending.iter().position(|item| *item == slug)?;
    match direction {
        ReorderDirection::Up => {
            if pos == 0 {
                return None;
            }
            pending.swap(pos - 1, pos);
        }
        ReorderDirection::Down => {
            if pos + 1 >= pending.len() {
                return None;
            }
            pending.swap(pos, pos + 1);
        }
    }
    apply_pending_order(nodes, &pending)
}

#[must_use]
pub fn reorder_pending_by_drop(
    nodes: &[ScheduleNodeView],
    dragged_slug: &str,
    target_slug: &str,
) -> Option<Vec<String>> {
    if dragged_slug == target_slug {
        return None;
    }
    let mut pending: Vec<&str> = nodes
        .iter()
        .filter(|node| !node.done)
        .map(|node| node.slug.as_str())
        .collect();
    let from = pending.iter().position(|item| *item == dragged_slug)?;
    let to = pending.iter().position(|item| *item == target_slug)?;
    let item = pending.remove(from);
    pending.insert(to, item);
    apply_pending_order(nodes, &pending)
}

fn apply_pending_order(nodes: &[ScheduleNodeView], pending: &[&str]) -> Option<Vec<String>> {
    let mut pending_iter = pending.iter().copied();
    let mut reordered = Vec::with_capacity(nodes.len());
    for node in nodes {
        if node.done {
            reordered.push(node.slug.clone());
        } else {
            reordered.push(pending_iter.next()?.to_owned());
        }
    }
    let unchanged = nodes
        .iter()
        .zip(reordered.iter())
        .all(|(old, new)| old.slug == *new);
    if unchanged { None } else { Some(reordered) }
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

        fn schedule(&self, _: &str) -> Result<ProjectScheduleView, LoadFailure> {
            Err(test_failure())
        }

        fn schedulable_specs(&self, _: &str) -> Result<Vec<SchedulableSpecRow>, LoadFailure> {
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
            (
                "schedule",
                source
                    .schedule("proj")
                    .map(|view| view.open.len().to_string()),
            ),
            (
                "schedulable_specs",
                source
                    .schedulable_specs("proj")
                    .map(|rows| rows.len().to_string()),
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

    fn sample_node(
        slug: &str,
        title: &str,
        spec_status: Option<&str>,
        task_done: u64,
        task_total: u64,
        done: bool,
        is_head: bool,
    ) -> ScheduleNodeView {
        ScheduleNodeView {
            slug: slug.to_owned(),
            title: title.to_owned(),
            spec_status: spec_status.map(str::to_owned),
            task_done,
            task_total,
            done,
            is_head,
        }
    }

    fn sample_open_schedule(
        chain_id: &str,
        worktree: Option<&str>,
        worktree_conflict: bool,
        head: Option<&str>,
        nodes: Vec<ScheduleNodeView>,
    ) -> OpenScheduleView {
        OpenScheduleView {
            chain_id: chain_id.to_owned(),
            created_at: "2026-12-29T00:00:00Z".to_owned(),
            head: head.map(str::to_owned),
            worktree: worktree.map(str::to_owned),
            worktree_conflict,
            nodes,
        }
    }

    fn sample_spec_row(slug: &str, status: &str) -> SchedulableSpecRow {
        SchedulableSpecRow {
            slug: slug.to_owned(),
            title: format!("标题-{slug}"),
            status: status.to_owned(),
            task_done: 1,
            task_total: 3,
        }
    }

    #[test]
    fn format_schedule_copy_text_renders_full_markdown_with_worktree() {
        let schedule = sample_open_schedule(
            "a1b2c3d4-e5f6-7890-abcd-ef1234567890",
            Some("/repo/wt-auth"),
            true,
            Some("spec-b"),
            vec![
                sample_node("spec-a", "基础读面", Some("completed"), 4, 4, true, false),
                sample_node("spec-b", "队列管理", Some("in_progress"), 2, 5, false, true),
                sample_node("spec-c", "走查收敛", Some("approved"), 0, 3, false, false),
            ],
        );
        let text = format_schedule_copy_text("forge-studio", Some("Forge Studio"), &schedule);
        assert!(text.contains("# 执行队列：Forge Studio"));
        assert!(text.contains("- 项目: `forge-studio`"));
        assert!(text.contains("- 队列 ID: `a1b2c3d4`"));
        assert!(text.contains("- 当前 Worktree: `/repo/wt-auth`（同 Worktree 存在其他并行队列）"));
        assert!(text.contains("- 当前执行: `spec-b`（队列管理）"));
        assert!(text.contains("- 当前规格文档: `.forge/specs/spec-b/spec.md`"));
        assert!(text.contains("- 队列进度: 1/3 已完成"));
        assert!(text.contains(
            "1. [已完成] `spec-a` 基础读面 — 已完成 · 4/4 任务 · `.forge/specs/spec-a/spec.md`"
        ));
        assert!(text.contains(
            "2. [当前执行] `spec-b` 队列管理 — 实现中 · 2/5 任务 · `.forge/specs/spec-b/spec.md`"
        ));
        assert!(text.contains(
            "3. [排队中] `spec-c` 走查收敛 — 已批准 · 0/3 任务 · `.forge/specs/spec-c/spec.md`"
        ));
        assert!(text.contains("请先阅读 `.forge/specs/spec-b/spec.md`"));
    }

    #[test]
    fn format_schedule_copy_text_omits_absent_worktree_and_falls_back_project_key() {
        let schedule = sample_open_schedule(
            "ch-1",
            None,
            false,
            None,
            vec![sample_node(
                "spec-x",
                "未知状态规格",
                Some("ghost"),
                0,
                1,
                false,
                false,
            )],
        );
        let text = format_schedule_copy_text("proj-k", Some("  "), &schedule);
        assert!(text.contains("# 执行队列：proj-k"));
        assert!(!text.contains("当前 Worktree"));
        assert!(!text.contains("当前执行:"));
        assert!(!text.contains("当前规格文档:"));
        assert!(text.contains(
            "`spec-x` 未知状态规格 — 未知状态 · 0/1 任务 · `.forge/specs/spec-x/spec.md`"
        ));
    }

    #[test]
    fn filter_schedulable_specs_excludes_other_pending_and_target_all_and_sorts() {
        let candidates = vec![
            sample_spec_row("spec-done-status", "completed"),
            sample_spec_row("spec-app-1", "approved"),
            sample_spec_row("spec-inp-1", "in_progress"),
            sample_spec_row("spec-other-pending", "in_progress"),
            sample_spec_row("spec-other-done", "approved"),
            sample_spec_row("spec-target-done", "in_progress"),
            sample_spec_row("spec-target-pending", "approved"),
        ];
        let open_schedules = vec![
            sample_open_schedule(
                "target-chain",
                None,
                false,
                Some("spec-target-pending"),
                vec![
                    sample_node(
                        "spec-target-done",
                        "t1",
                        Some("in_progress"),
                        1,
                        1,
                        true,
                        false,
                    ),
                    sample_node(
                        "spec-target-pending",
                        "t2",
                        Some("approved"),
                        0,
                        1,
                        false,
                        true,
                    ),
                ],
            ),
            sample_open_schedule(
                "other-chain",
                None,
                false,
                Some("spec-other-pending"),
                vec![
                    sample_node("spec-other-done", "o1", Some("approved"), 1, 1, true, false),
                    sample_node(
                        "spec-other-pending",
                        "o2",
                        Some("in_progress"),
                        0,
                        2,
                        false,
                        true,
                    ),
                ],
            ),
        ];

        let create_filtered = filter_schedulable_specs(&candidates, &open_schedules, None);
        let create_slugs: Vec<&str> = create_filtered.iter().map(|r| r.slug.as_str()).collect();
        assert_eq!(
            create_slugs,
            vec![
                "spec-inp-1",
                "spec-target-done",
                "spec-app-1",
                "spec-other-done"
            ]
        );

        let append_filtered =
            filter_schedulable_specs(&candidates, &open_schedules, Some("target-chain"));
        let append_slugs: Vec<&str> = append_filtered.iter().map(|r| r.slug.as_str()).collect();
        assert_eq!(
            append_slugs,
            vec!["spec-inp-1", "spec-app-1", "spec-other-done"]
        );
    }

    #[test]
    fn reorder_pending_preserves_done_positions_and_respects_boundaries() {
        let nodes = vec![
            sample_node("a-done", "A", Some("completed"), 1, 1, true, false),
            sample_node("b-head", "B", Some("in_progress"), 0, 2, false, true),
            sample_node("c-done", "C", Some("completed"), 1, 1, true, false),
            sample_node("d-mid", "D", Some("approved"), 0, 1, false, false),
            sample_node("e-tail", "E", Some("approved"), 0, 1, false, false),
        ];

        assert_eq!(
            reorder_pending_by_move(&nodes, "a-done", ReorderDirection::Down),
            None
        );
        assert_eq!(
            reorder_pending_by_move(&nodes, "b-head", ReorderDirection::Up),
            None
        );
        assert_eq!(
            reorder_pending_by_move(&nodes, "e-tail", ReorderDirection::Down),
            None
        );
        assert_eq!(
            reorder_pending_by_move(&nodes, "d-mid", ReorderDirection::Up),
            Some(vec![
                "a-done".to_owned(),
                "d-mid".to_owned(),
                "c-done".to_owned(),
                "b-head".to_owned(),
                "e-tail".to_owned(),
            ])
        );
        assert_eq!(
            reorder_pending_by_move(&nodes, "d-mid", ReorderDirection::Down),
            Some(vec![
                "a-done".to_owned(),
                "b-head".to_owned(),
                "c-done".to_owned(),
                "e-tail".to_owned(),
                "d-mid".to_owned(),
            ])
        );

        assert_eq!(reorder_pending_by_drop(&nodes, "b-head", "b-head"), None);
        assert_eq!(reorder_pending_by_drop(&nodes, "a-done", "d-mid"), None);
        assert_eq!(reorder_pending_by_drop(&nodes, "d-mid", "c-done"), None);
        assert_eq!(
            reorder_pending_by_drop(&nodes, "e-tail", "b-head"),
            Some(vec![
                "a-done".to_owned(),
                "e-tail".to_owned(),
                "c-done".to_owned(),
                "b-head".to_owned(),
                "d-mid".to_owned(),
            ])
        );
    }
}
