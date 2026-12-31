//! `StudioReader` 生产组合根（studio-read-faces 4.6）：生产读面的唯一构造点，
//! 壳与页面经构造参数注入 `SharedReader`，读走 `SqliteStudioReader` 的独立只读
//! 连接池（`forge_db::open_readonly`），不经 SharedConn、不与写事务共用连接。
//! 本文件是 forge-ui `src/` 内唯一允许 `open_forge_db` / `shared_conn()` 的组合根
//! （lint `forge-ui-no-shared-conn-read`）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use gpui_kit::{Image, SharedString};

use forge_compose::open_forge_db;
use forge_dispatch::DispatchService;
use forge_dispatch::errors::DispatchError;
use forge_dispatch::escalations::{
    BLOCKED_KINDS, StatusLeaveInput, kinds_for_left_status, resolve_for_restored,
    resolve_on_status_leave, resolve_open_kinds,
};
use forge_dispatch::pending::{PendingDecision, pending_decisions};
use forge_dispatch::schedule::{ScheduleLog, ScheduleUpdate};
use forge_dispatch::studio_read::{
    BugIdInput, GetBugResponse, ProjectInput, ProjectPaths, ReadError, ShellStatusInput,
    SqliteStudioReader, StudioReader, TaskDetailCard, TaskDetailCardInput,
};
use forge_dispatch::timeline::{TimelineFilter, TimelinePage, list_audit, list_timeline};
use forge_dispatch::triage::has_live_successor;
use forge_infra::ports::{Clock, SystemClock, SystemRunner};
use forge_project::{
    BugOutcome, BugRow, BugService, BugStatus, CloseKind, CommandRunner, CommitReadError,
    CommitSummary, ListBugsInput, ListSort, ProjectCounters, ProjectError, ProjectSummary,
    ResolveBugInput, SessionContext, WorktreeEntry, list_projects as kernel_list_projects,
    list_worktree_entries, read_commit_summaries,
};
use forge_spec::doc_writer::FsDocWriter;
use forge_spec::errors::SpecErrorCode;
use forge_spec::machines::{ObjectiveStatus, SpecStatus};
use forge_spec::milestone::TransitionMilestoneInput;
use forge_spec::roadmap::TransitionRoadmapInput;
use forge_spec::service::SpecService;
use forge_spec::specs::{TransitionActor, TransitionSpecInput};
use forge_task::audit::AuditActor;
use forge_task::fixchain::{BlockedFixCardInput, create_blocked_fix_card};
use forge_task::machines::TaskStatus;
use forge_task::query::{TaskDetailInput, task_detail};
use forge_task::transition::{TransitionInput, transition_human};

use crate::common::bug_read::BugDetailReader;
pub(crate) use crate::common::bug_read::report_degraded;
pub use crate::common::bug_read::{ReadDiagSink, TaskDetailReader};
use crate::common::commit_cache::CommitSummaryLoader;
use crate::common::dialogs::{CommitReadDeps, classify_io_error, decode_doc_text};
pub use crate::common::dialogs::{
    DocFile, DocReadFailure, doc_failure_parts, doc_path_of, doc_rel_display,
};
use crate::common::widgets::is_image_artifact;
use crate::project_list::ProjectRow;
use crate::shell_counts::ShellCounts;
use forge_infra::forge_home::forge_db_path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadFailure {
    pub code: &'static str,
    pub detail: String,
}

impl std::fmt::Display for LoadFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.code, self.detail)
    }
}

impl LoadFailure {
    pub(crate) fn from_read(error: &ReadError) -> Self {
        Self {
            code: error.code(),
            detail: error.to_string(),
        }
    }

    pub(crate) fn kernel(code: &'static str, error: impl std::fmt::Display) -> Self {
        Self {
            code,
            detail: error.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionItem {
    pub key: String,
    pub phase: String,
    pub title: String,
    pub reason: Option<String>,
    pub refs: Vec<String>,
    pub actions: Vec<String>,
}

impl From<&PendingDecision> for DecisionItem {
    fn from(row: &PendingDecision) -> Self {
        Self {
            key: row.key.clone(),
            phase: row.phase.to_owned(),
            title: row.title.clone(),
            reason: row.reason.clone(),
            refs: row.ref_paths.clone(),
            actions: row
                .actions
                .iter()
                .map(|action| (*action).to_owned())
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BugTopRow {
    pub id: String,
    pub summary: String,
    pub source_task_id: Option<String>,
    pub reporter: String,
    pub previous: Option<String>,
    pub error_type: Option<String>,
    pub status: String,
    pub branch: Option<String>,
    pub commit_hash: Option<String>,
    pub created_at: String,
    pub copy_text: String,
}

impl From<&BugRow> for BugTopRow {
    fn from(row: &BugRow) -> Self {
        Self {
            id: row.id.clone(),
            summary: row.summary.clone(),
            source_task_id: row.source_task_id.clone(),
            reporter: row.reporter.clone(),
            previous: row.recurrence_of.clone(),
            error_type: row.error_type.clone(),
            status: row.bug_status.as_str().to_owned(),
            branch: row.branch.clone(),
            commit_hash: row.commit_hash.clone(),
            created_at: row.created_at.clone(),
            copy_text: crate::common::widgets::format_bug_row_copy_text(row),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BugTopPage {
    pub rows: Vec<BugTopRow>,
    pub total: u64,
}

pub trait DecisionSource: Send + Sync {
    fn decisions(&self, project_key: &str) -> Result<Vec<DecisionItem>, LoadFailure>;
}

pub trait OpenBugSource: Send + Sync {
    fn open_bugs_top(&self, project_key: &str, limit: u64) -> Result<BugTopPage, LoadFailure>;
}

pub struct KernelDecisions {
    specs: SpecService,
    dispatch: DispatchService,
}

impl std::fmt::Debug for KernelDecisions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KernelDecisions").finish_non_exhaustive()
    }
}

impl KernelDecisions {
    #[must_use]
    pub fn new(specs: SpecService, dispatch: DispatchService) -> Self {
        Self { specs, dispatch }
    }
}

impl DecisionSource for KernelDecisions {
    fn decisions(&self, project_key: &str) -> Result<Vec<DecisionItem>, LoadFailure> {
        let awaiting = self
            .specs
            .list_awaiting_acceptance(project_key)
            .map_err(|error| LoadFailure::kernel(error.code.as_str(), &error))?;
        self.dispatch
            .with_event_log(|conn, _| pending_decisions(conn, &awaiting, project_key))
            .map_err(|error| LoadFailure::kernel("ERR_DISPATCH_READ", &error))
            .map(|rows| rows.iter().map(DecisionItem::from).collect())
    }
}

pub struct ProjectBugs {
    service: BugService,
}

impl std::fmt::Debug for ProjectBugs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectBugs").finish_non_exhaustive()
    }
}

impl ProjectBugs {
    #[must_use]
    pub const fn new(service: BugService) -> Self {
        Self { service }
    }
}

impl OpenBugSource for ProjectBugs {
    fn open_bugs_top(&self, project_key: &str, limit: u64) -> Result<BugTopPage, LoadFailure> {
        let status = [BugStatus::Open];
        let page = self
            .service
            .list_bugs(&ListBugsInput {
                project_key,
                status: &status,
                search: None,
                error_types: &[],
                recurrence_only: None,
                sort: ListSort::Active,
                offset: 0,
                limit: Some(limit),
            })
            .map_err(|error| LoadFailure::kernel(error.code(), &error))?;
        Ok(BugTopPage {
            rows: page
                .cards
                .iter()
                .map(|card| BugTopRow::from(&card.row))
                .collect(),
            total: page.total,
        })
    }
}

pub trait TimelineSource: Send + Sync {
    fn timeline(
        &self,
        project_key: &str,
        filter: &TimelineFilter,
        offset: u64,
        limit: u64,
    ) -> Result<TimelinePage, LoadFailure>;

    fn audit(
        &self,
        project_key: &str,
        offset: u64,
        limit: u64,
    ) -> Result<TimelinePage, LoadFailure>;
}

pub struct KernelTimeline {
    specs: SpecService,
    dispatch: DispatchService,
}

impl std::fmt::Debug for KernelTimeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KernelTimeline").finish_non_exhaustive()
    }
}

impl KernelTimeline {
    #[must_use]
    pub fn new(specs: SpecService, dispatch: DispatchService) -> Self {
        Self { specs, dispatch }
    }
}

impl TimelineSource for KernelTimeline {
    fn timeline(
        &self,
        project_key: &str,
        filter: &TimelineFilter,
        offset: u64,
        limit: u64,
    ) -> Result<TimelinePage, LoadFailure> {
        let transitions = self
            .specs
            .list_project_transitions(project_key, 0, u64::MAX)
            .map_err(|error| LoadFailure::kernel(error.code.as_str(), &error))?;
        self.dispatch
            .with_event_log(|conn, _| {
                list_timeline(conn, &transitions, project_key, filter, offset, limit)
            })
            .map_err(|error| LoadFailure::kernel("ERR_DISPATCH_READ", &error))
    }

    fn audit(
        &self,
        project_key: &str,
        offset: u64,
        limit: u64,
    ) -> Result<TimelinePage, LoadFailure> {
        self.dispatch
            .with_event_log(|conn, _| list_audit(conn, project_key, offset, limit))
            .map_err(|error| LoadFailure::kernel("ERR_DISPATCH_READ", &error))
    }
}

/// 壳级计数按项目粒度拆分的投影（spec G5：ShellStatus 按项目拆 key 缓存）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProjectCounts {
    pub pending: u64,
    pub open_bugs: u64,
    pub running_workers: u64,
}

/// 壳级计数一次读的完整结果：聚合计数 + 按项目拆分的同源投影（同一 `shell_status`
/// 调用返回，装配请求数仍为 1），页面实体据此把各项目逐个入缓存。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellCountsLoad {
    pub counts: ShellCounts,
    pub projects: Vec<(String, ProjectCounts)>,
}

/// 构造注入的读面句柄：页面与壳一律持有此 Arc，不自建连接。
pub type SharedReader = Arc<dyn StudioReader + Send + Sync>;

/// 组合根读面句柄（gpui Global）：壳组合根构造时登记一次，页面 build 经此取用，
/// 页面 build 期不能回读壳实体（gpui 禁止 update 中 read），故经全局句柄传递。
pub struct StudioReaderHandle(pub SharedReader);

impl gpui_kit::Global for StudioReaderHandle {}

#[derive(Debug, Clone)]
pub struct StudioForgeRoot(pub PathBuf);

impl gpui_kit::Global for StudioForgeRoot {}

#[must_use]
pub fn studio_forge_root(cx: &gpui_kit::App) -> PathBuf {
    if cx.has_global::<StudioForgeRoot>() {
        cx.global::<StudioForgeRoot>().0.clone()
    } else {
        crate::catalog::forge_home()
    }
}

impl std::fmt::Debug for StudioReaderHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StudioReaderHandle").finish_non_exhaustive()
    }
}

/// 生产读面单一构造点：独立只读连接池，与写径 SharedConn 无关。
#[must_use]
pub fn production_reader(forge_root: &Path) -> SharedReader {
    Arc::new(SqliteStudioReader::new(forge_db_path(forge_root)))
}

impl BugDetailReader for SharedReader {
    fn bug_detail(&self, input: &BugIdInput) -> Result<GetBugResponse, ReadError> {
        (**self).bug_detail(input)
    }
}

impl TaskDetailReader for SharedReader {
    fn task_detail_card(&self, input: &TaskDetailCardInput) -> Result<TaskDetailCard, ReadError> {
        (**self).task_detail_card(input)
    }
}

#[must_use]
pub fn stderr_diag_sink() -> &'static ReadDiagSink {
    static SINK: OnceLock<ReadDiagSink> = OnceLock::new();
    SINK.get_or_init(|| Arc::new(print_diag))
}

#[expect(
    clippy::print_stderr,
    reason = "结构化降级诊断按仓库惯例写标准错误（forge-mcp/forge-cli 同形）"
)]
fn print_diag(line: &str) {
    eprintln!("{line}");
}

pub trait DecisionWrite: Send + Sync {
    /// 验收通过：awaiting_acceptance → completed（人专边）。
    fn accept_spec(&self, project_key: &str, slug: &str) -> Result<(), WriteFailure>;
    fn reject_spec(&self, project_key: &str, slug: &str, note: &str) -> Result<(), WriteFailure>;
    fn derive_fix_card(
        &self,
        project_key: &str,
        task_id: &str,
        title: &str,
    ) -> Result<String, WriteFailure>;
    fn interrupt_task(
        &self,
        project_key: &str,
        task_id: &str,
        note: &str,
    ) -> Result<(), WriteFailure>;
    fn ignore_undelivered(&self, project_key: &str, attempt_id: &str) -> Result<(), WriteFailure>;
    fn requeue_undelivered(&self, project_key: &str, attempt_id: &str) -> Result<(), WriteFailure>;
    fn interrupt_undelivered(
        &self,
        project_key: &str,
        attempt_id: &str,
    ) -> Result<(), WriteFailure>;
    /// 规格状态流转（任意状态机边）：状态 pill 弹窗确认落点；`note` 空串按无说明边。
    fn transition_spec(
        &self,
        project_key: &str,
        slug: &str,
        to: SpecStatus,
        note: &str,
    ) -> Result<(), WriteFailure>;
    fn transition_task(
        &self,
        project_key: &str,
        task_id: &str,
        to: TaskStatus,
        note: &str,
    ) -> Result<(), WriteFailure>;
    fn resolve_bug(
        &self,
        project_key: &str,
        bug_id: &str,
        outcome: BugTransitionOutcome,
    ) -> Result<(), WriteFailure>;
}

pub type SharedDecisionWrite = Arc<dyn DecisionWrite>;

pub trait ScheduleWrite: Send + Sync {
    fn create_chain(&self, project_key: &str, slugs: &[String]) -> Result<(), WriteFailure>;
    fn update_chain(
        &self,
        project_key: &str,
        chain_id: &str,
        append: &[String],
        remove: &[String],
    ) -> Result<(), WriteFailure>;
    fn reorder_chain(
        &self,
        project_key: &str,
        chain_id: &str,
        slugs: &[String],
    ) -> Result<(), WriteFailure>;
    fn stop_chain(
        &self,
        project_key: &str,
        chain_id: &str,
        reason: &str,
    ) -> Result<(), WriteFailure>;
}

pub type SharedScheduleWrite = Arc<dyn ScheduleWrite>;

/// 写径失败：`code` 为内核 typed 错误码，页面按 `[code] detail` 进错误 toast。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteFailure {
    pub code: String,
    pub detail: String,
}

impl std::fmt::Display for WriteFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.code, self.detail)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BugTransitionOutcome {
    Fixed {
        commit_hash: String,
        fix_approach: String,
    },
    Unresolved {
        reason: String,
    },
    Closed {
        kind: CloseKind,
        reason: String,
        duplicate_of: Option<String>,
    },
}

/// 页面不开连接、不拼 SQL（lint `forge-ui-no-shared-conn-read`）；开库失败按服务缺席收敛（typed 失败上抛）。
/// 写径端以组合根闭包持有服务与连接：页面只见 `DecisionWrite` 缝，连接类型不出组合根。
pub struct StudioDecisionFaces {
    source: Option<KernelDecisions>,
    /// 进行中「时间线 / 审计」读缝（3.2 装配层 KernelTimeline，同连接组合）。
    timeline: Option<KernelTimeline>,
    /// 验收通过：awaiting_acceptance → completed（人专边，UI 面）。
    accept: Option<SpecWrite>,
    /// 打回：awaiting_acceptance → in_progress（须填说明边，UI 面）。
    reject: Option<SpecNoteWrite>,
    /// 批准派生修复卡：fix-chain blocked 修复卡派生。
    derive_fix: Option<FixWrite>,
    /// 转中断：任务人工面 → interrupted。
    interrupt: Option<TaskWrite>,
    /// 待修复 Bug 首页读缝（概览 Bug 卡 1.4）。
    bugs: Option<ProjectBugs>,
    /// 规格流转写缝（任意状态机边，UI 面）：状态 pill 弹窗确认落点。
    transition: Option<SpecStatusWrite>,
    /// Roadmap 流转写缝（任意边，UI 面）：透视页状态 pill 弹窗确认落点。
    roadmap_transition: Option<RoadmapStatusWrite>,
    /// 里程碑流转写缝（任意边，UI 面）：里程碑页状态 pill 弹窗确认落点。
    milestone_transition: Option<MilestoneStatusWrite>,
    roadmap_ac_met: Option<RoadmapAcMetWrite>,
    milestone_ac_met: Option<MilestoneAcMetWrite>,
    task_transition: Option<TaskStatusWrite>,
    bug_resolve: Option<BugResolveWrite>,
    schedule_dispatch: Option<DispatchService>,
    unavailable_reason: Option<String>,
}

type SpecWrite = Arc<dyn Fn(&str, &str) -> Result<(), WriteFailure> + Send + Sync>;
type SpecNoteWrite = Arc<dyn Fn(&str, &str, &str) -> Result<(), WriteFailure> + Send + Sync>;
type FixWrite = Arc<dyn Fn(&str, &str, &str) -> Result<String, WriteFailure> + Send + Sync>;
type TaskWrite = Arc<dyn Fn(&str, &str, &str) -> Result<(), WriteFailure> + Send + Sync>;
type RoadmapAcMetWrite =
    Arc<dyn Fn(&str, &str, &str, bool) -> Result<(), WriteFailure> + Send + Sync>;
type MilestoneAcMetWrite = Arc<dyn Fn(&str, &str, bool) -> Result<(), WriteFailure> + Send + Sync>;
type TaskStatusWrite =
    Arc<dyn Fn(&str, &str, TaskStatus, &str) -> Result<(), WriteFailure> + Send + Sync>;
type BugResolveWrite =
    Arc<dyn Fn(&str, &str, BugTransitionOutcome) -> Result<(), WriteFailure> + Send + Sync>;
type SpecStatusWrite =
    Arc<dyn Fn(&str, &str, SpecStatus, &str) -> Result<(), WriteFailure> + Send + Sync>;
type RoadmapStatusWrite =
    Arc<dyn Fn(&str, &str, ObjectiveStatus, &str) -> Result<(), WriteFailure> + Send + Sync>;
type MilestoneStatusWrite =
    Arc<dyn Fn(&str, ObjectiveStatus, &str) -> Result<(), WriteFailure> + Send + Sync>;

impl std::fmt::Debug for StudioDecisionFaces {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StudioDecisionFaces")
            .finish_non_exhaustive()
    }
}

/// 组合根构造的待裁决读写缝（gpui Global，惰性登记一次）。
pub struct StudioDecisionHandle(pub Arc<StudioDecisionFaces>);

impl std::fmt::Debug for StudioDecisionHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StudioDecisionHandle")
            .finish_non_exhaustive()
    }
}

impl gpui_kit::Global for StudioDecisionHandle {}

/// 工作区根的纯拼装：项目行 forge_dir（= `<工作区>/.forge`）定位出文档根
/// （spec/design/证据产物的工作区根）。空 forge_dir 解析为空 PathBuf——空就是空，
/// 不回退全局目录，避免再次制造「读错项目」的静默错误。
#[must_use]
pub fn doc_root_of(forge_dir: &Path) -> PathBuf {
    forge_dir
        .parent()
        .map_or_else(PathBuf::new, Path::to_path_buf)
}

/// 按项目解析决策文档根：读项目行 forge_dir 后交纯拼装。读失败/项目缺席
/// 同样收敛为空 PathBuf（不回退、不猜测），失败经诊断缝输出结构化明细。
#[must_use]
pub fn decision_doc_root(project_key: &str) -> PathBuf {
    decision_doc_root_in(&crate::catalog::forge_home(), project_key)
}

#[must_use]
pub fn spec_dir_root_in(forge_root: &Path, project_key: &str) -> PathBuf {
    decision_doc_root_in(forge_root, project_key)
        .join(".forge")
        .join("specs")
}

/// 规格目录根：`{project_root}\.forge\specs`（与 tmp 目录同一拼法的绝对路径）。
#[must_use]
pub fn spec_dir_root(project_key: &str) -> PathBuf {
    spec_dir_root_in(&crate::catalog::forge_home(), project_key)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocTreeRow {
    pub rel: PathBuf,
    pub name: SharedString,
    pub is_dir: bool,
}

impl DocTreeRow {
    #[must_use]
    pub fn depth(&self) -> usize {
        self.rel.components().count().saturating_sub(1)
    }
}

pub fn doc_tree_rows(spec_dir: &Path) -> std::io::Result<Vec<DocTreeRow>> {
    let mut rows = Vec::new();
    match std::fs::read_dir(spec_dir) {
        Ok(entries) => collect_doc_tree_entries(spec_dir, Path::new(""), entries, &mut rows)?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    }
    Ok(rows)
}

fn collect_doc_tree(dir: &Path, rel: &Path, rows: &mut Vec<DocTreeRow>) -> std::io::Result<()> {
    let entries = std::fs::read_dir(dir)?;
    collect_doc_tree_entries(dir, rel, entries, rows)
}

fn collect_doc_tree_entries(
    dir: &Path,
    rel: &Path,
    entries: std::fs::ReadDir,
    rows: &mut Vec<DocTreeRow>,
) -> std::io::Result<()> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        let child_rel = rel.join(entry.file_name());
        if entry.path().is_dir() {
            dirs.push(child_rel);
        } else {
            files.push(child_rel);
        }
    }
    let by_name = |a: &PathBuf, b: &PathBuf| a.file_name().cmp(&b.file_name());
    dirs.sort_by(by_name);
    files.sort_by(by_name);
    for child_rel in dirs {
        rows.push(DocTreeRow {
            name: doc_file_label(&child_rel),
            rel: child_rel.clone(),
            is_dir: true,
        });
        collect_doc_tree(
            &dir.join(child_rel.file_name().unwrap_or(child_rel.as_os_str())),
            &child_rel,
            rows,
        )?;
    }
    for child_rel in files {
        rows.push(DocTreeRow {
            name: doc_file_label(&child_rel),
            rel: child_rel.clone(),
            is_dir: false,
        });
    }
    Ok(())
}

fn doc_file_label(rel: &Path) -> SharedString {
    SharedString::from(rel.file_name().map_or_else(
        || rel.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    ))
}

#[must_use]
pub fn format_file_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    const GB: u64 = 1024 * MB;
    let (unit, label) = if bytes >= GB {
        (GB, "GB")
    } else if bytes >= MB {
        (MB, "MB")
    } else if bytes >= KB {
        (KB, "KB")
    } else {
        return format!("{bytes} B");
    };
    let whole = bytes / unit;
    let tenths = ((bytes % unit) * 10) / unit;
    if tenths == 0 {
        format!("{whole} {label}")
    } else {
        format!("{whole}.{tenths} {label}")
    }
}

#[must_use]
pub fn doc_size_label(path: &Path) -> String {
    std::fs::metadata(path).map_or_else(|_| "—".to_owned(), |meta| format_file_size(meta.len()))
}

#[must_use]
pub fn doc_updated_label(path: &Path) -> Option<String> {
    std::fs::metadata(path).ok()?.modified().ok().map(|time| {
        chrono::DateTime::<chrono::Local>::from(time)
            .format("%Y-%m-%d %H:%M")
            .to_string()
    })
}

pub fn read_doc_file(
    root: &Path,
    rel_path: &str,
) -> Result<(String, PathBuf, String, String, Option<String>), DocReadFailure> {
    let path = doc_path_of(root, rel_path);
    let bytes = std::fs::read(&path).map_err(|error| classify_io_error(&error))?;
    let markdown = decode_doc_text(&bytes)?;
    let name = path.file_name().map_or_else(
        || rel_path.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let size = doc_size_label(&path);
    let updated = doc_updated_label(&path);
    Ok((name, path, markdown, size, updated))
}

pub fn doc_dir_files(dir: &Path, rel: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut subdirs = Vec::new();
    let mut markdowns = Vec::new();
    for entry in entries.flatten() {
        let child_rel = rel.join(entry.file_name());
        if entry.path().is_dir() {
            subdirs.push((entry.path(), child_rel));
        } else if entry
            .path()
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
        {
            markdowns.push(child_rel);
        }
    }
    markdowns.sort_by_key(|rel| rel.file_name().map(std::ffi::OsStr::to_os_string));
    files.extend(markdowns);
    subdirs.sort_by(|a, b| a.1.file_name().cmp(&b.1.file_name()));
    for (path, child_rel) in subdirs {
        doc_dir_files(&path, &child_rel, files);
    }
}

#[must_use]
pub fn spec_dir_doc_files(root: &Path, slug: &str) -> Vec<DocFile> {
    let spec_dir = root.join(".forge").join("specs").join(slug);
    let mut rels: Vec<PathBuf> = Vec::new();
    doc_dir_files(&spec_dir, Path::new(""), &mut rels);
    if let Some(spec_ix) = rels
        .iter()
        .position(|rel| rel.file_name().is_some_and(|name| name == "spec.md"))
    {
        let spec = rels.remove(spec_ix);
        rels.insert(0, spec);
    }
    rels.iter()
        .map(|rel| {
            let rel_str = rel.to_string_lossy().into_owned();
            let (name, path, markdown, size, updated) = read_doc_file(&spec_dir, &rel_str)
                .unwrap_or_else(|failure| doc_failure_parts(&spec_dir, &rel_str, failure));
            DocFile {
                name: SharedString::from(name),
                path,
                markdown: SharedString::from(markdown),
                kind: SharedString::from("文档"),
                updated: SharedString::from(updated.unwrap_or_else(|| "—".to_owned())),
                size: SharedString::from(size),
                related: Vec::new(),
            }
        })
        .collect()
}

#[must_use]
pub fn load_image_doc_file(root: &Path, rel_path: &str, related: &[SharedString]) -> DocFile {
    let path = doc_path_of(root, rel_path);
    let name = path.file_name().map_or_else(
        || rel_path.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let markdown = format!("![{name}]({})", path.display());
    let updated = doc_updated_label(&path).unwrap_or_else(|| "—".to_owned());
    let size = doc_size_label(&path);
    DocFile {
        name: SharedString::from(name),
        path,
        markdown: SharedString::from(markdown),
        kind: SharedString::from("图片"),
        updated: SharedString::from(updated),
        size: SharedString::from(size),
        related: related.to_vec(),
    }
}

#[must_use]
pub fn load_doc_file(root: &Path, rel_path: &str, kind: &str, related: &[SharedString]) -> DocFile {
    let (name, path, markdown, size, updated) = read_doc_file(root, rel_path)
        .unwrap_or_else(|failure| doc_failure_parts(root, rel_path, failure));
    DocFile {
        name: SharedString::from(name),
        path,
        markdown: SharedString::from(markdown),
        kind: SharedString::from(kind.to_owned()),
        updated: SharedString::from(updated.unwrap_or_else(|| "—".to_owned())),
        size: SharedString::from(size),
        related: related.to_vec(),
    }
}

#[must_use]
pub fn decode_image_file(path: &Path) -> Option<Arc<Image>> {
    let format = crate::common::widgets::image_format(path)?;
    let bytes = std::fs::read(path).ok()?;
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

#[must_use]
pub fn load_doc_tree_file(project_key: &str, slug: &str, rel: &Path) -> DocFile {
    let root = spec_dir_root(project_key).join(slug);
    let rel_str = rel.to_string_lossy();
    if is_image_artifact(&rel_str) {
        load_image_doc_file(&root, &rel_str, &[])
    } else {
        load_doc_file(&root, &rel_str, "文档", &[])
    }
}

#[must_use]
pub fn format_source_task_label(slug: &str, local_id: &str, title: &str) -> String {
    format!("{slug}/{local_id} {title}")
}

#[must_use]
pub fn source_task_label(project_key: &str, source_task_id: Option<&str>) -> Option<String> {
    let task_id = source_task_id.filter(|id| !id.is_empty())?;
    source_task_label_in(&crate::catalog::forge_home(), project_key, task_id)
}

#[must_use]
pub fn source_task_label_in(forge_root: &Path, project_key: &str, task_id: &str) -> Option<String> {
    if !forge_db_path(forge_root).exists() {
        return None;
    }
    let conn = forge_compose::open_forge_db_readonly(forge_root)
        .inspect_err(|error| {
            report_degraded(
                stderr_diag_sink(),
                "source_task_label",
                project_key,
                "none",
                &error.to_string(),
            );
        })
        .ok()?;
    let guard = conn
        .lock()
        .inspect_err(|error| {
            report_degraded(
                stderr_diag_sink(),
                "source_task_label",
                project_key,
                "none",
                &error.to_string(),
            );
        })
        .ok()?;
    let detail = task_detail(
        &guard,
        &TaskDetailInput {
            project_key,
            task_id,
        },
    )
    .ok()?;
    Some(format_source_task_label(
        &detail.card.slug,
        &detail.card.local_id,
        &detail.card.title,
    ))
}

fn load_project_paths(
    forge_root: &Path,
    project_key: &str,
    face: &'static str,
) -> Option<ProjectPaths> {
    production_reader(forge_root)
        .project_paths(&ProjectInput {
            project_key: project_key.to_owned(),
        })
        .inspect_err(|error| {
            report_degraded(
                stderr_diag_sink(),
                face,
                project_key,
                error.code(),
                &error.to_string(),
            );
        })
        .ok()
        .flatten()
}

#[must_use]
pub fn decision_doc_root_in(forge_root: &Path, project_key: &str) -> PathBuf {
    let Some(paths) = load_project_paths(forge_root, project_key, "decision_doc_root") else {
        return PathBuf::new();
    };
    doc_root_of(Path::new(&paths.forge_dir))
}

#[must_use]
pub fn list_project_worktrees(project_key: &str) -> Vec<WorktreeEntry> {
    list_project_worktrees_in(&crate::catalog::forge_home(), project_key, &SystemRunner)
}

#[must_use]
pub fn list_project_worktrees_in(
    forge_root: &Path,
    project_key: &str,
    runner: &dyn CommandRunner,
) -> Vec<WorktreeEntry> {
    let root = decision_doc_root_in(forge_root, project_key);
    if root.as_os_str().is_empty() {
        return Vec::new();
    }
    list_worktree_entries(runner, &root)
}

#[must_use]
pub fn commit_read_deps_with_reader(reader: &SharedReader, project_key: &str) -> CommitReadDeps {
    let Some(paths) = reader
        .project_paths(&ProjectInput {
            project_key: project_key.to_owned(),
        })
        .ok()
        .flatten()
    else {
        return CommitReadDeps {
            runner: Arc::new(SystemRunner),
            project_root: PathBuf::new(),
            ledger_worktree: None,
        };
    };
    CommitReadDeps {
        runner: Arc::new(SystemRunner),
        project_root: doc_root_of(Path::new(&paths.forge_dir)),
        ledger_worktree: (!paths.worktree_dir.is_empty()).then_some(paths.worktree_dir),
    }
}

#[must_use]
pub fn commit_read_deps(project_key: &str) -> CommitReadDeps {
    commit_read_deps_in(&crate::catalog::forge_home(), project_key)
}

#[must_use]
pub fn commit_read_deps_in(forge_root: &Path, project_key: &str) -> CommitReadDeps {
    let Some(paths) = load_project_paths(forge_root, project_key, "commit_read_deps") else {
        return CommitReadDeps {
            runner: Arc::new(SystemRunner),
            project_root: PathBuf::new(),
            ledger_worktree: None,
        };
    };
    CommitReadDeps {
        runner: Arc::new(SystemRunner),
        project_root: doc_root_of(Path::new(&paths.forge_dir)),
        ledger_worktree: (!paths.worktree_dir.is_empty()).then_some(paths.worktree_dir),
    }
}

pub struct StudioCommitSummaryLoader {
    forge_root: PathBuf,
    runner: Arc<dyn CommandRunner>,
}

impl std::fmt::Debug for StudioCommitSummaryLoader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StudioCommitSummaryLoader")
            .field("forge_root", &self.forge_root)
            .finish_non_exhaustive()
    }
}

impl StudioCommitSummaryLoader {
    #[must_use]
    pub fn new(forge_root: PathBuf, runner: Arc<dyn CommandRunner>) -> Self {
        Self { forge_root, runner }
    }
}

impl CommitSummaryLoader for StudioCommitSummaryLoader {
    fn load_summaries(
        &self,
        project_key: &str,
        hashes: &[String],
    ) -> Result<Vec<CommitSummary>, CommitReadError> {
        let deps = commit_read_deps_in(&self.forge_root, project_key);
        if deps.project_root.as_os_str().is_empty() && deps.ledger_worktree.is_none() {
            return Ok(Vec::new());
        }
        read_commit_summaries(
            self.runner.as_ref(),
            &deps.project_root,
            deps.ledger_worktree.as_deref(),
            hashes,
        )
    }
}

fn conn_poisoned() -> WriteFailure {
    WriteFailure {
        code: "ERR_CONN_POISONED".to_owned(),
        detail: "共享连接锁中毒".to_owned(),
    }
}

fn service_missing_detail(reason: Option<&str>) -> String {
    match reason.map(str::trim).filter(|text| !text.is_empty()) {
        Some(detail) => format!("内核服务句柄未就绪（{detail}）"),
        None => "内核服务句柄未就绪（FORGE_HOME 打开失败）".to_owned(),
    }
}

/// 取（或构造）组合根待裁决读写缝；页面经此拿 `DecisionSource` / `DecisionWrite`。
#[must_use]
pub fn decision_faces(cx: &mut gpui_kit::App) -> Arc<StudioDecisionFaces> {
    if let Some(handle) = cx.try_global::<StudioDecisionHandle>()
        && handle.0.is_available()
    {
        return Arc::clone(&handle.0);
    }
    let root = studio_forge_root(cx);
    let faces = Arc::new(decision_faces_at(
        &root,
        Arc::new(SystemRunner),
        Arc::new(SystemClock),
    ));
    if faces.is_available() {
        cx.set_global(StudioDecisionHandle(Arc::clone(&faces)));
    }
    faces
}

#[expect(
    clippy::too_many_lines,
    reason = "组合根一次装配全部读写缝（读源 / 写径 / Bug / 流转），拆分会割裂同一连接的组合"
)]
#[must_use]
pub fn decision_faces_at(
    forge_root: &Path,
    runner: Arc<dyn CommandRunner>,
    clock: Arc<dyn Clock>,
) -> StudioDecisionFaces {
    let root = forge_root.to_path_buf();
    match open_forge_db(forge_root, clock.as_ref()) {
        Ok(conn) => {
            let dispatch = DispatchService::new(Arc::clone(&conn), Arc::clone(&clock));
            let source = KernelDecisions::new(
                SpecService::from_shared(Arc::clone(&conn)),
                dispatch.clone(),
            );
            let timeline = KernelTimeline::new(
                SpecService::from_shared(Arc::clone(&conn)),
                dispatch.clone(),
            );
            let transition_and_resolve = task_transition_write(dispatch.clone());
            let accept = spec_accept_write(
                root.clone(),
                SpecService::from_shared(Arc::clone(&conn)),
                Arc::clone(&clock),
            );
            let reject = spec_reject_write(
                root.clone(),
                SpecService::from_shared(Arc::clone(&conn)),
                Arc::clone(&clock),
            );
            let derive_fix = derive_fix_write(dispatch.clone());
            let interrupt: TaskWrite = {
                let write = Arc::clone(&transition_and_resolve);
                Arc::new(move |project_key, task_id, note| {
                    write(project_key, task_id, TaskStatus::Interrupted, note)
                })
            };
            let transition: SpecStatusWrite = {
                let specs = SpecService::from_shared(Arc::clone(&conn));
                let clock = Arc::clone(&clock);
                let forge_root = root.clone();
                Arc::new(move |project_key, slug, to, note| {
                    let writer = FsDocWriter {
                        project_root: decision_doc_root_in(&forge_root, project_key),
                    };
                    transition_spec_write(
                        &specs,
                        &writer,
                        clock.as_ref(),
                        project_key,
                        slug,
                        to,
                        if note.is_empty() { None } else { Some(note) },
                    )
                })
            };
            let roadmap_transition: RoadmapStatusWrite = {
                let specs = SpecService::from_shared(Arc::clone(&conn));
                let clock = Arc::clone(&clock);
                Arc::new(move |project_key, slug, to, note| {
                    roadmap_transition_write(&specs, clock.as_ref(), project_key, slug, to, note)
                })
            };
            let milestone_transition: MilestoneStatusWrite = {
                let specs = SpecService::from_shared(Arc::clone(&conn));
                let clock = Arc::clone(&clock);
                Arc::new(move |milestone_id, to, note| {
                    milestone_transition_write(&specs, clock.as_ref(), milestone_id, to, note)
                })
            };
            let roadmap_ac_met: RoadmapAcMetWrite = {
                let specs = SpecService::from_shared(Arc::clone(&conn));
                let clock = Arc::clone(&clock);
                Arc::new(move |project_key, slug, ac_id, met| {
                    specs
                        .set_roadmap_ac_met(project_key, slug, ac_id, met, clock.now())
                        .map(|_| ())
                        .map_err(|error| WriteFailure {
                            code: error.code.as_str().to_owned(),
                            detail: error.to_string(),
                        })
                })
            };
            let milestone_ac_met: MilestoneAcMetWrite = {
                let specs = SpecService::from_shared(Arc::clone(&conn));
                let clock = Arc::clone(&clock);
                Arc::new(move |milestone_id, ac_id, met| {
                    specs
                        .set_milestone_ac_met(milestone_id, ac_id, met, clock.now())
                        .map(|_| ())
                        .map_err(|error| WriteFailure {
                            code: error.code.as_str().to_owned(),
                            detail: error.to_string(),
                        })
                })
            };
            let task_transition: TaskStatusWrite = {
                let write = Arc::clone(&transition_and_resolve);
                Arc::new(move |project_key, task_id, to_status, note| {
                    let reason = if note.trim().is_empty() {
                        "人工切换"
                    } else {
                        note.trim()
                    };
                    write(project_key, task_id, to_status, reason)
                })
            };
            let bug_resolve: BugResolveWrite = {
                let service = Arc::new(BugService::from_parts(
                    Arc::clone(&conn),
                    Arc::clone(&runner),
                    Arc::clone(&clock),
                ));
                let runner = Arc::clone(&runner);
                let forge_root = root;
                Arc::new(move |project_key, bug_id, outcome| {
                    resolve_bug_write(
                        &forge_root,
                        &service,
                        runner.as_ref(),
                        project_key,
                        bug_id,
                        outcome,
                    )
                })
            };
            let bugs = ProjectBugs::new(BugService::from_parts(conn, runner, clock));
            StudioDecisionFaces {
                source: Some(source),
                timeline: Some(timeline),
                accept: Some(accept),
                reject: Some(reject),
                derive_fix: Some(derive_fix),
                interrupt: Some(interrupt),
                bugs: Some(bugs),
                transition: Some(transition),
                roadmap_transition: Some(roadmap_transition),
                milestone_transition: Some(milestone_transition),
                roadmap_ac_met: Some(roadmap_ac_met),
                milestone_ac_met: Some(milestone_ac_met),
                task_transition: Some(task_transition),
                bug_resolve: Some(bug_resolve),
                schedule_dispatch: Some(dispatch),
                unavailable_reason: None,
            }
        }
        Err(error) => degraded_faces(&error.to_string()),
    }
}

fn derive_fix_write(dispatch: DispatchService) -> FixWrite {
    Arc::new(move |project_key, task_id, title| {
        dispatch
            .with_event_log(|conn, clock| {
                let detail = match task_detail(
                    conn,
                    &TaskDetailInput {
                        project_key,
                        task_id,
                    },
                ) {
                    Ok(detail) => detail,
                    Err(error) => {
                        return Ok(Err(WriteFailure {
                            code: error.code().to_owned(),
                            detail: error.to_string(),
                        }));
                    }
                };
                if has_live_successor(conn, task_id)? {
                    return Ok(Err(WriteFailure {
                        code: "ERR_LIVE_FIX_CARD_EXISTS".to_owned(),
                        detail: format!(
                            "任务 {}/{} 已存在活跃修复卡，无需重复派生",
                            detail.card.slug, detail.card.local_id
                        ),
                    }));
                }
                let fix = match create_blocked_fix_card(
                    conn,
                    clock,
                    &BlockedFixCardInput {
                        project_key,
                        slug: &detail.card.slug,
                        source_local_id: &detail.card.local_id,
                        blocked_reason: &format!("待裁决手动派生修复卡：{title}"),
                    },
                ) {
                    Ok(fix) => fix,
                    Err(error) => {
                        return Ok(Err(WriteFailure {
                            code: error.code().to_owned(),
                            detail: error.to_string(),
                        }));
                    }
                };
                let resolve_reason = format!("手动派生修复卡：{}", fix.local_id);
                if let Err(error) = resolve_open_kinds(
                    conn,
                    clock,
                    project_key,
                    &detail.card.slug,
                    task_id,
                    &BLOCKED_KINDS,
                    &resolve_reason,
                ) {
                    report_degraded(
                        stderr_diag_sink(),
                        "derive_fix_escalation",
                        project_key,
                        error.code(),
                        &error.to_string(),
                    );
                }
                Ok(Ok(fix.local_id))
            })
            .map_err(|error| WriteFailure {
                code: error.code().to_owned(),
                detail: error.to_string(),
            })?
    })
}

fn task_transition_write(dispatch: DispatchService) -> TaskStatusWrite {
    Arc::new(move |project_key, task_id, to_status, reason| {
        dispatch
            .with_event_log(|conn, clock| {
                let outcome = match transition_human(
                    conn,
                    clock,
                    &TransitionInput {
                        project_key,
                        task_id,
                        to_status,
                        reason,
                    },
                    AuditActor::Ui,
                ) {
                    Ok(outcome) => outcome,
                    Err(error) => {
                        return Ok(Err(WriteFailure {
                            code: error.code().to_owned(),
                            detail: error.to_string(),
                        }));
                    }
                };
                if !kinds_for_left_status(outcome.from_status, to_status).is_empty() {
                    let result = task_detail(
                        conn,
                        &TaskDetailInput {
                            project_key,
                            task_id,
                        },
                    )
                    .map_err(|error| (error.code(), error.to_string()))
                    .and_then(|detail| {
                        resolve_on_status_leave(
                            conn,
                            clock,
                            &StatusLeaveInput {
                                project_key,
                                slug: &detail.card.slug,
                                task_id,
                                from: outcome.from_status,
                                to: to_status,
                                reason,
                            },
                        )
                        .map_err(|error| (error.code(), error.to_string()))
                    });
                    if let Err((code, detail)) = result {
                        report_degraded(
                            stderr_diag_sink(),
                            "transition_task_escalation",
                            project_key,
                            code,
                            &detail,
                        );
                    }
                }
                if !outcome.restored.is_empty() {
                    let auto_reason = format!("关联流转触发自动恢复：{reason}");
                    if let Err(error) = resolve_for_restored(
                        conn,
                        clock,
                        project_key,
                        &outcome.restored,
                        &auto_reason,
                    ) {
                        report_degraded(
                            stderr_diag_sink(),
                            "transition_task_escalation",
                            project_key,
                            error.code(),
                            &error.to_string(),
                        );
                    }
                }
                Ok(Ok(()))
            })
            .map_err(|_| conn_poisoned())?
    })
}

fn degraded_faces(detail: &str) -> StudioDecisionFaces {
    report_degraded(stderr_diag_sink(), "decision_faces", "-", "none", detail);
    StudioDecisionFaces {
        source: None,
        timeline: None,
        accept: None,
        reject: None,
        derive_fix: None,
        interrupt: None,
        bugs: None,
        transition: None,
        roadmap_transition: None,
        milestone_transition: None,
        roadmap_ac_met: None,
        milestone_ac_met: None,
        task_transition: None,
        bug_resolve: None,
        schedule_dispatch: None,
        unavailable_reason: Some(detail.to_owned()),
    }
}

/// 验收通过写闭包：awaiting_acceptance → completed（人专边，UI 面）。
fn spec_accept_write(forge_root: PathBuf, specs: SpecService, clock: Arc<dyn Clock>) -> SpecWrite {
    Arc::new(move |project_key, slug| {
        let writer = FsDocWriter {
            project_root: decision_doc_root_in(&forge_root, project_key),
        };
        transition_spec_write(
            &specs,
            &writer,
            clock.as_ref(),
            project_key,
            slug,
            SpecStatus::Completed,
            None,
        )
    })
}

/// 打回写闭包：awaiting_acceptance → in_progress（须填说明边，UI 面）。
fn spec_reject_write(
    forge_root: PathBuf,
    specs: SpecService,
    clock: Arc<dyn Clock>,
) -> SpecNoteWrite {
    Arc::new(move |project_key, slug, note| {
        let writer = FsDocWriter {
            project_root: decision_doc_root_in(&forge_root, project_key),
        };
        transition_spec_write(
            &specs,
            &writer,
            clock.as_ref(),
            project_key,
            slug,
            SpecStatus::InProgress,
            Some(note),
        )
    })
}

impl StudioDecisionFaces {
    #[must_use]
    pub const fn is_available(&self) -> bool {
        self.unavailable_reason.is_none()
    }

    fn write_unavailable(&self) -> WriteFailure {
        WriteFailure {
            code: "ERR_STUDIO_SERVICE_UNAVAILABLE".to_owned(),
            detail: service_missing_detail(self.unavailable_reason.as_deref()),
        }
    }

    fn load_unavailable(&self) -> LoadFailure {
        LoadFailure {
            code: "ERR_STUDIO_SERVICE_UNAVAILABLE",
            detail: service_missing_detail(self.unavailable_reason.as_deref()),
        }
    }
}

impl OpenBugSource for StudioDecisionFaces {
    fn open_bugs_top(&self, project_key: &str, limit: u64) -> Result<BugTopPage, LoadFailure> {
        let Some(source) = self.bugs.as_ref() else {
            return Err(self.load_unavailable());
        };
        source.open_bugs_top(project_key, limit)
    }
}

impl StudioDecisionFaces {
    /// 规格状态流转写缝（状态 pill 弹窗确认落点）：`note` 空串按无说明边收敛。
    pub fn transition_spec_status(
        &self,
        project_key: &str,
        slug: &str,
        to: SpecStatus,
        note: &str,
    ) -> Result<(), WriteFailure> {
        let Some(write) = self.transition.as_ref() else {
            return Err(self.write_unavailable());
        };
        write(project_key, slug, to, note)
    }

    /// Roadmap 流转写缝（透视页状态 pill 弹窗确认落点）：`note` 空串按无说明边收敛。
    pub fn transition_roadmap_status(
        &self,
        project_key: &str,
        slug: &str,
        to: ObjectiveStatus,
        note: &str,
    ) -> Result<(), WriteFailure> {
        let Some(write) = self.roadmap_transition.as_ref() else {
            return Err(self.write_unavailable());
        };
        write(project_key, slug, to, note)
    }

    /// 里程碑流转写缝（里程碑页状态 pill 弹窗确认落点）：`note` 空串按无说明边收敛。
    pub fn transition_milestone_status(
        &self,
        milestone_id: &str,
        to: ObjectiveStatus,
        note: &str,
    ) -> Result<(), WriteFailure> {
        let Some(write) = self.milestone_transition.as_ref() else {
            return Err(self.write_unavailable());
        };
        write(milestone_id, to, note)
    }

    pub fn set_roadmap_ac_met(
        &self,
        project_key: &str,
        roadmap_slug: &str,
        ac_id: &str,
        met: bool,
    ) -> Result<(), WriteFailure> {
        let Some(write) = self.roadmap_ac_met.as_ref() else {
            return Err(self.write_unavailable());
        };
        write(project_key, roadmap_slug, ac_id, met)
    }

    pub fn set_milestone_ac_met(
        &self,
        milestone_id: &str,
        ac_id: &str,
        met: bool,
    ) -> Result<(), WriteFailure> {
        let Some(write) = self.milestone_ac_met.as_ref() else {
            return Err(self.write_unavailable());
        };
        write(milestone_id, ac_id, met)
    }

    pub fn transition_task_status(
        &self,
        project_key: &str,
        task_id: &str,
        to: TaskStatus,
        note: &str,
    ) -> Result<(), WriteFailure> {
        let Some(write) = self.task_transition.as_ref() else {
            return Err(self.write_unavailable());
        };
        write(project_key, task_id, to, note)
    }

    pub fn resolve_bug_status(
        &self,
        project_key: &str,
        bug_id: &str,
        outcome: BugTransitionOutcome,
    ) -> Result<(), WriteFailure> {
        let Some(write) = self.bug_resolve.as_ref() else {
            return Err(self.write_unavailable());
        };
        write(project_key, bug_id, outcome)
    }
}

impl DecisionSource for StudioDecisionFaces {
    fn decisions(&self, project_key: &str) -> Result<Vec<DecisionItem>, LoadFailure> {
        let Some(source) = self.source.as_ref() else {
            return Err(self.load_unavailable());
        };
        source.decisions(project_key)
    }
}

impl TimelineSource for StudioDecisionFaces {
    fn timeline(
        &self,
        project_key: &str,
        filter: &TimelineFilter,
        offset: u64,
        limit: u64,
    ) -> Result<TimelinePage, LoadFailure> {
        let Some(source) = self.timeline.as_ref() else {
            return Err(self.load_unavailable());
        };
        source.timeline(project_key, filter, offset, limit)
    }

    fn audit(
        &self,
        project_key: &str,
        offset: u64,
        limit: u64,
    ) -> Result<TimelinePage, LoadFailure> {
        let Some(source) = self.timeline.as_ref() else {
            return Err(self.load_unavailable());
        };
        source.audit(project_key, offset, limit)
    }
}

impl DecisionWrite for StudioDecisionFaces {
    fn accept_spec(&self, project_key: &str, slug: &str) -> Result<(), WriteFailure> {
        let Some(write) = self.accept.as_ref() else {
            return Err(self.write_unavailable());
        };
        write(project_key, slug)
    }

    fn reject_spec(&self, project_key: &str, slug: &str, note: &str) -> Result<(), WriteFailure> {
        let Some(write) = self.reject.as_ref() else {
            return Err(self.write_unavailable());
        };
        write(project_key, slug, note)
    }

    fn derive_fix_card(
        &self,
        project_key: &str,
        task_id: &str,
        title: &str,
    ) -> Result<String, WriteFailure> {
        let Some(write) = self.derive_fix.as_ref() else {
            return Err(self.write_unavailable());
        };
        write(project_key, task_id, title)
    }

    fn interrupt_task(
        &self,
        project_key: &str,
        task_id: &str,
        note: &str,
    ) -> Result<(), WriteFailure> {
        let Some(write) = self.interrupt.as_ref() else {
            return Err(self.write_unavailable());
        };
        write(project_key, task_id, note)
    }

    fn ignore_undelivered(&self, project_key: &str, attempt_id: &str) -> Result<(), WriteFailure> {
        let Some(dispatch) = self.schedule_dispatch.as_ref() else {
            return Err(self.write_unavailable());
        };
        map_dispatch_err(dispatch.with_event_log(|conn, clock| {
            forge_dispatch::pending::ignore_undelivered_attempt(
                conn,
                clock,
                project_key,
                attempt_id,
            )
        }))
    }

    fn requeue_undelivered(&self, project_key: &str, attempt_id: &str) -> Result<(), WriteFailure> {
        let Some(dispatch) = self.schedule_dispatch.as_ref() else {
            return Err(self.write_unavailable());
        };
        map_dispatch_err(dispatch.with_event_log(|conn, clock| {
            forge_dispatch::pending::settle_undelivered_attempt(
                conn,
                clock,
                project_key,
                attempt_id,
                TaskStatus::Pending,
                "待裁决：未收到启动信号，转待处理",
            )
        }))
    }

    fn interrupt_undelivered(
        &self,
        project_key: &str,
        attempt_id: &str,
    ) -> Result<(), WriteFailure> {
        let Some(dispatch) = self.schedule_dispatch.as_ref() else {
            return Err(self.write_unavailable());
        };
        map_dispatch_err(dispatch.with_event_log(|conn, clock| {
            forge_dispatch::pending::settle_undelivered_attempt(
                conn,
                clock,
                project_key,
                attempt_id,
                TaskStatus::Interrupted,
                "待裁决：未收到启动信号，转中断",
            )
        }))
    }

    fn transition_spec(
        &self,
        project_key: &str,
        slug: &str,
        to: SpecStatus,
        note: &str,
    ) -> Result<(), WriteFailure> {
        self.transition_spec_status(project_key, slug, to, note)
    }

    fn transition_task(
        &self,
        project_key: &str,
        task_id: &str,
        to: TaskStatus,
        note: &str,
    ) -> Result<(), WriteFailure> {
        self.transition_task_status(project_key, task_id, to, note)
    }

    fn resolve_bug(
        &self,
        project_key: &str,
        bug_id: &str,
        outcome: BugTransitionOutcome,
    ) -> Result<(), WriteFailure> {
        self.resolve_bug_status(project_key, bug_id, outcome)
    }
}

fn map_dispatch_err<T>(result: Result<T, DispatchError>) -> Result<T, WriteFailure> {
    result.map_err(|error| WriteFailure {
        code: error.code().to_owned(),
        detail: error.to_string(),
    })
}

impl StudioDecisionFaces {
    fn with_schedule_log<T>(
        &self,
        op: impl FnOnce(&ScheduleLog<'_>) -> Result<T, DispatchError>,
    ) -> Result<T, WriteFailure> {
        let Some(dispatch) = self.schedule_dispatch.as_ref() else {
            return Err(self.write_unavailable());
        };
        map_dispatch_err(dispatch.with_event_log(|conn, clock| op(&ScheduleLog::new(conn, clock))))
    }
}

impl ScheduleWrite for StudioDecisionFaces {
    fn create_chain(&self, project_key: &str, slugs: &[String]) -> Result<(), WriteFailure> {
        self.with_schedule_log(|log| log.create_chain(project_key, slugs).map(|_| ()))
    }

    fn update_chain(
        &self,
        project_key: &str,
        chain_id: &str,
        append: &[String],
        remove: &[String],
    ) -> Result<(), WriteFailure> {
        self.with_schedule_log(|log| {
            log.update_chain(
                project_key,
                Some(chain_id),
                &ScheduleUpdate {
                    append: append.to_vec(),
                    remove: remove.to_vec(),
                },
            )
            .map(|_| ())
        })
    }

    fn reorder_chain(
        &self,
        project_key: &str,
        chain_id: &str,
        slugs: &[String],
    ) -> Result<(), WriteFailure> {
        self.with_schedule_log(|log| {
            log.reorder_chain(project_key, Some(chain_id), slugs)
                .map(|_| ())
        })
    }

    fn stop_chain(
        &self,
        project_key: &str,
        chain_id: &str,
        reason: &str,
    ) -> Result<(), WriteFailure> {
        self.with_schedule_log(|log| {
            log.stop_chain(project_key, Some(chain_id), reason, false)
                .map(|_| ())
        })
    }
}

fn expand_short_commit_hash(
    forge_root: &Path,
    runner: &dyn CommandRunner,
    project_key: &str,
    raw: &str,
) -> Result<String, WriteFailure> {
    let trimmed = raw.trim();
    if trimmed.len() < 7 || trimmed.len() > 40 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        let invalid = ProjectError::CommitHashInvalid(trimmed.to_owned());
        return Err(WriteFailure {
            code: invalid.code().to_owned(),
            detail: format!("提交哈希须为至少 7 位十六进制字符：{trimmed}"),
        });
    }
    let project_root = decision_doc_root_in(forge_root, project_key);
    let cwd = (!project_root.as_os_str().is_empty()).then_some(project_root.as_path());
    let rev = format!("{trimmed}^{{commit}}");
    let output = runner
        .run("git", &["rev-parse", "--verify", &rev], cwd)
        .map_err(|error| {
            let invalid = ProjectError::CommitHashInvalid(trimmed.to_owned());
            WriteFailure {
                code: invalid.code().to_owned(),
                detail: format!("git rev-parse 执行失败：{error}"),
            }
        })?;
    if output.code != 0 {
        let invalid = ProjectError::CommitHashInvalid(trimmed.to_owned());
        return Err(WriteFailure {
            code: invalid.code().to_owned(),
            detail: format!("无法解析提交哈希：{trimmed}"),
        });
    }
    let expanded = output.stdout.trim().to_ascii_lowercase();
    if expanded.len() != 40
        || !expanded
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        let invalid = ProjectError::CommitHashInvalid(trimmed.to_owned());
        return Err(WriteFailure {
            code: invalid.code().to_owned(),
            detail: format!("git rev-parse 返回非法哈希：{expanded}"),
        });
    }
    Ok(expanded)
}

fn resolve_bug_write(
    forge_root: &Path,
    service: &BugService,
    runner: &dyn CommandRunner,
    project_key: &str,
    bug_id: &str,
    outcome: BugTransitionOutcome,
) -> Result<(), WriteFailure> {
    let input = match outcome {
        BugTransitionOutcome::Fixed {
            commit_hash,
            fix_approach,
        } => {
            let expanded = expand_short_commit_hash(forge_root, runner, project_key, &commit_hash)?;
            ResolveBugInput {
                project_key: project_key.to_owned(),
                bug_id: bug_id.to_owned(),
                outcome: BugOutcome::Fixed,
                commit_hash: Some(expanded),
                fix_approach: Some(fix_approach),
                unresolved_reason: None,
                close_kind: None,
                close_reason: None,
                duplicate_of: None,
            }
        }
        BugTransitionOutcome::Unresolved { reason } => ResolveBugInput {
            project_key: project_key.to_owned(),
            bug_id: bug_id.to_owned(),
            outcome: BugOutcome::Unresolved,
            commit_hash: None,
            fix_approach: None,
            unresolved_reason: Some(reason),
            close_kind: None,
            close_reason: None,
            duplicate_of: None,
        },
        BugTransitionOutcome::Closed {
            kind,
            reason,
            duplicate_of,
        } => ResolveBugInput {
            project_key: project_key.to_owned(),
            bug_id: bug_id.to_owned(),
            outcome: BugOutcome::Closed,
            commit_hash: None,
            fix_approach: None,
            unresolved_reason: None,
            close_kind: Some(kind),
            close_reason: Some(reason),
            duplicate_of,
        },
    };
    service
        .resolve_bug(&input, &SessionContext::default())
        .map(|_| ())
        .map_err(|error| WriteFailure {
            code: error.code().to_owned(),
            detail: error.to_string(),
        })
}

/// Roadmap 流转写径（透视页状态 pill 弹窗确认落点）：slug 解析为 id 后走内核
/// 边表校验写径；`note` 空串按无说明边收敛。
fn roadmap_transition_write(
    specs: &SpecService,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
    to: ObjectiveStatus,
    note: &str,
) -> Result<(), WriteFailure> {
    let roadmap = specs
        .get_roadmap(project_key, slug)
        .map_err(|error| WriteFailure {
            code: error.code.as_str().to_owned(),
            detail: error.to_string(),
        })?
        .ok_or_else(|| WriteFailure {
            code: SpecErrorCode::RoadmapUnknown.as_str().to_owned(),
            detail: format!("roadmap 缺席：{slug}"),
        })?;
    specs
        .transition_roadmap(
            &TransitionRoadmapInput {
                roadmap_id: roadmap.id,
                to,
                note: if note.is_empty() {
                    None
                } else {
                    Some(note.to_owned())
                },
                actor: TransitionActor::Ui,
            },
            clock.now(),
        )
        .map(|_| ())
        .map_err(|error| WriteFailure {
            code: error.code.as_str().to_owned(),
            detail: error.to_string(),
        })
}

/// 里程碑流转写径（里程碑页状态 pill 弹窗确认落点）：milestone_id 直走内核
/// 边表校验写径；`note` 空串按无说明边收敛。
fn milestone_transition_write(
    specs: &SpecService,
    clock: &dyn Clock,
    milestone_id: &str,
    to: ObjectiveStatus,
    note: &str,
) -> Result<(), WriteFailure> {
    specs
        .transition_milestone(
            &TransitionMilestoneInput {
                milestone_id: milestone_id.to_owned(),
                to,
                note: if note.is_empty() {
                    None
                } else {
                    Some(note.to_owned())
                },
                actor: TransitionActor::Ui,
            },
            clock.now(),
        )
        .map(|_| ())
        .map_err(|error| WriteFailure {
            code: error.code.as_str().to_owned(),
            detail: error.to_string(),
        })
}

/// 规格流转写径（验收通过 / 打回共用）：人专边按 UI 面校验，typed 错误码上抛。
fn transition_spec_write(
    specs: &SpecService,
    writer: &FsDocWriter,
    clock: &dyn Clock,
    project_key: &str,
    slug: &str,
    to: SpecStatus,
    note: Option<&str>,
) -> Result<(), WriteFailure> {
    specs
        .transition_spec(
            &TransitionSpecInput {
                project_key: project_key.to_owned(),
                slug: slug.to_owned(),
                to,
                note: note.map(str::to_owned),
                actor: TransitionActor::Ui,
            },
            writer,
            clock.now(),
        )
        .map(|_| ())
        .map_err(|error| WriteFailure {
            code: error.code.as_str().to_owned(),
            detail: error.to_string(),
        })
}
fn registered_projects(
    forge_root: &Path,
    face: &str,
    sink: &ReadDiagSink,
) -> Option<Vec<ProjectSummary>> {
    if !forge_db_path(forge_root).exists() {
        return Some(Vec::new());
    }
    let conn = forge_compose::open_forge_db_readonly(forge_root)
        .inspect_err(|error| report_degraded(sink, face, "-", "none", &error.to_string()))
        .ok()?;
    let guard = conn
        .lock()
        .inspect_err(|error| report_degraded(sink, face, "-", "none", &error.to_string()))
        .ok()?;
    let projects = kernel_list_projects(&guard, &ProjectCounters::default())
        .inspect_err(|error| report_degraded(sink, face, "-", "none", &error.to_string()))
        .ok()?;
    drop(guard);
    Some(projects)
}

/// 壳级计数读入口：登记项目走内核读面，聚合计数走读模型 `shell_status` 一次调用
/// （studio-shell-common 2.3），同一次返回按项目粒度拆成投影供缓存种子。
/// 失败按零收敛（壳级计数只装饰，不阻断首屏），失败分支经 sink 记结构化诊断。
#[must_use]
pub fn load_shell_counts(
    forge_root: &Path,
    reader: &SharedReader,
    sink: &ReadDiagSink,
) -> ShellCountsLoad {
    let zero = ShellCountsLoad::default();
    let Some(projects) = registered_projects(forge_root, "load_shell_counts", sink) else {
        return zero;
    };
    let project_keys: Vec<String> = projects.into_iter().map(|p| p.project_key).collect();
    let project_field = if project_keys.is_empty() {
        "-".to_owned()
    } else {
        project_keys.join(",")
    };
    reader
        .shell_status(&ShellStatusInput { project_keys })
        .map_or_else(
            |error| {
                report_degraded(
                    sink,
                    "load_shell_counts",
                    &project_field,
                    error.code(),
                    &error.to_string(),
                );
                zero
            },
            |status| ShellCountsLoad {
                counts: ShellCounts {
                    pending: status.pending_total,
                    workers: status.workers_running,
                    slots: status.max_slots,
                },
                projects: status
                    .projects
                    .into_iter()
                    .map(|project| {
                        (
                            project.project_key.clone(),
                            ProjectCounts {
                                pending: project.pending,
                                open_bugs: project.open_bugs,
                                running_workers: project.running_workers,
                            },
                        )
                    })
                    .collect(),
            },
        )
}

/// 单项目壳计数读入口（spec G5：按 (kind=ShellStatus, key=project) 精确重读）。
/// 失败按零收敛，与 `load_shell_counts` 同口径。
#[must_use]
pub fn shell_project_counts(reader: &SharedReader, project_key: &str) -> ProjectCounts {
    reader
        .shell_status(&ShellStatusInput {
            project_keys: vec![project_key.to_owned()],
        })
        .ok()
        .and_then(|status| {
            status
                .projects
                .into_iter()
                .find(|project| project.project_key == project_key)
        })
        .map_or(ProjectCounts::default(), |project| ProjectCounts {
            pending: project.pending,
            open_bugs: project.open_bugs,
            running_workers: project.running_workers,
        })
}

/// 项目清单读入口：登记项目走 forge-project `list_projects` 读面（键 / 名称 /
/// 主工作区），三类计数走读模型 `shell_status` 同一投影，与壳徽标同值
/// （studio-shell-common 3.1）。失败按空清单收敛（弹层只装饰，不阻断首屏），
/// 失败分支经 sink 记结构化诊断。
#[must_use]
pub fn list_projects(
    forge_root: &Path,
    reader: &SharedReader,
    sink: &ReadDiagSink,
) -> Vec<ProjectRow> {
    let Some(summaries) = registered_projects(forge_root, "list_projects", sink) else {
        return Vec::new();
    };
    let project_field = if summaries.is_empty() {
        "-".to_owned()
    } else {
        summaries
            .iter()
            .map(|s| s.project_key.clone())
            .collect::<Vec<_>>()
            .join(",")
    };
    let project_keys = summaries.iter().map(|s| s.project_key.clone()).collect();
    let by_key: HashMap<String, forge_dispatch::studio_read::ProjectStatus> =
        match reader.shell_status(&ShellStatusInput { project_keys }) {
            Ok(status) => status
                .projects
                .into_iter()
                .map(|project| (project.project_key.clone(), project))
                .collect(),
            Err(error) => {
                report_degraded(
                    sink,
                    "list_projects",
                    &project_field,
                    error.code(),
                    &error.to_string(),
                );
                HashMap::new()
            }
        };
    summaries
        .into_iter()
        .map(|summary| {
            let status = by_key.get(&summary.project_key);
            ProjectRow {
                key: summary.project_key,
                title: summary.title,
                path: summary.workdir.unwrap_or_default(),
                pending: status.map_or(0, |s| s.pending),
                bugs: status.map_or(0, |s| s.open_bugs),
                running: status.map_or(0, |s| s.running_workers),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use chrono::Utc;
    use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
    use forge_project::service::{BugService, RecordBugInput, SessionContext};
    use forge_spec::doc_writer::FsDocWriter;
    use forge_spec::machines::SpecStatus;
    use forge_spec::service::SpecService;
    use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};

    use super::*;

    struct TestClock;
    impl Clock for TestClock {
        fn now(&self) -> chrono::DateTime<Utc> {
            Utc::now()
        }
    }

    struct FailRunner;
    impl CommandRunner for FailRunner {
        fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
            Err(RunError {
                message: "test runner never runs".to_owned(),
                timed_out: false,
            })
        }
    }

    fn reader_of(root: &Path) -> SharedReader {
        production_reader(root)
    }

    fn seed_projects(specs: &SpecService, keys: &[&str]) {
        for key in keys {
            specs
                .shared_conn()
                .lock()
                .expect("连接锁")
                .execute(
                    "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
                     VALUES ('p-' || ?1, ?1, '项目', '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                    [key],
                )
                .expect("预置项目行");
        }
    }

    fn spec_to_awaiting_acceptance(
        specs: &SpecService,
        writer: &FsDocWriter,
        key: &str,
        slug: &str,
    ) {
        for to in [
            SpecStatus::AwaitingApproval,
            SpecStatus::Approved,
            SpecStatus::InProgress,
            SpecStatus::AwaitingAcceptance,
        ] {
            specs
                .transition_spec(
                    &TransitionSpecInput {
                        project_key: key.to_owned(),
                        slug: slug.to_owned(),
                        to,
                        note: None,
                        actor: TransitionActor::PluginTool,
                    },
                    writer,
                    TestClock.now(),
                )
                .expect("流转 spec");
        }
    }

    #[test]
    fn roadmap_absent_transition_reports_kernel_typed_code() {
        let root = tempfile::tempdir().expect("临时根");
        let conn = open_forge_db(root.path(), &TestClock).expect("建库");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        seed_projects(&specs, &["proj-a"]);
        let clock: Arc<dyn Clock> = Arc::new(TestClock);
        let write_specs = SpecService::from_shared(Arc::clone(&conn));
        let faces = StudioDecisionFaces {
            source: None,
            timeline: None,
            accept: None,
            reject: None,
            derive_fix: None,
            interrupt: None,
            bugs: None,
            transition: None,
            roadmap_transition: Some(Arc::new(move |project_key, slug, to, note| {
                roadmap_transition_write(&write_specs, clock.as_ref(), project_key, slug, to, note)
            })),
            milestone_transition: None,
            roadmap_ac_met: None,
            milestone_ac_met: None,
            task_transition: None,
            bug_resolve: None,
            schedule_dispatch: None,
            unavailable_reason: None,
        };
        let error = faces
            .transition_roadmap_status("proj-a", "no-roadmap", ObjectiveStatus::Completed, "")
            .expect_err("roadmap 缺席应失败");
        assert_eq!(
            error.code,
            SpecErrorCode::RoadmapUnknown.as_str(),
            "roadmap 缺席的写失败码必须取内核 typed 码"
        );
    }

    #[test]
    fn empty_database_loads_zero_counts_with_kernel_slots() {
        let root = tempfile::tempdir().expect("临时根");
        open_forge_db(root.path(), &TestClock).expect("建库");
        let counts = load_shell_counts(root.path(), &reader_of(root.path()), stderr_diag_sink());
        assert_eq!(
            counts.counts,
            ShellCounts {
                pending: 0,
                workers: 0,
                slots: 4
            }
        );
        assert!(counts.projects.is_empty(), "空登记清单无按项目拆分投影");
    }

    #[test]
    fn pending_counts_awaiting_acceptance_spec_bug_stays_out_of_badge() {
        let root = tempfile::tempdir().expect("临时根");
        let conn = open_forge_db(root.path(), &TestClock).expect("建库");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        seed_projects(&specs, &["proj-a", "proj-b"]);
        let writer = FsDocWriter {
            project_root: root.path().join("project"),
        };
        specs
            .create_spec(
                &CreateSpecInput {
                    project_key: "proj-a".to_owned(),
                    slug: "spec-awaiting".to_owned(),
                    title: "待验收".to_owned(),
                    tiers: None,
                    goals: vec![GoalInput {
                        title: "G".to_owned(),
                        brief: None,
                        acs: vec!["AC".to_owned()],
                    }],
                    doc_rel_path: None,
                    doc_content: None,
                    milestone_id: None,
                },
                &writer,
                TestClock.now(),
            )
            .expect("建 spec");
        spec_to_awaiting_acceptance(&specs, &writer, "proj-a", "spec-awaiting");
        let bugs =
            BugService::from_parts(Arc::clone(&conn), Arc::new(FailRunner), Arc::new(TestClock));
        bugs.record_bug(
            &RecordBugInput {
                branch: None,
                commit_hash: None,
                project_key: "proj-b".to_owned(),
                summary: "开放缺陷".to_owned(),
                bug_desc: "描述".to_owned(),
                trigger_desc: "触发".to_owned(),
                expected: "预期".to_owned(),
                actual: "实际".to_owned(),
                suspected: None,
                error_type: None,
                recurrence_of: None,
                source_task_id: None,
                container_slug: None,
            },
            &SessionContext::default(),
        )
        .expect("记 bug");

        let counts = load_shell_counts(root.path(), &reader_of(root.path()), stderr_diag_sink());
        assert_eq!(
            counts.counts.pending, 1,
            "待验收 spec 计入待裁决，开放 bug 不入徽标和"
        );
        assert_eq!(counts.counts.workers, 0);
        assert_eq!(counts.counts.slots, 4);
        let b = counts
            .projects
            .iter()
            .find(|(key, _)| key == "proj-b")
            .expect("proj-b 投影");
        assert_eq!(b.1.pending, 0, "开放 bug 不入 pending");
        let a = counts
            .projects
            .iter()
            .find(|(key, _)| key == "proj-a")
            .expect("proj-a 投影");
        assert_eq!(a.1.pending, 1, "按项目拆 key：proj-a 持有自身待裁决数");
    }

    fn seed_project_row(root: &Path, key: &str, title: &str) {
        open_forge_db(root, &TestClock)
            .expect("建库")
            .lock()
            .expect("连接锁")
            .execute(
                "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
                 VALUES (?1, ?1, ?2, '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                [key, title],
            )
            .expect("预置项目行");
    }

    #[test]
    fn empty_registry_yields_no_rows() {
        let root = tempfile::tempdir().expect("临时根");
        assert_eq!(
            list_projects(root.path(), &reader_of(root.path()), stderr_diag_sink()),
            Vec::new()
        );
    }

    #[test]
    fn rows_carry_title_and_counts_from_read_faces() {
        let root = tempfile::tempdir().expect("临时根");
        seed_project_row(root.path(), "proj-a", "项目甲");
        seed_project_row(root.path(), "proj-b", "项目乙");
        let conn = open_forge_db(root.path(), &TestClock).expect("开库");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        let writer = FsDocWriter {
            project_root: root.path().join("project"),
        };
        specs
            .create_spec(
                &CreateSpecInput {
                    project_key: "proj-a".to_owned(),
                    slug: "awaiting-spec".to_owned(),
                    title: "待验收".to_owned(),
                    tiers: None,
                    goals: vec![GoalInput {
                        title: "G".to_owned(),
                        brief: None,
                        acs: vec!["AC".to_owned()],
                    }],
                    doc_rel_path: None,
                    doc_content: None,
                    milestone_id: None,
                },
                &writer,
                TestClock.now(),
            )
            .expect("建 spec");
        for to in [
            SpecStatus::AwaitingApproval,
            SpecStatus::Approved,
            SpecStatus::InProgress,
            SpecStatus::AwaitingAcceptance,
        ] {
            specs
                .transition_spec(
                    &TransitionSpecInput {
                        project_key: "proj-a".to_owned(),
                        slug: "awaiting-spec".to_owned(),
                        to,
                        note: None,
                        actor: TransitionActor::PluginTool,
                    },
                    &writer,
                    TestClock.now(),
                )
                .expect("流转 spec");
        }
        let bugs =
            BugService::from_parts(Arc::clone(&conn), Arc::new(FailRunner), Arc::new(TestClock));
        bugs.record_bug(
            &RecordBugInput {
                branch: None,
                commit_hash: None,
                project_key: "proj-b".to_owned(),
                summary: "开放缺陷".to_owned(),
                bug_desc: "描述".to_owned(),
                trigger_desc: "触发".to_owned(),
                expected: "预期".to_owned(),
                actual: "实际".to_owned(),
                suspected: None,
                error_type: None,
                recurrence_of: None,
                source_task_id: None,
                container_slug: None,
            },
            &SessionContext::default(),
        )
        .expect("记 bug");

        let rows = list_projects(root.path(), &reader_of(root.path()), stderr_diag_sink());
        assert_eq!(rows.len(), 2, "登记项目按行给出");
        let a = rows
            .iter()
            .find(|row| row.key == "proj-a")
            .expect("proj-a 行");
        assert_eq!(a.title, "项目甲");
        assert_eq!(a.pending, 1, "待验收 spec 计入待裁决");
        assert_eq!(a.bugs, 0);
        assert_eq!(a.running, 0, "夹具无派发事件，运行中恒 0");
        let b = rows
            .iter()
            .find(|row| row.key == "proj-b")
            .expect("proj-b 行");
        assert_eq!(b.title, "项目乙");
        assert_eq!(b.pending, 0);
        assert_eq!(b.bugs, 1, "开放 bug 计入红 pill");
    }

    #[test]
    fn doc_root_of_returns_workspace_root_of_forge_dir() {
        let workspace = Path::new("base").join("ws");
        let forge_dir = workspace.join(".forge");
        assert_eq!(doc_root_of(&forge_dir), workspace);
    }

    #[test]
    fn doc_root_of_empty_forge_dir_is_empty_without_fallback() {
        assert_eq!(doc_root_of(Path::new("")), PathBuf::new());
    }

    #[test]
    fn doc_root_of_windows_root_uses_platform_separator_only() {
        let forge_dir = Path::new("Z:").join("proj").join(".forge");
        let root = doc_root_of(&forge_dir);
        assert_eq!(root, Path::new("Z:").join("proj"));
        #[cfg(windows)]
        assert!(
            !root.to_string_lossy().contains('/'),
            "Windows 文档根不得含改写分隔符"
        );
    }

    #[test]
    fn decision_doc_root_reads_forge_dir_from_project_row() {
        let root = tempfile::tempdir().expect("临时根");
        let workspace = root.path().join("ws");
        let forge_dir = workspace.join(".forge");
        open_forge_db(root.path(), &TestClock)
            .expect("建库")
            .lock()
            .expect("连接锁")
            .execute(
                "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
                 VALUES (?1, ?1, '项目', ?2, 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                ["proj-a", forge_dir.to_string_lossy().as_ref()],
            )
            .expect("预置项目行");
        assert_eq!(decision_doc_root_in(root.path(), "proj-a"), workspace);
    }

    #[test]
    fn decision_doc_root_unknown_project_yields_empty_without_fallback() {
        let root = tempfile::tempdir().expect("临时根");
        open_forge_db(root.path(), &TestClock).expect("建库");
        assert_eq!(
            decision_doc_root_in(root.path(), "absent"),
            PathBuf::new(),
            "项目缺席收敛空根，不回退全局目录"
        );
    }

    #[test]
    fn commit_read_deps_reads_paths_from_project_row_and_returns_empty_when_absent() {
        let root = tempfile::tempdir().expect("临时根");
        let workspace = root.path().join("ws");
        let forge_dir = workspace.join(".forge");
        let worktree = root.path().join("wt");
        open_forge_db(root.path(), &TestClock)
            .expect("建库")
            .lock()
            .expect("连接锁")
            .execute(
                "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
                 VALUES (?1, ?1, '项目', ?2, 0, ?3, 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                [
                    "proj-a",
                    forge_dir.to_string_lossy().as_ref(),
                    worktree.to_string_lossy().as_ref(),
                ],
            )
            .expect("预置项目行");

        let deps = commit_read_deps_in(root.path(), "proj-a");
        assert_eq!(deps.project_root, workspace);
        assert_eq!(
            deps.ledger_worktree,
            Some(worktree.to_string_lossy().into_owned())
        );

        let absent = commit_read_deps_in(root.path(), "absent");
        assert_eq!(absent.project_root, PathBuf::new());
        assert_eq!(absent.ledger_worktree, None);
    }

    #[test]
    fn source_task_label_formats_matching_task_and_returns_none_when_absent() {
        let root = tempfile::tempdir().expect("临时根");
        let conn = open_forge_db(root.path(), &TestClock).expect("建库");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        seed_projects(&specs, &["proj-a"]);
        conn.lock()
            .expect("连接锁")
            .execute(
                "INSERT INTO task_tasks (id, project_key, slug, local_id, title, task_type, expert, task_status, brief, ac_json, priority, scope_json, context_json, tiers, complexity, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'coding-feature', 'feature-dev', 'pending', '', '[]', 'P1', '{}', '[]', '[\"function\"]', 'medium', '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                [
                    "11111111-2222-3333-4444-555555555555",
                    "proj-a",
                    "bug-paydown-5",
                    "2.2",
                    "回填首发任务标签",
                ],
            )
            .expect("预置任务行");

        assert_eq!(
            source_task_label_in(
                root.path(),
                "proj-a",
                "11111111-2222-3333-4444-555555555555"
            ),
            Some("bug-paydown-5/2.2 回填首发任务标签".to_owned())
        );
        assert_eq!(
            source_task_label_in(
                root.path(),
                "proj-a",
                "99999999-2222-3333-4444-555555555555"
            ),
            None
        );
    }

    struct GitCall {
        program: String,
        args: Vec<String>,
        cwd: Option<PathBuf>,
    }

    struct StubGitRunner {
        calls: std::sync::Mutex<Vec<GitCall>>,
        expand_ok: &'static str,
        full_sha: &'static str,
    }

    impl CommandRunner for StubGitRunner {
        fn run(
            &self,
            program: &str,
            args: &[&str],
            cwd: Option<&Path>,
        ) -> Result<RunOutput, RunError> {
            self.calls.lock().expect("calls 锁").push(GitCall {
                program: program.to_owned(),
                args: args.iter().map(|s| (*s).to_owned()).collect(),
                cwd: cwd.map(Path::to_path_buf),
            });
            if args.first().copied() == Some("rev-parse")
                && args
                    .get(2)
                    .is_some_and(|arg| arg.starts_with(self.expand_ok))
            {
                return Ok(RunOutput {
                    code: 0,
                    stdout: format!("{}\n", self.full_sha),
                    stderr: String::new(),
                });
            }
            Ok(RunOutput {
                code: 128,
                stdout: String::new(),
                stderr: "fatal: Needed a single revision".to_owned(),
            })
        }
    }

    fn stub_runner() -> Arc<dyn CommandRunner> {
        Arc::new(StubGitRunner {
            calls: std::sync::Mutex::new(Vec::new()),
            expand_ok: "",
            full_sha: "",
        })
    }

    fn seed_open_bug(service: &BugService, project_key: &str) -> String {
        let res = service
            .record_bug(
                &RecordBugInput {
                    branch: None,
                    commit_hash: None,
                    project_key: project_key.to_owned(),
                    summary: "短哈希测试".to_owned(),
                    bug_desc: "desc".to_owned(),
                    trigger_desc: "trigger".to_owned(),
                    expected: "expected".to_owned(),
                    actual: "actual".to_owned(),
                    suspected: None,
                    error_type: None,
                    recurrence_of: None,
                    source_task_id: None,
                    container_slug: None,
                },
                &SessionContext::default(),
            )
            .expect("预置 bug");
        res.card.row.id
    }

    #[test]
    fn decision_faces_at_expands_short_hash_at_project_root_and_rejects_invalid_hash() {
        let root = tempfile::tempdir().expect("临时根");
        let workspace = root.path().join("ws-target");
        let forge_dir = workspace.join(".forge");
        let conn = open_forge_db(root.path(), &TestClock).expect("建库");
        conn.lock()
            .expect("连接锁")
            .execute(
                "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
                 VALUES (?1, ?1, '项目', ?2, 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                ["proj-a", forge_dir.to_string_lossy().as_ref()],
            )
            .expect("预置项目");
        let bug_service =
            BugService::from_parts(Arc::clone(&conn), stub_runner(), Arc::new(TestClock));
        let bug_id = seed_open_bug(&bug_service, "proj-a");

        let full_sha = "0123456789abcdef0123456789abcdef01234567";
        let runner = Arc::new(StubGitRunner {
            calls: std::sync::Mutex::new(Vec::new()),
            expand_ok: "0123456",
            full_sha,
        });
        let faces = decision_faces_at(
            root.path(),
            Arc::clone(&runner) as Arc<dyn CommandRunner>,
            Arc::new(TestClock),
        );

        let too_short = faces
            .resolve_bug_status(
                "proj-a",
                &bug_id,
                BugTransitionOutcome::Fixed {
                    commit_hash: "012345".to_owned(),
                    fix_approach: "too short".to_owned(),
                },
            )
            .expect_err("少于 7 位应拒绝");
        assert_eq!(too_short.code, "ERR_BUG_COMMIT_HASH_INVALID");
        assert!(runner.calls.lock().expect("calls 锁").is_empty());

        let unknown_sha = faces
            .resolve_bug_status(
                "proj-a",
                &bug_id,
                BugTransitionOutcome::Fixed {
                    commit_hash: "deadbee".to_owned(),
                    fix_approach: "missing commit".to_owned(),
                },
            )
            .expect_err("rev-parse 失败应拒绝且零落库");
        assert_eq!(unknown_sha.code, "ERR_BUG_COMMIT_HASH_INVALID");
        let after_fail = bug_service.get_bug(&bug_id).expect("查询 bug");
        assert_eq!(after_fail.card.row.bug_status, BugStatus::Open);

        faces
            .resolve_bug_status(
                "proj-a",
                &bug_id,
                BugTransitionOutcome::Fixed {
                    commit_hash: "0123456".to_owned(),
                    fix_approach: "短哈希展开落库".to_owned(),
                },
            )
            .expect("7 位合法短哈希应展开并落库");

        let resolved = bug_service.get_bug(&bug_id).expect("查询已修复 bug");
        assert_eq!(resolved.card.row.bug_status, BugStatus::Fixed);
        assert_eq!(resolved.card.row.commit_hash.as_deref(), Some(full_sha));

        let calls = runner.calls.lock().expect("calls 锁");
        assert!(calls.iter().any(|call| {
            call.program == "git"
                && call.args == ["rev-parse", "--verify", "0123456^{commit}"]
                && call.cwd.as_deref() == Some(workspace.as_path())
        }));
    }

    #[test]
    fn decision_faces_at_resolves_bug_unresolved_and_closed() {
        let root = tempfile::tempdir().expect("临时根");
        let conn = open_forge_db(root.path(), &TestClock).expect("建库");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        seed_projects(&specs, &["proj-a"]);
        let bug_service =
            BugService::from_parts(Arc::clone(&conn), stub_runner(), Arc::new(TestClock));
        let b1 = seed_open_bug(&bug_service, "proj-a");
        let b2 = seed_open_bug(&bug_service, "proj-a");

        let faces = decision_faces_at(root.path(), stub_runner(), Arc::new(TestClock));
        faces
            .resolve_bug_status(
                "proj-a",
                &b1,
                BugTransitionOutcome::Unresolved {
                    reason: "暂无法复现".to_owned(),
                },
            )
            .expect("unresolved 应成功");
        faces
            .resolve_bug_status(
                "proj-a",
                &b2,
                BugTransitionOutcome::Closed {
                    kind: CloseKind::WontFix,
                    reason: "按设计不修".to_owned(),
                    duplicate_of: None,
                },
            )
            .expect("closed 应成功");

        assert_eq!(
            bug_service
                .get_bug(&b1)
                .expect("查询 b1")
                .card
                .row
                .bug_status,
            BugStatus::Unresolved
        );
        assert_eq!(
            bug_service
                .get_bug(&b2)
                .expect("查询 b2")
                .card
                .row
                .bug_status,
            BugStatus::Closed
        );
    }

    #[test]
    fn decision_faces_at_transitions_task_human_subset_with_default_reason() {
        let root = tempfile::tempdir().expect("临时根");
        let conn = open_forge_db(root.path(), &TestClock).expect("建库");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        seed_projects(&specs, &["proj-a"]);
        let task_id = "44444444-4444-4444-8444-444444444444";
        conn.lock()
            .expect("连接锁")
            .execute(
                "INSERT INTO task_tasks (id, project_key, slug, local_id, title, task_type, expert, task_status, brief, ac_json, priority, scope_json, context_json, tiers, complexity, created_at, updated_at)
                 VALUES (?1, 'proj-a', 'demo', '1.1', '流转测试', 'coding-feature', 'feature-dev', 'pending', '', '[]', 'P1', '{}', '[]', '[\"internal-api\"]', 'medium', '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                [task_id],
            )
            .expect("预置任务");

        let faces = decision_faces_at(root.path(), stub_runner(), Arc::new(TestClock));
        faces
            .transition_task_status("proj-a", task_id, TaskStatus::Suspended, "   ")
            .expect("免填边自动填入默认审计原因");

        let (status, note): (String, Option<String>) = conn
            .lock()
            .expect("连接锁")
            .query_row(
                "SELECT t.task_status, r.note
                 FROM task_tasks t
                 JOIN task_records r ON r.task_id = t.id
                 WHERE t.id = ?1
                 ORDER BY r.rowid DESC LIMIT 1",
                [task_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("查询任务与审计");
        assert_eq!(status, "suspended");
        assert_eq!(note.as_deref(), Some("人工切换"));

        faces
            .transition_task_status("proj-a", task_id, TaskStatus::Interrupted, "人为挂起排查")
            .expect("转中断");
        faces
            .transition_task_status("proj-a", task_id, TaskStatus::Pending, "")
            .expect("恢复待执行");
    }

    #[test]
    fn list_project_worktrees_in_resolves_project_root_and_degrades_absent_project() {
        struct WorktreeRunner(PathBuf);
        impl CommandRunner for WorktreeRunner {
            fn run(
                &self,
                _program: &str,
                args: &[&str],
                cwd: Option<&Path>,
            ) -> Result<RunOutput, RunError> {
                match args {
                    ["worktree", "list", "--porcelain"] if cwd == Some(self.0.as_path()) => {
                        Ok(RunOutput {
                            stdout: format!(
                                "worktree {}\nHEAD aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\nbranch refs/heads/main\n",
                                self.0.display()
                            ),
                            stderr: String::new(),
                            code: 0,
                        })
                    }
                    ["status", "--porcelain"] if cwd == Some(self.0.as_path()) => Ok(RunOutput {
                        stdout: " M Cargo.toml\n".to_owned(),
                        stderr: String::new(),
                        code: 0,
                    }),
                    _ => Err(RunError {
                        message: "unexpected git call".to_owned(),
                        timed_out: false,
                    }),
                }
            }
        }

        let root = tempfile::tempdir().expect("临时根");
        let conn = open_forge_db(root.path(), &TestClock).expect("建库");
        let repo_root = root.path().join("repo");
        let forge_dir = repo_root.join(".forge");
        conn.lock()
            .expect("连接锁")
            .execute(
                "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
                 VALUES (?1, 'proj-wt', 'WT项目', ?2, 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                [
                    "55555555-5555-4555-8555-555555555555",
                    forge_dir.to_string_lossy().as_ref(),
                ],
            )
            .expect("预置项目");

        let runner = WorktreeRunner(repo_root);
        let entries = list_project_worktrees_in(root.path(), "proj-wt", &runner);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].branch.as_deref(), Some("main"));
        assert!(entries[0].dirty);
        assert!(!entries[0].prunable);

        assert_eq!(
            list_project_worktrees_in(root.path(), "absent-proj", &runner),
            Vec::new()
        );
    }

    #[test]
    fn decision_faces_task_transition_and_interrupt_resolve_escalations_and_restored_waiters() {
        use forge_dispatch::escalations::{
            BRANCH_CHECK_KIND, EscalationOpenInput, fold_open, open_escalation,
        };
        use forge_dispatch::events::{EventLog, Stream};

        let root = tempfile::tempdir().expect("临时根");
        let conn = open_forge_db(root.path(), &TestClock).expect("建库");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        seed_projects(&specs, &["proj-a"]);
        let clock = TestClock;

        let task_blocked = "66666666-6666-4666-8666-666666666601";
        let task_completed = "66666666-6666-4666-8666-666666666602";
        let task_prereq = "66666666-6666-4666-8666-666666666603";
        let task_waiter = "66666666-6666-4666-8666-666666666604";
        let task_interrupt_completed = "66666666-6666-4666-8666-666666666605";

        {
            let guard = conn.lock().expect("连接锁");
            for (id, local_id, status) in [
                (task_blocked, "1.1", "blocked"),
                (task_completed, "1.2", "completed"),
                (task_prereq, "1.3", "pending"),
                (task_waiter, "1.4", "blocked"),
                (task_interrupt_completed, "1.5", "completed"),
            ] {
                guard
                    .execute(
                        "INSERT INTO task_tasks (id, project_key, slug, local_id, title, task_type, expert, task_status, brief, ac_json, priority, scope_json, context_json, tiers, complexity, created_at, updated_at)
                         VALUES (?1, 'proj-a', 'esc-ui', ?2, '待裁决测试', 'coding-feature', 'feature-dev', ?3, '', '[]', 'P1', '{}', '[]', '[\"internal-api\"]', 'medium', '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                        [id, local_id, status],
                    )
                    .expect("预置任务");
            }
            guard
                .execute(
                    "INSERT INTO task_edges (task_id, prerequisite_id, origin, created_at, updated_at)
                     VALUES (?1, ?2, 'manual', '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                    [task_waiter, task_prereq],
                )
                .expect("预置等待边");
            for (task_id, local_id, kind) in [
                (task_blocked, "1.1", "escalated"),
                (task_completed, "1.2", BRANCH_CHECK_KIND),
                (task_waiter, "1.4", "triage_replay_failed"),
                (task_interrupt_completed, "1.5", BRANCH_CHECK_KIND),
            ] {
                open_escalation(
                    &guard,
                    &clock,
                    &EscalationOpenInput {
                        project_key: "proj-a",
                        slug: "esc-ui",
                        kind,
                        task_id,
                        local_id,
                        detail: "测试待裁决",
                        session_id: None,
                    },
                )
                .expect("登记待裁决");
            }
        }

        let faces = decision_faces_at(root.path(), stub_runner(), Arc::new(TestClock));
        faces
            .interrupt_task("proj-a", task_blocked, "UI 中断受阻任务")
            .expect("interrupt blocked");
        faces
            .transition_task_status("proj-a", task_completed, TaskStatus::Pending, "UI 重开")
            .expect("transition completed");
        faces
            .transition_task_status("proj-a", task_prereq, TaskStatus::Skipped, "UI 跳过前置")
            .expect("transition prereq to skipped");
        faces
            .interrupt_task("proj-a", task_interrupt_completed, "UI 中断已完成任务")
            .expect("interrupt completed");

        let guard = conn.lock().expect("连接锁");
        let events = EventLog::new(&guard, &clock)
            .list_by_scope("proj-a", Stream::Escalation, Some("esc-ui"))
            .expect("读待裁决流");
        let open = fold_open(&events, &|id| match id {
            x if x == task_blocked || x == task_waiter => Some("blocked".to_owned()),
            x if x == task_completed || x == task_interrupt_completed => {
                Some("completed".to_owned())
            }
            _ => None,
        });
        assert_eq!(open.len(), 0);
    }

    #[test]
    fn decision_faces_derive_fix_rejects_live_successor_and_resolves_escalation_on_create() {
        use forge_dispatch::escalations::{EscalationOpenInput, fold_open, open_escalation};
        use forge_dispatch::events::{EventLog, Stream};

        let root = tempfile::tempdir().expect("临时根");
        let conn = open_forge_db(root.path(), &TestClock).expect("建库");
        let specs = SpecService::from_shared(Arc::clone(&conn));
        seed_projects(&specs, &["proj-a"]);
        let clock = TestClock;
        let source_id = "77777777-7777-4777-8777-777777777701";

        {
            let guard = conn.lock().expect("连接锁");
            guard
                .execute(
                    "INSERT INTO task_tasks (id, project_key, slug, local_id, title, task_type, expert, task_status, brief, ac_json, priority, scope_json, context_json, tiers, complexity, created_at, updated_at)
                     VALUES (?1, 'proj-a', 'fix-ui', '1.1', '受阻源卡', 'coding-feature', 'feature-dev', 'blocked', '', '[]', 'P1', '{}', '[]', '[\"internal-api\"]', 'medium', '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                    [source_id],
                )
                .expect("预置受阻源卡");
            open_escalation(
                &guard,
                &clock,
                &EscalationOpenInput {
                    project_key: "proj-a",
                    slug: "fix-ui",
                    kind: "triage_over_limit",
                    task_id: source_id,
                    local_id: "1.1",
                    detail: "处置超限",
                    session_id: None,
                },
            )
            .expect("登记待裁决");
        }

        let faces = decision_faces_at(root.path(), stub_runner(), Arc::new(TestClock));
        let first_fix_local_id = faces
            .derive_fix_card("proj-a", source_id, "受阻源卡")
            .expect("无活修复卡时应创建并解除待裁决");
        assert_eq!(first_fix_local_id, "fix-1");

        let first_fix_id: String = {
            let guard = conn.lock().expect("连接锁");
            let events = EventLog::new(&guard, &clock)
                .list_by_scope("proj-a", Stream::Escalation, Some("fix-ui"))
                .expect("读待裁决流");
            let open = fold_open(&events, &|_| Some("blocked".to_owned()));
            assert_eq!(open.len(), 0);
            guard
                .query_row(
                    "SELECT id FROM task_tasks WHERE project_key = 'proj-a' AND slug = 'fix-ui' AND local_id = ?1",
                    [&first_fix_local_id],
                    |row| row.get(0),
                )
                .expect("查询首张修复卡")
        };

        let dup_pending = faces
            .derive_fix_card("proj-a", source_id, "受阻源卡")
            .expect_err("存在 pending 活修复卡时应拒绝重复派生");
        assert_eq!(dup_pending.code, "ERR_LIVE_FIX_CARD_EXISTS");
        assert!(dup_pending.detail.contains("已存在活跃修复卡"));

        faces
            .transition_task_status("proj-a", &first_fix_id, TaskStatus::Suspended, "挂起修复卡")
            .expect("修复卡转 suspended");
        let dup_suspended = faces
            .derive_fix_card("proj-a", source_id, "受阻源卡")
            .expect_err("存在 suspended 活修复卡时仍应拒绝重复派生");
        assert_eq!(dup_suspended.code, "ERR_LIVE_FIX_CARD_EXISTS");

        faces
            .transition_task_status("proj-a", &first_fix_id, TaskStatus::Skipped, "跳过旧修复卡")
            .expect("修复卡转 skipped");
        {
            let guard = conn.lock().expect("连接锁");
            guard
                .execute(
                    "UPDATE task_tasks SET task_status = 'blocked' WHERE id = ?1",
                    [source_id],
                )
                .expect("源卡回到受阻");
            open_escalation(
                &guard,
                &clock,
                &EscalationOpenInput {
                    project_key: "proj-a",
                    slug: "fix-ui",
                    kind: "triage_replay_failed",
                    task_id: source_id,
                    local_id: "1.1",
                    detail: "重放失败",
                    session_id: None,
                },
            )
            .expect("再次登记待裁决");
        }

        let second_fix_local_id = faces
            .derive_fix_card("proj-a", source_id, "受阻源卡")
            .expect("旧修复卡终态后可重新派生");
        assert_eq!(second_fix_local_id, "fix-2");

        let guard = conn.lock().expect("连接锁");
        let events = EventLog::new(&guard, &clock)
            .list_by_scope("proj-a", Stream::Escalation, Some("fix-ui"))
            .expect("读待裁决流");
        let open = fold_open(&events, &|_| Some("blocked".to_owned()));
        assert_eq!(open.len(), 0);
    }

    #[test]
    fn schedule_write_routes_four_operations_and_reports_missing_service() {
        let degraded = degraded_faces("test");
        let missing = degraded
            .create_chain("proj-a", &["spec-a".to_owned()])
            .expect_err("缺席服务应返回 WriteFailure");
        assert_eq!(missing.code, "ERR_STUDIO_SERVICE_UNAVAILABLE");

        let root = tempfile::tempdir().expect("临时根");
        let faces = decision_faces_at(root.path(), stub_runner(), Arc::new(TestClock));
        faces
            .create_chain("proj-a", &["spec-a".to_owned(), "spec-b".to_owned()])
            .expect("创建队列成功");

        let reader = reader_of(root.path());
        let view = reader
            .project_schedule(&ProjectInput {
                project_key: "proj-a".to_owned(),
            })
            .expect("读取队列成功");
        assert_eq!(view.open.len(), 1);
        let chain_id = view.open[0].chain_id.clone();

        faces
            .reorder_chain(
                "proj-a",
                &chain_id,
                &["spec-b".to_owned(), "spec-a".to_owned()],
            )
            .expect("重排队列成功");
        faces
            .update_chain(
                "proj-a",
                &chain_id,
                &["spec-c".to_owned()],
                &["spec-a".to_owned()],
            )
            .expect("更新队列成功");
        let updated = reader
            .project_schedule(&ProjectInput {
                project_key: "proj-a".to_owned(),
            })
            .expect("读取更新后队列");
        assert_eq!(
            updated.open[0]
                .nodes
                .iter()
                .map(|n| n.slug.as_str())
                .collect::<Vec<_>>(),
            vec!["spec-b", "spec-c"]
        );

        faces
            .stop_chain("proj-a", &chain_id, "测试停止")
            .expect("停止队列成功");
        let stopped = reader
            .project_schedule(&ProjectInput {
                project_key: "proj-a".to_owned(),
            })
            .expect("读取停止后队列");
        assert_eq!(stopped.open.len(), 0);
        assert_eq!(stopped.history.len(), 1);
        assert_eq!(stopped.history[0].reason.as_deref(), Some("测试停止"));
    }

    #[test]
    fn degraded_faces_preserves_open_error_detail() {
        let degraded = degraded_faces("version ahead: found 3, max 2");
        let write_err = degraded
            .create_chain("proj-a", &["spec-a".to_owned()])
            .expect_err("降级服务应返回 WriteFailure");
        assert_eq!(write_err.code, "ERR_STUDIO_SERVICE_UNAVAILABLE");
        assert!(
            write_err.detail.contains("version ahead: found 3, max 2"),
            "WriteFailure 应保留真实开库原因，实测：{:?}",
            write_err.detail
        );
        let read_err = degraded
            .open_bugs_top("proj-a", 10)
            .expect_err("降级服务应返回 LoadFailure");
        assert_eq!(read_err.code, "ERR_STUDIO_SERVICE_UNAVAILABLE");
        assert!(
            read_err.detail.contains("version ahead: found 3, max 2"),
            "LoadFailure 应保留真实开库原因，实测：{:?}",
            read_err.detail
        );
    }

    #[gpui_kit::test]
    fn decision_faces_does_not_cache_degraded_handle(cx: &mut gpui_kit::TestAppContext) {
        let blocked_file = tempfile::NamedTempFile::new().expect("临时文件");
        let valid_root = tempfile::tempdir().expect("临时目录");
        cx.update(|cx| {
            cx.set_global(StudioForgeRoot(blocked_file.path().to_path_buf()));
            let first = decision_faces(cx);
            let err = first
                .create_chain("proj-a", &["spec-a".to_owned()])
                .expect_err("无效路径首次开库应降级");
            assert_eq!(err.code, "ERR_STUDIO_SERVICE_UNAVAILABLE");

            cx.set_global(StudioForgeRoot(valid_root.path().to_path_buf()));
            let second = decision_faces(cx);
            second
                .create_chain("proj-a", &["spec-a".to_owned()])
                .expect("修复 FORGE_HOME 后重试 decision_faces 不得被永久降级缓存锁死");
        });
    }

    #[test]
    fn format_file_size_scales_from_b_to_gb() {
        assert_eq!(format_file_size(0), "0 B");
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(1024), "1 KB");
        assert_eq!(format_file_size(1536), "1.5 KB");
        assert_eq!(format_file_size(419_713), "409.8 KB");
        assert_eq!(format_file_size(1024 * 1024), "1 MB");
        assert_eq!(format_file_size(5 * 1024 * 1024 + 512 * 1024), "5.5 MB");
        assert_eq!(format_file_size(1024 * 1024 * 1024), "1 GB");
        assert_eq!(format_file_size(2 * 1024 * 1024 * 1024 * 1024), "2048 GB");
    }
}
