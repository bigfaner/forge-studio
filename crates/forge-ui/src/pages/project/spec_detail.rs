//! 规格详情页 L5（ui-usage §3 / architecture §3–§4）：三栏 224 / 1fr / 310 装配，
//! 四视图 / Bug / 修订 / 右栏区块按 L4 拆于子模块；本文件只保留页面状态、
//! Render 三栏装配与 build 入口。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use forge_dispatch::studio_read::{
    AcEvidence, AcTaskRef, BugCard, CheckpointMetrics, GetBugResponse, GoalNode, HistoryRow,
    Inspector, SpecDetailCard, TaskCard,
};
use forge_spec::machines::{SPEC_MACHINE, SpecStatus};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Axis, Context, DragMoveEvent, ElementId, Entity,
    EventEmitter, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, WeakEntity,
    Window, div, px,
};

use crate::Studio;
use crate::common::bug_read::{
    BugDetailCache, BugPredecessor, load_predecessors, new_detail_cache, open_bug,
};
use crate::common::dialogs::{
    CommitDetailDialogState, CommitDialogHost, DetailLinkAction, DocFile, DocSequenceState,
    TransitionDialogState, TransitionEdge, TransitionEdgeVerdict, bug_dialog_data,
    doc_sequence_dialog, transition_dialog,
};
use crate::common::highlight::{Kinship, NodeId};
use crate::common::labels::{StatusLabel, UNKNOWN_STATUS};
#[cfg(test)]
use crate::common::widgets::HistoryLine;
use crate::common::widgets::{self as widgets};
use crate::common::widgets::{
    HistoryEntry, KpiCell, KpiClick, KpiTone, PillVariant, WireTaskCardFace, chip_file,
    commit_pill, head_count, history_card, is_image_artifact, kpi_strip, kpi_strip_skeleton,
    kv_row_w, pill, section_block, segmented, tier_chip, wire_task_card_rows,
};
use crate::common::widgets::{TaskDialogLinks, TaskDialogState, task_dialog, task_status_variant};
use crate::common::wire::{
    NODE_BATCH, NodeClickHandler, TreeRailState, WireCanvasState, expanded_limit,
};
use crate::pages::project::detail_data::{
    AcLinkWire, DagWire, DetailLoadFailure, KpiKind, ProjectionCache, ViewProjection,
    load_spec_detail, origin_line,
};
use crate::pages::{NavEvent, NavTarget, PageSeed, SpecView};
use crate::shell_counts::ShellStatus;
use crate::studio_read::{
    DecisionWrite, SharedDecisionWrite, SharedReader, StudioReaderHandle, WriteFailure,
    decision_faces, stderr_diag_sink, studio_forge_root,
};
use crate::theme::{DOT_AMBER, DOT_GREEN, DOT_NEUTRAL, dot_color, head_surface};
use gpui_kit::prelude::FluentBuilder as _;

mod bugs;
mod dialogs;
pub mod docs;
mod evidence;
mod helpers;
mod inspector;
mod page_head;
#[cfg(test)]
mod tests;
mod views;

use bugs::{bug_card, bug_dialog, history_entries};
pub use docs::{DocTreeRow, doc_tree_rows, evidence_doc_files, evidence_sequence};
use evidence::evidence_body;
pub use helpers::{
    AcStatus, ac_label, ac_ratio_text, gate_pill, spec_status_of, spec_status_variant, view_title,
};
use inspector::inspector_body;
use page_head::page_head;
pub use page_head::{SpecDetailEvent, TransitionIntent};
use views::dag::dag_body;
use views::swimlane::{swimlane_body, swimlane_frame, swimlane_heads};
use views::view_body;

const INSPECTOR_WIDTH: f32 = 310.;

/// 右栏左缘拖动载荷（宽度归属 Studio）。
#[derive(Clone, Copy)]
struct InspectorResize;

struct InspectorResizeGhost;

impl Render for InspectorResizeGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub struct SpecDetailPage {
    _escape_filter: crate::shell::EscapeExitGuard,
    rail: Option<WeakEntity<TreeRailState>>,
    /// 壳层实体：右栏宽度读面（Studio 持有，跨页保持）。
    studio: WeakEntity<Studio>,
    forge_root: PathBuf,
    project_key: String,
    reader: SharedReader,
    /// 规格写缝（组合根）：页头状态流转弹窗确认落点。
    write: Option<SharedDecisionWrite>,
    slug: Option<String>,
    pending_selection: Option<String>,
    /// 详情卡缓存（spec_detail_card 一次调用；None 渲染骨架）。
    spec: Option<SpecDetailCard>,
    load_failure: Option<DetailLoadFailure>,
    view: SpecView,
    kpi_filter: Option<KpiKind>,
    /// 按 (view, kpi_filter) 记忆的投影缓存：同键二次取用不重算（architecture §3）。
    projection_cache: ProjectionCache,
    projection: Option<ViewProjection>,
    swim_limit: usize,
    /// 连线 / DAG 共用悬浮锚点（切视图时清空）。
    hover_anchor: Option<NodeId>,
    /// AC 连线画布（ui-usage §3.1）：二分布局模式，详情卡装载后装配。
    wire: Option<Entity<WireCanvasState>>,
    wire_task_ids: HashMap<NodeId, String>,
    /// DAG 视图画布（ui-usage §3.3）：纵向布局模式，详情卡装载后装配。
    dag_wire: Option<Entity<WireCanvasState>>,
    dag_task_ids: HashMap<NodeId, String>,
    task_dialog_target: Option<String>,
    commit_open_request: Option<String>,
    commit_host: CommitDialogHost,
    /// 任务详情弹窗 state（1.1 读面缓存，点开按需 1 次，同任务不重拉）。
    pub(crate) task_dialog: TaskDialogState,
    /// 已装载开窗的任务详情目标（同 target 不重复开窗）。
    task_dialog_loaded: Option<String>,
    transition_target: Option<String>,
    transition_shown: Option<String>,
    /// AC 证据文档序列弹窗状态（chip 点击时装配，供走查断言序列与起始页）。
    evidence_docs: Option<Entity<DocSequenceState>>,
    /// 右栏盒③文档弹窗状态（单文件序列，点击行时装配，供走查断言）。
    ins_doc: Option<Entity<DocSequenceState>>,
    doc_rows: Vec<DocTreeRow>,
    doc_error: Option<String>,
    doc_collapsed: std::collections::HashSet<PathBuf>,
    /// Bug 详情弹窗装配缓存（common BugDialog 入口，同 bug 不重拉）。
    bug_cache: BugDetailCache,
    /// 已装载的 Bug 详情（行点击置目标，render 开窗）。
    bug_detail: Option<Arc<GetBugResponse>>,
    /// 行点击成功装载后的待开标记（render 时开窗，显示 = 实际可开）。
    bug_pending_open: bool,
    bug_predecessors: HashMap<String, BugPredecessor>,
}

impl SpecDetailPage {
    #[must_use]
    pub fn current_slug(&self) -> Option<&str> {
        self.slug.as_deref()
    }

    /// 当前装载的 Bug 详情标识（走查断言弹窗目标）。
    #[must_use]
    pub fn bug_detail_id(&self) -> Option<&str> {
        self.bug_detail
            .as_ref()
            .map(|detail| detail.card.row.id.as_str())
    }
}

impl std::fmt::Debug for SpecDetailPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpecDetailPage")
            .field("slug", &self.slug)
            .field(
                "spec",
                &self.spec.as_ref().map(|card| card.head.slug.clone()),
            )
            .field("view", &self.view)
            .field("kpi_filter", &self.kpi_filter)
            .field("hover_anchor", &self.hover_anchor)
            .finish_non_exhaustive()
    }
}

impl SpecDetailPage {
    pub(crate) fn invalidate_bug(&mut self, bug_id: &str, cx: &mut Context<Self>) {
        self.bug_cache.invalidate(&bug_id.to_owned());
        if self
            .spec
            .as_ref()
            .is_some_and(|card| card.bugs.iter().any(|bug| bug.id == bug_id))
        {
            self.reload(cx);
        }
    }

    pub(crate) fn invalidate_spec(&mut self, slug: &str, cx: &mut Context<Self>) {
        if self.slug.as_deref() == Some(slug) {
            self.reload(cx);
        }
    }

    fn apply_spec_snapshot(
        &mut self,
        snap: crate::read_cache::SpecDetailSnapshot,
        cx: &mut Context<Self>,
    ) {
        if let Some(sel) = self.pending_selection.take()
            && let Some(task) = snap
                .card
                .tasks
                .iter()
                .find(|task| task.id == sel || task.local_id == sel)
        {
            self.task_dialog_target = Some(task.id.clone());
        }
        self.spec = Some(snap.card);
        self.load_failure = None;
        self.bug_predecessors = snap.bug_predecessors;
        self.doc_rows = snap.doc_rows;
        self.doc_error = snap.doc_error;
        self.doc_collapsed.clear();
        self.projection_cache.clear();
        self.sync_projection();
        self.sync_wire(cx);
        self.sync_dag(cx);
    }

    /// 详情卡读面装配：`spec_detail_card` 一次调用，失败落兜底态。
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(slug) = self.slug.clone() else {
            return;
        };
        let page = cx.entity().downgrade();
        let reader = Arc::clone(&self.reader);
        let project_key = self.project_key.clone();
        let load_slug = slug.clone();
        let task =
            cx.background_executor()
                .spawn_with_priority(gpui_kit::Priority::High, async move {
                    let loaded = load_spec_detail(&reader, &load_slug, stderr_diag_sink());
                    let predecessors = match &loaded {
                        Ok(card) => {
                            let missing = card
                                .bugs
                                .iter()
                                .filter_map(|bug| bug.recurrence_of.as_deref())
                                .filter(|pred| {
                                    !pred.is_empty() && !card.bugs.iter().any(|b| b.id == *pred)
                                })
                                .map(str::to_owned)
                                .collect::<Vec<_>>();
                            load_predecessors(&reader, missing)
                        }
                        Err(_) => HashMap::new(),
                    };
                    let spec_dir = spec_dir_with_reader(&reader, &project_key).join(&load_slug);
                    let (doc_rows, doc_error) = match doc_tree_rows(&spec_dir) {
                        Ok(rows) => (rows, None),
                        Err(error) => (Vec::new(), Some(error.to_string())),
                    };
                    (loaded, predecessors, doc_rows, doc_error)
                });
        cx.spawn(async move |_, cx| {
            let (loaded, predecessors, doc_rows, doc_error) = task.await;
            page.update(cx, |page, cx| match loaded {
                Ok(card) => {
                    let snapshot = crate::read_cache::SpecDetailSnapshot {
                        card,
                        bug_predecessors: predecessors,
                        doc_rows,
                        doc_error,
                    };
                    crate::read_cache::NodeSnapshotCache::put_spec(
                        cx,
                        &page.project_key,
                        &slug,
                        snapshot.clone(),
                    );
                    let unchanged = page.load_failure.is_none()
                        && page.spec.as_ref() == Some(&snapshot.card)
                        && page.bug_predecessors == snapshot.bug_predecessors
                        && page.doc_rows == snapshot.doc_rows
                        && page.doc_error == snapshot.doc_error;
                    if !unchanged {
                        page.apply_spec_snapshot(snapshot, cx);
                        cx.notify();
                    }
                }
                Err(failure) => {
                    page.spec = None;
                    page.load_failure = Some(failure);
                    page.bug_predecessors = predecessors;
                    page.doc_rows = doc_rows;
                    page.doc_error = doc_error;
                    page.doc_collapsed.clear();
                    page.projection_cache.clear();
                    page.sync_projection();
                    page.sync_wire(cx);
                    page.sync_dag(cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn reload_docs(&mut self, cx: &mut Context<Self>) {
        let Some(slug) = self.slug.clone() else {
            return;
        };
        let page = cx.entity().downgrade();
        let reader = Arc::clone(&self.reader);
        let project_key = self.project_key.clone();
        let task = cx.background_spawn(async move {
            let spec_dir = spec_dir_with_reader(&reader, &project_key).join(&slug);
            match doc_tree_rows(&spec_dir) {
                Ok(rows) => (rows, None),
                Err(error) => (Vec::new(), Some(error.to_string())),
            }
        });
        cx.spawn(async move |_, cx| {
            let (doc_rows, doc_error) = task.await;
            page.update(cx, |page, cx| {
                page.doc_rows = doc_rows;
                page.doc_error = doc_error;
                page.doc_collapsed.clear();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

fn spec_dir_with_reader(reader: &SharedReader, project_key: &str) -> PathBuf {
    reader
        .project_paths(&forge_dispatch::studio_read::ProjectInput {
            project_key: project_key.to_owned(),
        })
        .ok()
        .flatten()
        .map_or_else(PathBuf::new, |paths| {
            PathBuf::from(paths.forge_dir).join("specs")
        })
}

impl SpecDetailPage {
    #[must_use]
    pub fn spec(&self) -> Option<&SpecDetailCard> {
        self.spec.as_ref()
    }

    #[must_use]
    pub fn load_failure(&self) -> Option<&DetailLoadFailure> {
        self.load_failure.as_ref()
    }

    #[must_use]
    pub fn view(&self) -> SpecView {
        self.view
    }

    pub fn has_pin(&self, cx: &App) -> bool {
        self.view == SpecView::AcLink
            && self
                .wire
                .as_ref()
                .is_some_and(|wire| wire.read(cx).has_pin())
    }

    fn clear_filter_or_pin(&mut self, cx: &mut Context<Self>) {
        if self.has_pin(cx) {
            if let Some(wire) = &self.wire {
                wire.update(cx, WireCanvasState::clear_pin);
            }
        } else {
            self.toggle_kpi(None, cx);
        }
    }

    #[must_use]
    pub fn kpi_filter(&self) -> Option<KpiKind> {
        self.kpi_filter
    }

    #[must_use]
    pub fn filtered(&self) -> &[TaskCard] {
        self.projection
            .as_ref()
            .map_or(&[], |projection| projection.tasks.as_slice())
    }

    #[must_use]
    pub fn projection_computes(&self) -> usize {
        self.projection_cache.computes()
    }

    /// 走查读数：AC 连线画布当前模型节点 label 序与边数（筛选一致性断言用）。
    #[must_use]
    pub fn wire_probe(&self, cx: &App) -> (Vec<String>, usize) {
        self.wire.as_ref().map_or_else(
            || (Vec::new(), 0),
            |wire| {
                let canvas = wire.read(cx);
                (canvas.model_labels(), canvas.edge_count())
            },
        )
    }

    /// 视图切换：清悬浮锚点（连线 / DAG 共用）。
    pub fn set_view(&mut self, view: SpecView, cx: &mut Context<Self>) {
        if self.view == view {
            return;
        }
        self.view = view;
        self.hover_anchor = None;
        self.sync_projection();
        cx.notify();
    }

    /// KPI 点击：同格再点回全部（None = 全部任务投影）。
    pub fn toggle_kpi(&mut self, kind: Option<KpiKind>, cx: &mut Context<Self>) {
        let next = match (self.kpi_filter, kind) {
            (Some(current), Some(kind)) if current == kind => None,
            (_, kind) => kind,
        };
        if self.kpi_filter == next {
            return;
        }
        self.kpi_filter = next;
        self.sync_projection();
        self.sync_wire(cx);
        self.sync_dag(cx);
        cx.notify();
    }

    /// 当前键投影同步：命中缓存不重算（未算键才算一次并计数）。
    fn sync_projection(&mut self) {
        self.projection = self.spec.as_ref().map(|card| {
            self.projection_cache
                .get(self.view, self.kpi_filter, card)
                .clone()
        });
    }

    #[must_use]
    pub fn swimlane(&self) -> Option<&[Vec<TaskCard>; 4]> {
        self.projection
            .as_ref()
            .map(|projection| &projection.swimlane)
    }

    #[must_use]
    pub fn swim_limit(&self) -> usize {
        self.swim_limit
    }

    #[must_use]
    pub fn task_dialog_target(&self) -> Option<&str> {
        self.task_dialog_target.as_deref()
    }

    /// 待打开的提交详情哈希（pill 点击上抛）。
    #[must_use]
    pub fn commit_open_request(&self) -> Option<&str> {
        self.commit_open_request.as_deref()
    }

    #[must_use]
    pub fn commit_dialog_entity(&self) -> Option<Entity<CommitDetailDialogState>> {
        self.commit_host.state()
    }

    /// 当前任务详情弹窗装配的详情卡（走查断言数据侧）。
    #[must_use]
    pub fn task_card(&self) -> Option<&forge_dispatch::studio_read::TaskDetailCard> {
        self.task_dialog.current()
    }

    #[must_use]
    pub fn transition_target(&self) -> Option<&str> {
        self.transition_target.as_deref()
    }

    #[must_use]
    pub fn evidence_doc_view(&self, cx: &App) -> Option<(usize, usize)> {
        self.evidence_docs
            .as_ref()
            .map(|docs| (docs.read(cx).len(), docs.read(cx).index()))
    }

    #[must_use]
    pub fn ins_doc_view(&self, cx: &App) -> Option<(usize, usize)> {
        self.ins_doc
            .as_ref()
            .map(|docs| (docs.read(cx).len(), docs.read(cx).index()))
    }

    #[must_use]
    pub fn doc_tree(&self) -> &[DocTreeRow] {
        &self.doc_rows
    }

    #[must_use]
    pub fn doc_error(&self) -> Option<&str> {
        self.doc_error.as_deref()
    }

    pub fn toggle_doc_dir(&mut self, rel: &Path, cx: &mut Context<Self>) {
        if !self.doc_collapsed.remove(rel) {
            self.doc_collapsed.insert(rel.to_path_buf());
        }
        cx.notify();
    }

    #[must_use]
    pub fn inspector(&self) -> Option<&Inspector> {
        self.spec.as_ref().map(|card| &card.inspector)
    }

    /// 装载任务详情卡（缓存命中不重拉）：内核任务 id 反查 slug/local_id。
    fn ensure_task_card(&mut self, task_id: &str) -> bool {
        let Some(card) = self.spec.as_ref() else {
            return false;
        };
        let Some(task) = card.tasks.iter().find(|task| task.id == task_id) else {
            return false;
        };
        let (slug, local_id) = (task.slug.clone(), task.local_id.clone());
        self.task_dialog
            .load(&self.reader, &slug, &local_id, stderr_diag_sink())
            .is_some()
    }

    pub fn handle_event(
        &mut self,
        event: &SpecDetailEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SpecDetailEvent::SetView(view) => self.set_view(*view, cx),
            SpecDetailEvent::ToggleKpi(kind) => self.toggle_kpi(*kind, cx),
            SpecDetailEvent::OpenTransition(intent) => {
                self.open_transition_dialog(*intent, window, cx);
            }
            SpecDetailEvent::OpenStatusTransition => {
                self.open_all_transitions_dialog(window, cx);
            }
        }
    }

    fn open_all_transitions_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.spec.as_ref() else {
            return;
        };
        let Some(status) = spec_status_of(&card.head.status) else {
            return;
        };
        let Some(write) = self.write.clone() else {
            return;
        };
        let slug = card.head.slug.clone();
        let edges: Vec<TransitionEdge> = SPEC_MACHINE
            .available_transitions(status)
            .into_iter()
            .map(|(to, meta)| TransitionEdge {
                id: SharedString::from(format!("sd-status-edge-{}", spec_status_wire_key(to))),
                from_label: status.label().into(),
                from_variant: spec_status_variant(status),
                to_label: to.label().into(),
                to_variant: spec_status_variant(to),
                verdict: if meta.note_required {
                    TransitionEdgeVerdict::NoteRequired
                } else {
                    TransitionEdgeVerdict::Switchable
                },
                description: if meta.human_only && meta.note_required {
                    "人专边：须填说明，废弃 / 回退由人确认。".into()
                } else if meta.note_required {
                    "须填说明（记入审计台账）。".into()
                } else {
                    "可切换。".into()
                },
                blocked_reason: None,
            })
            .collect();
        if edges.is_empty() {
            return;
        }
        let project_key = self.project_key.clone();
        let page = cx.entity().downgrade();
        let dialog_slug = slug.clone();
        let data = crate::pages::project::dialog_data::spec_transition_dialog(
            &dialog_slug,
            status,
            edges,
            Rc::new(move |edge, note, window, cx| {
                let Some(to) = edge
                    .id
                    .strip_prefix("sd-status-edge-")
                    .and_then(spec_status_of)
                else {
                    return;
                };
                let write = Arc::clone(&write);
                let project_key = project_key.clone();
                let task_slug = slug.clone();
                let toast_slug = slug.clone();
                let note = note.to_owned();
                let page = page.clone();
                window.close_dialog(cx);
                let task = cx.background_spawn(async move {
                    write.transition_spec(&project_key, &task_slug, to, &note)
                });
                window
                    .spawn(cx, async move |cx| {
                        let result = task.await;
                        let _ = page.update_in(cx, |page: &mut SpecDetailPage, window, cx| {
                            page.settle_spec_status_transition(result, &toast_slug, to, window, cx);
                        });
                    })
                    .detach();
            }),
        );
        let state = TransitionDialogState::new(data, window, cx);
        window.open_dialog(cx, move |_, window, cx| {
            transition_dialog(&state, window, cx)
        });
    }

    fn settle_spec_status_transition(
        &mut self,
        result: Result<(), WriteFailure>,
        slug: &str,
        to: SpecStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                window.push_notification(
                    Notification::success(format!("已流转 {slug} → {}", to.label())),
                    cx,
                );
                cx.emit(ShellStatus::SpecDetailCard {
                    slug: slug.to_owned(),
                });
                self.reload(cx);
            }
            Err(failure) => window
                .push_notification(Notification::error(format!("状态流转失败：{failure}")), cx),
        }
    }
}

const fn spec_status_wire_key(status: SpecStatus) -> &'static str {
    match status {
        SpecStatus::Draft => "draft",
        SpecStatus::AwaitingApproval => "awaiting_approval",
        SpecStatus::Approved => "approved",
        SpecStatus::InProgress => "in_progress",
        SpecStatus::AwaitingAcceptance => "awaiting_acceptance",
        SpecStatus::Completed => "completed",
        SpecStatus::Discarded => "discarded",
    }
}

fn open_task_dialog(page: &WeakEntity<SpecDetailPage>, window: &mut Window, cx: &mut App) {
    let page = page.clone();
    window.open_dialog(cx, move |_, _, cx| {
        let close_page = page.clone();
        task_dialog_of_page(&page, cx).on_close(move |_, _, cx| {
            crate::common::dialog_stack::clear_if_not_popping(cx);
            close_page
                .update(cx, |page: &mut SpecDetailPage, _| {
                    page.task_dialog_target = None;
                    page.task_dialog_loaded = None;
                })
                .ok();
        })
    });
}

pub(crate) fn task_dialog_of_page(page: &WeakEntity<SpecDetailPage>, cx: &mut App) -> Dialog {
    let Some(entity) = page.upgrade() else {
        return Dialog::new(cx);
    };
    let card = entity.read(cx).task_dialog.current_shared();
    let Some(card) = card else {
        return Dialog::new(cx);
    };
    let links = task_dialog_links(&entity);
    task_dialog(&card, &links, cx)
}

/// 任务详情弹窗跳缝装配：状态 pill → 流转弹窗；依赖 / 修复来源 pill → 同页换弹窗目标。
pub(crate) fn task_dialog_links(entity: &Entity<SpecDetailPage>) -> TaskDialogLinks {
    let status_page = entity.downgrade();
    let dep_page = entity.downgrade();
    let key_page = entity.downgrade();
    let commit_page = entity.downgrade();
    TaskDialogLinks {
        on_status_pill: Rc::new(move |window: &mut Window, cx: &mut App| {
            let _ = status_page.update(cx, |page: &mut SpecDetailPage, cx| {
                let task_id = page
                    .task_dialog
                    .current()
                    .map(|card| card.query.task.task_id.clone());
                if let Some(task_id) = task_id {
                    page.open_task_transition_dialog(&task_id, window, cx);
                }
            });
        }),
        on_dep_pill: Rc::new(
            move |slug: &str, local_id: &str, _: &mut Window, cx: &mut App| {
                let _ = dep_page.update(cx, |page: &mut SpecDetailPage, cx| {
                    let target = page.spec.as_ref().and_then(|card| {
                        card.tasks
                            .iter()
                            .find(|task| task.slug == slug && task.local_id == local_id)
                            .map(|task| task.id.clone())
                    });
                    if let Some(target) = target
                        && page.task_dialog_target.as_deref() != Some(target.as_str())
                    {
                        page.task_dialog_target = Some(target);
                        cx.notify();
                    }
                });
            },
        ),
        resolve_project_key: Rc::new(move |cx: &App| {
            key_page
                .upgrade()
                .map_or_default(|page| SharedString::from(page.read(cx).project_key.clone()))
        }),
        on_commit_pill: Rc::new(move |hash: &str, window: &mut Window, cx: &mut App| {
            if window.has_active_dialog(cx) {
                window.close_dialog(cx);
            }
            dialogs::push_task_dialog_frame(cx, &commit_page);
            let _ = commit_page.update(cx, |page: &mut SpecDetailPage, cx| {
                page.request_commit_detail(hash, window, cx);
            });
        }),
    }
}

impl Render for SpecDetailPage {
    #[expect(
        clippy::too_many_lines,
        reason = "三栏装配（左树 / 中画布 / 右栏）一处成图，拆分会散落同一布局"
    )]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.bug_pending_open && self.bug_detail.is_some() {
            self.bug_pending_open = false;
            if window.has_active_dialog(cx) {
                window.close_dialog(cx);
            }
            let page = cx.entity().downgrade();
            window.open_dialog(cx, move |_, window, cx| bug_dialog(&page, window, cx));
        }
        if !window.has_active_dialog(cx) {
            if self.task_dialog_loaded.is_some() {
                self.task_dialog_target = None;
                self.task_dialog_loaded = None;
            }
            if self.transition_shown.is_some() {
                self.transition_target = None;
                self.transition_shown = None;
            }
        }
        // 任务详情弹窗（G4）：target 装载（同任务缓存不重拉）→ 无在开弹窗时开窗；
        // 依赖 / 修复来源 pill 换 target 时内容闭包随页面 state 重读换绑（不发 NavTarget）。
        if let Some(target) = self.task_dialog_target.clone()
            && self.task_dialog_loaded.as_deref() != Some(target.as_str())
        {
            self.task_dialog_loaded = Some(target.clone());
            if self.ensure_task_card(&target) {
                if let Some(commit) = self
                    .task_dialog
                    .current()
                    .and_then(|card| card.settlement.as_ref())
                    .and_then(|s| s.commit_hash.as_deref())
                    .filter(|c| !c.is_empty())
                {
                    crate::common::commit_cache::CommitMetaCache::prewarm(
                        &self.project_key,
                        [commit.to_owned()],
                        cx,
                    );
                }
                if !window.has_active_dialog(cx) {
                    open_task_dialog(&cx.entity().downgrade(), window, cx);
                }
            }
        }
        if let Some(target) = self.transition_target.clone()
            && self.transition_shown.as_deref() != Some(target.as_str())
        {
            self.transition_shown = Some(target.clone());
            if self.ensure_task_card(&target) {
                if window.has_active_dialog(cx) {
                    window.close_dialog(cx);
                }
                self.open_task_transition_dialog(&target, window, cx);
            }
        }
        let theme = cx.theme().clone();
        let page = cx.entity().downgrade();
        let card = self.spec.clone();
        let doc_rows = self.doc_rows.clone();
        let doc_error = self.doc_error.clone();
        let doc_collapsed = self.doc_collapsed.clone();

        let strip = match card.as_ref() {
            Some(card) => kpi_strip(cx, &self.kpi_cells(&page, card), 5),
            None => kpi_strip_skeleton(5),
        };

        // 三态互斥（ui-shape §0.5）：装载中骨架、读失败错误条、已加载正文；
        // 无 slug 的空 seed 不是装载也不是失败，落现状句。
        let view = self.view;
        let loading = self.slug.is_some() && card.is_none() && self.load_failure.is_none();
        let head = match card.as_ref() {
            Some(card) => page_head(cx, &page, card, &self.doc_rows),
            None if self.load_failure.is_some() => {
                let retry_page = page.clone();
                div()
                    .w_full()
                    .child(widgets::failure_bar(
                        cx,
                        "sd-failure",
                        self.load_failure
                            .as_ref()
                            .map_or("", |failure| failure.code),
                        widgets::next_step_button("sd-retry", "重试")
                            .on_click(move |_, _, cx| {
                                retry_page
                                    .update(cx, |page: &mut SpecDetailPage, cx| {
                                        page.load_failure = None;
                                        page.reload(cx);
                                    })
                                    .ok();
                            })
                            .into_any_element(),
                    ))
                    .into_any_element()
            }
            None => div().id("sd-head").test_support().into_any_element(),
        };

        let seg = {
            let page = page.clone();
            segmented(
                "sd-view-seg",
                &["AC 连线", "AC 证据", "DAG", "泳道"],
                view.index(),
                move |index: &usize, window: &mut Window, cx: &mut App| {
                    let event = SpecDetailEvent::SetView(SpecView::from_index(*index));
                    page.update(cx, |page, cx| page.handle_event(&event, window, cx))
                        .ok();
                },
            )
        };

        let card_head = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .id("sd-card-title")
                    .test_support()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(view_title(view)),
            )
            .child(seg);

        let card_head_bar = div()
            .id("sd-card-head")
            .test_support()
            .w_full()
            .flex()
            .items_center()
            .py(px(8.))
            .px(px(14.))
            .bg(head_surface())
            .border_t_1()
            .border_x_1()
            .border_color(theme.border)
            .rounded_t(theme.radius_lg)
            .child(card_head);

        let canvas = v_flex()
            .id("sd-content")
            .test_support()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex_col()
            .bg(theme.background)
            .child(div().pt(px(14.)).px(px(16.)).child(head))
            .child(div().px(px(16.)).mt(px(12.)).child(strip))
            .child(div().px(px(16.)).mt(px(12.)).child(card_head_bar))
            .child({
                let sd_canvas = v_flex()
                    .id("sd-canvas")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex_col()
                    .gap(px(12.))
                    .px(px(16.))
                    .pb(px(14.))
                    .bg(theme.background)
                    .child(
                        v_flex()
                            .id("sd-card")
                            .test_support()
                            .w_full()
                            .flex_shrink_0()
                            .bg(theme.popover)
                            .border_b_1()
                            .border_x_1()
                            .border_color(theme.border)
                            .rounded_b(theme.radius_lg)
                            .overflow_hidden()
                            .child(if loading {
                                widgets::loading_skeleton("sd-skeleton", 6)
                            } else {
                                match (view, self.wire.as_ref(), self.dag_wire.as_ref()) {
                                    (SpecView::AcLink, Some(wire), _) => div()
                                        .id("sd-view-aclink")
                                        .test_support()
                                        .w_full()
                                        .py(px(4.))
                                        .px(px(14.))
                                        .child(wire.clone())
                                        .into_any_element(),
                                    (SpecView::Dag, _, Some(dag)) => dag_body(dag, cx),
                                    (SpecView::Evidence, _, _) => {
                                        evidence_body(cx, &page, card.as_ref())
                                    }
                                    (SpecView::Swimlane, _, _) => {
                                        swimlane_body(cx, &page, self.swimlane(), self.swim_limit)
                                    }
                                    (view, _, _) => view_body(cx, view),
                                }
                            }),
                    )
                    .children(
                        card.as_ref()
                            .filter(|card| !card.bugs.is_empty())
                            .map(|card| bug_card(cx, &page, &card.bugs, &self.bug_predecessors)),
                    )
                    .children(
                        card.as_ref()
                            .map(|card| history_card(cx, &history_entries(&card.history))),
                    )
                    .overflow_y_scrollbar();
                if view == SpecView::Swimlane {
                    swimlane_frame(swimlane_heads(cx, self.swimlane()), sd_canvas)
                } else {
                    sd_canvas.into_any_element()
                }
            });

        let inspector_width = self
            .studio
            .upgrade()
            .map_or(INSPECTOR_WIDTH, |studio| studio.read(cx).inspector_width());
        let inspector_studio = self.studio.clone();
        let inspector_scroll = div()
            .id("sd-inspector-scroll")
            .test_support()
            .h_full()
            .children(card.as_ref().map(|card| {
                inspector_body(
                    cx,
                    &page,
                    card,
                    &doc_rows,
                    doc_error.as_deref(),
                    &doc_collapsed,
                )
            }))
            .overflow_y_scrollbar();
        let inspector = div()
            .id("sd-inspector")
            .test_support()
            .relative()
            .w(px(inspector_width))
            .flex_shrink_0()
            .h_full()
            .bg(theme.popover)
            .border_l_1()
            .border_color(theme.border)
            .child(inspector_scroll)
            .child(
                resize_handle::<InspectorResize, InspectorResizeGhost>(
                    "sd-inspector-resize",
                    Axis::Horizontal,
                )
                .inside(HandleEdge::Leading)
                .on_drag(InspectorResize, |_, _, _, cx| {
                    cx.new(|_| InspectorResizeGhost)
                }),
            )
            .on_drag_move(
                move |event: &DragMoveEvent<InspectorResize>, _, cx: &mut App| {
                    let width = (event.bounds.right() - event.event.position.x).as_f32();
                    inspector_studio
                        .update(cx, |studio, cx| studio.drag_inspector_width(width, cx))
                        .ok();
                },
            );

        let rail_element = self.rail.clone().and_then(|rail| rail.upgrade());
        let inspector_visible = self
            .studio
            .upgrade()
            .is_none_or(|studio| !studio.read(cx).right_drawer_collapsed());
        h_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            // 三栏交叉轴显式拉伸：画布列高度随视口约束，内容超高走内滚而不被居中推出视口。
            .items_stretch()
            .bg(theme.background)
            .when_some(rail_element, gpui_kit::ParentElement::child)
            .child(canvas)
            .when(inspector_visible, |row| row.child(inspector))
    }
}

impl EventEmitter<NavEvent> for SpecDetailPage {}

impl EventEmitter<ShellStatus> for SpecDetailPage {}

pub fn build(
    _window: &mut Window,
    cx: &mut Context<Studio>,
    seed: &PageSeed,
) -> Entity<SpecDetailPage> {
    let forge_root = studio_forge_root(cx);
    let project_key = seed.project_key.clone().unwrap_or_default();
    let reader = Arc::clone(&cx.global::<StudioReaderHandle>().0);
    let faces = decision_faces(cx);
    let write: Option<SharedDecisionWrite> = Some(faces as Arc<dyn DecisionWrite>);
    let (slug, view) = match &seed.nav {
        Some(NavTarget::SpecDetail { slug, view }) => (Some(slug.clone()), *view),
        _ => (None, SpecView::AcLink),
    };
    let pending_selection = seed.selection.clone();
    let studio = cx.entity().downgrade();
    cx.new(|cx| {
        let rail = seed.rail.clone();
        let mut page = SpecDetailPage {
            _escape_filter: crate::shell::EscapeExits::register_filter(
                cx,
                |page: &SpecDetailPage, cx| page.kpi_filter.is_some() || page.has_pin(cx),
                |page, _, cx| page.clear_filter_or_pin(cx),
            ),
            rail,
            studio,
            forge_root,
            project_key,
            reader,
            write,
            slug: slug.clone(),
            pending_selection,
            spec: None,
            load_failure: None,
            view,
            kpi_filter: None,
            projection_cache: ProjectionCache::default(),
            projection: None,
            swim_limit: NODE_BATCH,
            hover_anchor: None,
            wire: None,
            wire_task_ids: HashMap::new(),
            dag_wire: None,
            dag_task_ids: HashMap::new(),
            task_dialog_target: None,
            commit_open_request: None,
            commit_host: CommitDialogHost::default(),
            task_dialog: TaskDialogState::default(),
            task_dialog_loaded: None,
            transition_target: None,
            transition_shown: None,
            evidence_docs: None,
            ins_doc: None,
            doc_rows: Vec::new(),
            doc_error: None,
            doc_collapsed: std::collections::HashSet::new(),
            bug_cache: new_detail_cache(),
            bug_detail: None,
            bug_pending_open: false,
            bug_predecessors: HashMap::new(),
        };
        if let Some(slug_str) = slug.as_deref() {
            if let Some(snapshot) =
                crate::read_cache::NodeSnapshotCache::get_spec(cx, &page.project_key, slug_str)
            {
                page.apply_spec_snapshot(snapshot, cx);
            }
            page.reload(cx);
        }
        page
    })
}
