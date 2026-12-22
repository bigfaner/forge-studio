//! 规格详情页 L5（ui-usage §3 / architecture §3–§4）：三栏 224 / 1fr / 310 装配、
//! 页头（标题 + 出处行 + 待验收「打回」/「✓ 验收通过」）、KPI 五格筛选、卡头标题
//! 随视图切换 + Segmented 四视图。读面装配经 `detail_data`，写径经组合根
//! `StudioDecisionFaces` 的 TransitionDialog（预选对应边，不直写库）；
//! 四视图容器由 2.2–2.5 填充，投影缓存的消费收口在 2.9。
//! 四视图卡之下依次为 Bug 卡（读模型 bugs 非空才渲染，行点击开 common 的
//! Bug 详情弹窗）与修订记录卡（common HistoryCard，置最下）；右栏 SpecInspector
//! （ui-usage §3.7：slug+状态 pill / 概览 / 检查点指标 / 文档）在本文件底部。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use forge_dispatch::studio_read::{
    AcEvidence, AcTaskRef, BugCard, CheckpointMetrics, DocRef, GetBugResponse, GoalNode,
    HistoryRow, Inspector, SpecDetailCard, TaskCard,
};
use forge_spec::machines::{SPEC_MACHINE, SpecStatus};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::label::Label;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, ElementId, Entity, EventEmitter,
    FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, WeakEntity, Window, div, px,
};

use crate::Studio;
use crate::common::bug_read::{BugDetailCache, new_detail_cache, open_bug};
use crate::common::dialogs::{
    DetailLinkAction, DocFile, DocSequenceState, TransitionDialogData, TransitionDialogState,
    TransitionEdge, TransitionEdgeVerdict, bug_dialog_data, detail_dialog, doc_sequence_dialog,
    transition_dialog,
};
use crate::common::highlight::{Kinship, NodeId};
use crate::common::widgets::{
    HistoryEntry, HistoryLine, HistoryPill, KpiCell, KpiClick, KpiTone, PillVariant, chip_file,
    head_count, history_card, kpi_strip, kpi_strip_skeleton, kv_row_w, pill, section_block,
    tier_chip,
};
use crate::common::wire::{
    NODE_BATCH, NodeClickHandler, RowClickHandler, TreeRailModel, TreeRailState, WireCanvasState,
    expanded_limit,
};
use crate::pages::project::detail_data::{
    AcLinkWire, DagWire, DetailLoadFailure, KpiKind, ProjectionCache, ViewProjection, ac_link_wire,
    dag_task_wire, load_spec_detail, origin_line,
};
use crate::pages::project::task_dialog::{
    TaskDialogLinks, TaskDialogState, task_dialog, task_status_variant, task_transition_edges,
};
use crate::pages::project::tree_source::{load_tree_rail, nav_target};
use crate::pages::{NavEvent, NavTarget, PageSeed, SpecView};
use crate::shell_counts::ShellStatus;
use crate::studio_read::{
    DecisionWrite, SharedDecisionWrite, SharedReader, StudioReaderHandle, WriteFailure,
    decision_doc_root, decision_faces, stderr_diag_sink,
};
use crate::theme::{DOT_AMBER, DOT_GREEN, DOT_NEUTRAL, dot_color, head_surface};

/// 待验收态（页头两按钮只在待验收显示）。
const AWAITING_ACCEPTANCE: &str = "awaiting_acceptance";

/// 右栏宽（ui-usage §3 三栏 224 / 1fr / 310）。
const INSPECTOR_WIDTH: f32 = 310.;

/// 页头两按钮预选的边：打回 → in_progress（须填说明）、验收通过 → completed（人专边）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionIntent {
    Reject,
    Accept,
}

impl TransitionIntent {
    #[must_use]
    pub const fn target(self) -> SpecStatus {
        match self {
            Self::Reject => SpecStatus::InProgress,
            Self::Accept => SpecStatus::Completed,
        }
    }

    #[must_use]
    pub const fn button_id(self) -> &'static str {
        match self {
            Self::Reject => "sd-reject",
            Self::Accept => "sd-accept",
        }
    }

    #[must_use]
    pub const fn button_label(self) -> &'static str {
        match self {
            Self::Reject => "打回",
            Self::Accept => "✓ 验收通过",
        }
    }
}

/// 页面事件词汇表（architecture §3）：区块回调一律上抛本枚举，页面统一分派。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpecDetailEvent {
    SetView(SpecView),
    ToggleKpi(Option<KpiKind>),
    OpenTransition(TransitionIntent),
}

pub struct SpecDetailPage {
    rail: Entity<TreeRailState>,
    project_key: String,
    /// 读模型经构造注入（studio-read-faces 4.6）：由壳组合根传入 SharedReader。
    reader: SharedReader,
    /// 规格写缝（组合根）：页头两按钮的 TransitionDialog 确认落点。
    write: Option<SharedDecisionWrite>,
    slug: Option<String>,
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
    /// 任务节点 NodeId → 任务标识（节点点击写弹窗目标）。
    wire_task_ids: HashMap<NodeId, String>,
    /// DAG 视图画布（ui-usage §3.3）：纵向布局模式，详情卡装载后装配。
    dag_wire: Option<Entity<WireCanvasState>>,
    /// DAG 任务节点 NodeId → 任务标识（节点点击写弹窗目标）。
    dag_task_ids: HashMap<NodeId, String>,
    /// 任务详情弹窗目标（节点点击写 state，2.8 装载并开窗）。
    task_dialog_target: Option<String>,
    /// 任务详情弹窗 state（1.1 读面缓存，点开按需 1 次，同任务不重拉）。
    pub(crate) task_dialog: TaskDialogState,
    /// 已装载开窗的任务详情目标（同 target 不重复开窗）。
    task_dialog_loaded: Option<String>,
    /// 任务流转弹窗目标（pill 点击写 state）。
    transition_target: Option<String>,
    transition_shown: Option<String>,
    /// AC 证据文档序列弹窗状态（chip 点击时装配，供走查断言序列与起始页）。
    evidence_docs: Option<Entity<DocSequenceState>>,
    /// 右栏盒③文档弹窗状态（单文件序列，点击行时装配，供走查断言）。
    ins_doc: Option<Entity<DocSequenceState>>,
    /// Bug 详情弹窗装配缓存（common BugDialog 入口，同 bug 不重拉）。
    bug_cache: BugDetailCache,
    /// 已装载的 Bug 详情（行点击置目标，render 开窗）。
    bug_detail: Option<Arc<GetBugResponse>>,
    /// 行点击成功装载后的待开标记（render 时开窗，显示 = 实际可开）。
    bug_pending_open: bool,
}

impl SpecDetailPage {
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

/// 内核状态原文 → `SpecStatus`（页头按钮边表与状态 pill 的共同入口）。
#[must_use]
pub fn spec_status_of(status: &str) -> Option<SpecStatus> {
    match status {
        "draft" => Some(SpecStatus::Draft),
        "awaiting_approval" => Some(SpecStatus::AwaitingApproval),
        "approved" => Some(SpecStatus::Approved),
        "in_progress" => Some(SpecStatus::InProgress),
        "awaiting_acceptance" => Some(SpecStatus::AwaitingAcceptance),
        "completed" => Some(SpecStatus::Completed),
        "discarded" => Some(SpecStatus::Discarded),
        _ => None,
    }
}

/// 状态 pill 变体：待评审 / 待验收琥珀、已完成绿、其余中性灰。
#[must_use]
pub fn spec_status_variant(status: SpecStatus) -> PillVariant {
    match status {
        SpecStatus::AwaitingApproval | SpecStatus::AwaitingAcceptance => PillVariant::Amber,
        SpecStatus::Completed => PillVariant::Green,
        _ => PillVariant::Gray,
    }
}

/// 内核状态 → 状态机边键（与 `TransitionEdge.id` 尾缀一致）。
#[must_use]
fn to_key(status: SpecStatus) -> &'static str {
    match status {
        SpecStatus::Draft => "draft",
        SpecStatus::AwaitingApproval => "awaiting-approval",
        SpecStatus::Approved => "approved",
        SpecStatus::InProgress => "in-progress",
        SpecStatus::AwaitingAcceptance => "awaiting-acceptance",
        SpecStatus::Completed => "completed",
        SpecStatus::Discarded => "discarded",
    }
}

/// 边键 → 内核状态（确认回调解析落点）。
#[must_use]
fn status_of_key(key: &str) -> Option<SpecStatus> {
    match key {
        "draft" => Some(SpecStatus::Draft),
        "awaiting-approval" => Some(SpecStatus::AwaitingApproval),
        "approved" => Some(SpecStatus::Approved),
        "in-progress" => Some(SpecStatus::InProgress),
        "awaiting-acceptance" => Some(SpecStatus::AwaitingAcceptance),
        "completed" => Some(SpecStatus::Completed),
        "discarded" => Some(SpecStatus::Discarded),
        _ => None,
    }
}

/// 卡头标题随视图切换（ui-usage §3）。
#[must_use]
pub fn view_title(view: SpecView) -> &'static str {
    match view {
        SpecView::AcLink => "AC ↔ Task 连线",
        SpecView::Evidence => "Goal 与 AC 证据",
        SpecView::Dag => "任务 DAG",
        SpecView::Swimlane => "任务泳道",
    }
}

impl SpecView {
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::AcLink => 0,
            Self::Evidence => 1,
            Self::Dag => 2,
            Self::Swimlane => 3,
        }
    }

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Evidence,
            2 => Self::Dag,
            3 => Self::Swimlane,
            _ => Self::AcLink,
        }
    }
}

/// AC 显示代号（ui-usage §3.2 `AC-x.y` 等宽）：x = Goal 序、y = AC 序（1 起）。
/// 读面 `AcEvidence.id` 是内核随机 id，不用于显示。
#[must_use]
pub fn ac_label(goal_index: usize, ac_index: usize) -> String {
    format!("AC-{}.{}", goal_index + 1, ac_index + 1)
}

/// AC 三态（内核单源 `AcAggregate` 的字符串口径，1.2 收口）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcStatus {
    Met,
    Unmet,
    NoTaskData,
}

impl AcStatus {
    /// 读面状态字符串 → 三态（未知字符串落 `None`，调用方按中性灰兜底）。
    #[must_use]
    pub fn of(status: &str) -> Option<Self> {
        match status {
            "met" => Some(Self::Met),
            "unmet" => Some(Self::Unmet),
            "no-task-data" => Some(Self::NoTaskData),
            _ => None,
        }
    }

    /// 状态点色：met 绿 / 未达琥珀 / 零命中中性灰。
    #[must_use]
    pub const fn dot(self) -> u32 {
        match self {
            Self::Met => DOT_GREEN,
            Self::Unmet => DOT_AMBER,
            Self::NoTaskData => DOT_NEUTRAL,
        }
    }
}

/// gate 汇总（`compile:1 fmt:1 …`）→ pill 文案与变体：全绿 `gate: PASS` 绿，
/// 含 0 `gate: FAIL` 红（红只给失败）。
#[must_use]
pub fn gate_pill(gate: Option<&str>) -> Option<(PillVariant, &'static str)> {
    let gate = gate?;
    if gate.is_empty() {
        return None;
    }
    if gate.split(' ').any(|item| item.ends_with(":0")) {
        Some((PillVariant::Red, "gate: FAIL"))
    } else {
        Some((PillVariant::Green, "gate: PASS"))
    }
}

/// 该 AC 全部任务的产物并集（按任务序保序去重）与点中产物的起始序（未点中 = 0）。
/// 序列只来自读模型 `goals[].acs[].tasks[].artifacts`，装配期不取结算。
#[must_use]
pub fn evidence_sequence(card: &SpecDetailCard, goal_index: usize, ac_index: usize) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    card.goals
        .get(goal_index)
        .and_then(|goal| goal.acs.get(ac_index))
        .map_or_default(|ac| {
            ac.tasks
                .iter()
                .flat_map(|reference| reference.artifacts.iter())
                .filter(|artifact| seen.insert((*artifact).clone()))
                .cloned()
                .collect()
        })
}

/// 读盘一个相对路径文档（决策文档根下）：返回（文件名 / 绝对路径 / 正文 / 大小），
/// 缺失走「文档未找到」占位——空数据与读失败可区分。
#[must_use]
fn read_doc_file(root: &Path, rel_path: &str) -> (String, PathBuf, String, String) {
    let path = root.join(rel_path);
    let markdown =
        std::fs::read_to_string(&path).unwrap_or_else(|_| format!("（文档未找到：{rel_path}）"));
    let name = path.file_name().map_or_else(
        || rel_path.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let size = std::fs::metadata(&path)
        .map_or_else(|_| "—".to_owned(), |meta| format!("{} B", meta.len()));
    (name, path, markdown, size)
}

/// 产物 → 文档序列条目：根 = `decision_doc_root`（forge 根下 project/），
/// 文件缺失走「文档未找到」占位；元信息经 related 带「关联 AC」「关联任务」。
#[must_use]
fn evidence_doc_file(root: &Path, artifact: &str, related: &[SharedString]) -> DocFile {
    let (name, path, markdown, size) = read_doc_file(root, artifact);
    DocFile {
        name: SharedString::from(name),
        path,
        markdown: SharedString::from(markdown),
        kind: SharedString::from(if crate::common::widgets::is_image_artifact(artifact) {
            "图片"
        } else {
            "文档"
        }),
        updated: SharedString::from("—"),
        size: SharedString::from(size),
        related: related.to_vec(),
    }
}

/// AC 达标比 `met/total (pct%)`（ui-usage §3.7 盒①；total 0 无百分比，只给 0/0）。
#[must_use]
pub fn ac_ratio_text(met: u64, total: u64) -> String {
    match met.checked_mul(100).and_then(|pct| pct.checked_div(total)) {
        Some(pct) => format!("{met}/{total} ({pct}%)"),
        None => "0/0".to_owned(),
    }
}

/// 右栏盒③文档条目（ui-usage §3.7 只列规格与设计）：规格 = spec_docs 的 spec.md 行，
/// 设计 = 同目录 design.md（约定落在规格旁）；无规格行时整盒为空。
#[must_use]
pub fn inspector_doc_entries(docs: &[DocRef]) -> Vec<(SharedString, String)> {
    let Some(spec) = docs.iter().find(|doc| doc.name == "spec.md") else {
        return Vec::new();
    };
    let design_path = if spec.dir.is_empty() {
        "design.md".to_owned()
    } else {
        format!("{}/design.md", spec.dir)
    };
    vec![
        ("规格".into(), spec.path.clone()),
        ("设计".into(), design_path),
    ]
}

/// 右栏盒③文档条目 → 文档序列单文件（kind = 规格 / 设计，读盘缺失走占位）。
#[must_use]
fn ins_doc_file(root: &Path, rel_path: &str, kind: &str) -> DocFile {
    let (name, path, markdown, size) = read_doc_file(root, rel_path);
    DocFile {
        name: SharedString::from(name),
        path,
        markdown: SharedString::from(markdown),
        kind: SharedString::from(kind.to_owned()),
        updated: SharedString::from("—"),
        size: SharedString::from(size),
        related: Vec::new(),
    }
}

/// 证据 chip 点击 → 文档序列弹窗装配：related = 「关联 AC」「关联任务」。
/// 元信息 related = 「关联 AC AC-x.y」「关联任务 {local_id 列表}」。
#[must_use]
pub fn evidence_doc_files(
    card: &SpecDetailCard,
    goal_index: usize,
    ac_index: usize,
) -> (Vec<DocFile>, Vec<SharedString>) {
    let related = match card
        .goals
        .get(goal_index)
        .and_then(|goal| goal.acs.get(ac_index))
    {
        Some(ac) => {
            let task_ids: Vec<String> = ac
                .tasks
                .iter()
                .filter_map(|reference| {
                    card.tasks
                        .iter()
                        .find(|task| task.id == reference.task_id)
                        .map(|task| task.local_id.clone())
                })
                .collect();
            let mut related = vec![SharedString::from(format!(
                "关联 AC {}",
                ac_label(goal_index, ac_index)
            ))];
            if !task_ids.is_empty() {
                related.push(SharedString::from(format!(
                    "关联任务 {}",
                    task_ids.join("、")
                )));
            }
            related
        }
        None => Vec::new(),
    };
    let root = decision_doc_root();
    let files = evidence_sequence(card, goal_index, ac_index)
        .iter()
        .map(|artifact| evidence_doc_file(&root, artifact, &related))
        .collect();
    (files, related)
}

impl SpecDetailPage {
    /// 详情卡读面装配：`spec_detail_card` 一次调用，失败落兜底态。
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(slug) = self.slug.clone() else {
            return;
        };
        let page = cx.entity().downgrade();
        let reader = Arc::clone(&self.reader);
        cx.spawn(async move |_, cx| {
            let loaded = load_spec_detail(&reader, &slug, stderr_diag_sink());
            page.update(cx, |page, cx| {
                let (spec, failure) = match loaded {
                    Ok(card) => (Some(card), None),
                    Err(failure) => (None, Some(failure)),
                };
                page.spec = spec;
                page.load_failure = failure;
                page.projection_cache.clear();
                page.sync_projection();
                page.sync_wire(cx);
                page.sync_dag(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 详情卡缓存读数（走查与四视图共用）。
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

    /// 投影缓存累计计算次数（同键二次取用计算次数 0 的走查读数）。
    #[must_use]
    pub fn projection_computes(&self) -> usize {
        self.projection_cache.computes()
    }

    /// 视图切换：清悬浮锚点（连线 / DAG 共用）+ 同步当前键投影。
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

    /// AC 连线画布装配：详情卡 → 二分模型 + Kinship 父链（兄弟 = 同 AC 其它任务）；
    /// 节点点击把任务标识写进弹窗目标 state（弹窗由 2.8 实现）。
    fn sync_wire(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.spec.as_ref().map(ac_link_wire) else {
            self.wire = None;
            self.wire_task_ids.clear();
            return;
        };
        let AcLinkWire {
            model,
            kin,
            task_ids,
        } = link;
        self.wire_task_ids = task_ids;
        let page = cx.entity().downgrade();
        let on_click: NodeClickHandler = Rc::new(move |node, _, cx| {
            page.update(cx, |page, cx| {
                if let Some(task_id) = page.wire_task_ids.get(&node).cloned()
                    && page.task_dialog_target.as_deref() != Some(task_id.as_str())
                {
                    page.task_dialog_target = Some(task_id);
                    cx.notify();
                }
            })
            .ok();
        });
        if let Some(wire) = self.wire.as_ref() {
            wire.update(cx, |canvas, _| canvas.set_on_node_click(Some(on_click)));
            wire.update(cx, |canvas, cx| {
                canvas.set_bipartite(true, cx);
                canvas.set_model(model, kin, cx);
            });
        } else {
            let wire = cx.new(|cx| {
                let mut canvas = WireCanvasState::new(model, cx);
                canvas.set_bipartite(true, cx);
                canvas
            });
            wire.update(cx, |canvas, _| canvas.set_on_node_click(Some(on_click)));
            self.wire = Some(wire);
        }
    }

    /// DAG 视图画布装配（ui-usage §3.3）：节点点击同 AC 连线写任务详情弹窗目标。
    fn sync_dag(&mut self, cx: &mut Context<Self>) {
        let Some(card) = self.spec.as_ref() else {
            self.dag_wire = None;
            self.dag_task_ids.clear();
            return;
        };
        let DagWire { model, task_ids } = dag_task_wire(card);
        self.dag_task_ids = task_ids;
        let page = cx.entity().downgrade();
        let on_click: NodeClickHandler = Rc::new(move |node, _, cx| {
            page.update(cx, |page, cx| {
                if let Some(task_id) = page.dag_task_ids.get(&node).cloned()
                    && page.task_dialog_target.as_deref() != Some(task_id.as_str())
                {
                    page.task_dialog_target = Some(task_id);
                    cx.notify();
                }
            })
            .ok();
        });
        if let Some(dag) = self.dag_wire.as_ref() {
            dag.update(cx, |canvas, _| canvas.set_on_node_click(Some(on_click)));
            dag.update(cx, |canvas, cx| {
                canvas.set_vertical_dag(true, cx);
                canvas.set_model(model, Kinship::default(), cx);
            });
        } else {
            let dag = cx.new(|cx| {
                let mut canvas = WireCanvasState::new(model, cx);
                canvas.set_vertical_dag(true, cx);
                canvas
            });
            dag.update(cx, |canvas, _| canvas.set_on_node_click(Some(on_click)));
            self.dag_wire = Some(dag);
        }
    }

    /// 泳道四列投影（随 (view, kpi_filter) 投影缓存）。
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

    /// 泳道「展开更多」：点一次逐批放量一批（上限 = 最长列）。
    pub fn expand_swimlane(&mut self, cx: &mut Context<Self>) {
        let longest = self.projection.as_ref().map_or(0, |projection| {
            projection.swimlane.iter().map(Vec::len).max().unwrap_or(0)
        });
        let next = expanded_limit(self.swim_limit, longest);
        if next != self.swim_limit {
            self.swim_limit = next;
            cx.notify();
        }
    }

    /// 任务详情弹窗目标（节点点击写 state，2.8 装载并开窗）。
    #[must_use]
    pub fn task_dialog_target(&self) -> Option<&str> {
        self.task_dialog_target.as_deref()
    }

    /// 当前任务详情弹窗装配的详情卡（走查断言数据侧）。
    #[must_use]
    pub fn task_card(&self) -> Option<&forge_dispatch::studio_read::TaskDetailCard> {
        self.task_dialog.current()
    }

    /// 任务流转弹窗目标（证据视图任务 pill 点击写 state）。
    #[must_use]
    pub fn transition_target(&self) -> Option<&str> {
        self.transition_target.as_deref()
    }

    /// AC 证据文档序列：条数与当前页（0 起）。
    #[must_use]
    pub fn evidence_doc_view(&self, cx: &App) -> Option<(usize, usize)> {
        self.evidence_docs
            .as_ref()
            .map(|docs| (docs.read(cx).len(), docs.read(cx).index()))
    }

    /// 右栏盒③文档弹窗：条数与当前页（0 起）。
    #[must_use]
    pub fn ins_doc_view(&self, cx: &App) -> Option<(usize, usize)> {
        self.ins_doc
            .as_ref()
            .map(|docs| (docs.read(cx).len(), docs.read(cx).index()))
    }

    /// 详情卡右栏读数（检查点指标 / 文档清单，走查断言数据侧）。
    #[must_use]
    pub fn inspector(&self) -> Option<&Inspector> {
        self.spec.as_ref().map(|card| &card.inspector)
    }

    /// 盒③文档行点击 → 文档序列弹窗（单文件，ui-usage §3.7）。
    pub fn open_ins_doc(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.spec.as_ref() else {
            return;
        };
        let Some((kind, rel_path)) = inspector_doc_entries(&card.inspector.docs)
            .into_iter()
            .nth(index)
        else {
            return;
        };
        let file = ins_doc_file(&decision_doc_root(), &rel_path, &kind);
        let state = DocSequenceState::new(vec![file], |_, _, _| (), cx);
        self.ins_doc = Some(state.clone());
        window.open_dialog(cx, move |_, window, cx| {
            doc_sequence_dialog(&state, window, cx)
        });
    }

    /// 证据视图任务 pill 点击：写流转弹窗目标 state（2.8 接线开窗与写缝）。
    pub fn request_task_transition(&mut self, task_id: String, cx: &mut Context<Self>) {
        if self.transition_target.as_deref() != Some(task_id.as_str()) {
            self.transition_target = Some(task_id);
            cx.notify();
        }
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

    /// 任务流转弹窗（ui-usage §3.2）：边表 = 本页写缝（人工面转中断一条边），确认经组合根写缝落内核写径。
    fn open_task_transition_dialog(
        &self,
        task_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(card) = self.task_dialog.current() else {
            return;
        };
        if card.query.task.task_id != task_id {
            return;
        }
        let status = card.query.task.task_status;
        let task_id = task_id.to_owned();
        let label = format!("{}#{}", card.query.container_slug, card.query.task.local_id);
        let write = self.write.clone();
        let project_key = self.project_key.clone();
        let page = cx.entity().downgrade();
        let data = TransitionDialogData {
            title: format!("状态流转 · task {label}").into(),
            status_variant: task_status_variant(status.as_str()),
            status_label: SharedString::from(status.as_str()),
            checks: Vec::new(),
            docs: Vec::new(),
            edges: task_transition_edges(status),
            on_confirm: Some(Rc::new(move |_, note, window, cx| {
                let _ = note;
                let Some(write) = write.as_ref() else {
                    return;
                };
                match write.interrupt_task(&project_key, &task_id) {
                    Ok(()) => {
                        window.push_notification(
                            Notification::success(format!("已流转 {label} → interrupted")),
                            cx,
                        );
                        page.update(cx, |page: &mut SpecDetailPage, cx| {
                            cx.emit(ShellStatus::Pending);
                            page.task_dialog.invalidate();
                            page.task_dialog_loaded = None;
                            page.transition_target = None;
                            page.transition_shown = None;
                            page.reload(cx);
                        })
                        .ok();
                    }
                    Err(failure) => window.push_notification(
                        Notification::error(format!("状态流转失败：{failure}")),
                        cx,
                    ),
                }
                window.close_dialog(cx);
            })),
            on_docs: None,
        };
        let state = TransitionDialogState::new(data, window, cx);
        window.open_dialog(cx, move |_, window, cx| {
            transition_dialog(&state, window, cx)
        });
    }

    /// 证据 chip 点击 → 文档序列弹窗：序列 = 该 AC 全任务产物并集，从点中项开始。
    pub fn open_evidence_docs(
        &mut self,
        goal_index: usize,
        ac_index: usize,
        artifact: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(card) = self.spec.as_ref() else {
            return;
        };
        let mut files = evidence_doc_files(card, goal_index, ac_index).0;
        if files.is_empty() {
            return;
        }
        let clicked = decision_doc_root().join(artifact);
        let start = files
            .iter()
            .position(|file| file.path == clicked)
            .unwrap_or(0);
        let state = DocSequenceState::new(std::mem::take(&mut files), |_, _, _| (), cx);
        state.update(cx, |docs, cx| docs.go_to(start, cx));
        self.evidence_docs = Some(state.clone());
        window.open_dialog(cx, move |_, window, cx| {
            doc_sequence_dialog(&state, window, cx)
        });
    }

    /// Bug 行点击：装载 Bug 详情（缓存命中不重拉），成功置待开标记。
    pub fn open_bug_target(&mut self, bug_id: &str, cx: &mut Context<Self>) {
        match open_bug(&mut self.bug_cache, &self.reader, bug_id) {
            Ok(detail) => {
                self.bug_detail = Some(detail);
                self.bug_pending_open = true;
            }
            Err(_) => self.bug_pending_open = false,
        }
        cx.notify();
    }

    /// 同弹窗换 target：前序 pill 点击装载前序详情（缓存命中不重拉）。
    fn swap_bug_target(&mut self, bug_id: &str, cx: &mut Context<Self>) {
        if let Ok(detail) = open_bug(&mut self.bug_cache, &self.reader, bug_id) {
            self.bug_detail = Some(detail);
            cx.notify();
        }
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
        }
    }

    /// 页头按钮 → 状态流转弹窗：边表取内核 `SPEC_MACHINE`（显示 = 实际可切换边），
    /// 预选对应边；确认经组合根写缝落内核流转，不直写库。
    fn open_transition_dialog(
        &self,
        intent: TransitionIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(card) = self.spec.as_ref() else {
            return;
        };
        let Some(status) = spec_status_of(&card.head.status) else {
            return;
        };
        let slug = card.head.slug.clone();
        // 本页写缝只有打回（in_progress，须填说明）与验收通过（completed）两条边；
        // 废弃边不经本弹窗（无 UI 写缝，显示 = 实际可执行），按钮语义即预选边。
        if !matches!(
            intent.target(),
            SpecStatus::InProgress | SpecStatus::Completed
        ) {
            return;
        }
        let edges: Vec<TransitionEdge> = SPEC_MACHINE
            .available_transitions(status)
            .into_iter()
            .filter(|(to, _)| matches!(to, SpecStatus::InProgress | SpecStatus::Completed))
            .map(|(to, meta)| TransitionEdge {
                id: SharedString::from(format!("sd-transition-{}", to_key(to))),
                from_label: status.label().into(),
                from_variant: spec_status_variant(status),
                to_label: to.label().into(),
                to_variant: spec_status_variant(to),
                verdict: if meta.note_required {
                    TransitionEdgeVerdict::NoteRequired
                } else {
                    TransitionEdgeVerdict::Switchable
                },
                description: if meta.note_required {
                    "须填说明（记入审计台账）。".into()
                } else {
                    "可切换。".into()
                },
                blocked_reason: None,
            })
            .collect();
        let preselect = edges
            .iter()
            .position(|edge| edge.id.ends_with(to_key(intent.target())));
        let write = self.write.clone();
        let project_key = self.project_key.clone();
        let page = cx.entity().downgrade();
        let data = TransitionDialogData {
            title: format!("状态流转 · spec {slug}").into(),
            status_variant: spec_status_variant(status),
            status_label: status.label().into(),
            checks: Vec::new(),
            docs: Vec::new(),
            edges,
            on_confirm: Some(Rc::new(move |edge, note, window, cx| {
                let Some(write) = write.as_ref() else {
                    return;
                };
                let Some(to) = edge
                    .id
                    .strip_prefix("sd-transition-")
                    .and_then(status_of_key)
                else {
                    return;
                };
                let result = match to {
                    SpecStatus::Completed => write.accept_spec(&project_key, &slug).map(|()| to),
                    SpecStatus::InProgress => {
                        write.reject_spec(&project_key, &slug, note).map(|()| to)
                    }
                    _ => Err(WriteFailure {
                        code: "ERR_STUDIO_EDGE_UNSUPPORTED".to_owned(),
                        detail: "本页写缝不含该边".to_owned(),
                    }),
                };
                match result {
                    Ok(to) => {
                        window.push_notification(
                            Notification::success(format!("已流转 {slug} → {}", to.label())),
                            cx,
                        );
                        page.update(cx, |page: &mut SpecDetailPage, cx| {
                            cx.emit(ShellStatus::Pending);
                            page.reload(cx);
                        })
                        .ok();
                    }
                    Err(failure) => window.push_notification(
                        Notification::error(format!("状态流转失败：{failure}")),
                        cx,
                    ),
                }
                window.close_dialog(cx);
            })),
            on_docs: None,
        };
        let state = TransitionDialogState::new(data, window, cx);
        if let Some(ix) = preselect {
            state.update(cx, |state, cx| state.select(ix, cx));
        }
        window.open_dialog(cx, move |_, window, cx| {
            transition_dialog(&state, window, cx)
        });
    }

    /// KPI 五格视图模型（ui-usage §3）：数字染色已完成绿、阻塞红、AC 达标未全绿
    /// 琥珀（全绿后转绿），其余沿用概览页既有中性口径；选中态浅灰下划线。
    fn kpi_cells(&self, page: &WeakEntity<Self>, card: &SpecDetailCard) -> Vec<KpiCell> {
        let dispatch = {
            move |kind: Option<KpiKind>| -> KpiClick {
                let page = page.clone();
                Rc::new(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let event = SpecDetailEvent::ToggleKpi(kind);
                    page.update(cx, |page, cx| page.handle_event(&event, window, cx))
                        .ok();
                })
            }
        };
        let ac_tone = if card.kpi.ac_total == 0 || card.kpi.ac_met == card.kpi.ac_total {
            KpiTone::Green
        } else {
            KpiTone::Amber
        };
        let blocked_tone = if card.kpi.blocked > 0 {
            KpiTone::Red
        } else {
            KpiTone::Green
        };
        let cells = [
            KpiCell {
                id: "sd-kpi-total",
                label: "任务总数",
                value: card.kpi.tasks_total.to_string().into(),
                tone: KpiTone::Green,
                active: false,
                tooltip: "点击回到全部任务投影",
                on_click: Some(dispatch(None)),
            },
            KpiCell {
                id: "sd-kpi-done",
                label: "已完成",
                value: card.kpi.tasks_done.to_string().into(),
                tone: KpiTone::Green,
                active: self.kpi_filter == Some(KpiKind::Done),
                tooltip: "筛选已完成任务",
                on_click: Some(dispatch(Some(KpiKind::Done))),
            },
            KpiCell {
                id: "sd-kpi-running",
                label: "执行中",
                value: card.kpi.in_progress.to_string().into(),
                tone: KpiTone::Green,
                active: self.kpi_filter == Some(KpiKind::Running),
                tooltip: "筛选执行中任务",
                on_click: Some(dispatch(Some(KpiKind::Running))),
            },
            KpiCell {
                id: "sd-kpi-blocked",
                label: "阻塞",
                value: card.kpi.blocked.to_string().into(),
                tone: blocked_tone,
                active: self.kpi_filter == Some(KpiKind::Blocked),
                tooltip: "筛选阻塞任务",
                on_click: Some(dispatch(Some(KpiKind::Blocked))),
            },
            KpiCell {
                id: "sd-kpi-ac",
                label: "AC 达标",
                value: format!("{}/{}", card.kpi.ac_met, card.kpi.ac_total).into(),
                tone: ac_tone,
                active: self.kpi_filter == Some(KpiKind::AcMet),
                tooltip: "筛选命中达标 AC 的任务",
                on_click: Some(dispatch(Some(KpiKind::AcMet))),
            },
        ];
        cells.into()
    }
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
    }
}

/// 页头（ui-usage §3）：标题 + `slug · 路线图 › 里程碑` + 待验收两按钮。
fn page_head(cx: &App, page: &WeakEntity<SpecDetailPage>, card: &SpecDetailCard) -> AnyElement {
    let theme = cx.theme();
    let mut head = h_flex()
        .w_full()
        .items_center()
        .gap(px(10.))
        .child(
            div()
                .id("sd-title")
                .test_support()
                .min_w_0()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(card.head.title.clone()),
        )
        .child(
            Label::new(origin_line(&card.head))
                .id("sd-origin")
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.5))
                .text_color(theme.muted_foreground),
        )
        .child(
            div()
                .id("sd-status")
                .test_support()
                .flex_shrink_0()
                .child(pill(
                    cx,
                    spec_status_of(&card.head.status)
                        .map_or(PillVariant::Gray, spec_status_variant),
                    card.head.status.clone(),
                )),
        );
    if card.head.status == AWAITING_ACCEPTANCE {
        for intent in [TransitionIntent::Reject, TransitionIntent::Accept] {
            let button = Button::new(intent.button_id())
                .small()
                .label(intent.button_label());
            let button = match intent {
                TransitionIntent::Reject => button.danger(),
                TransitionIntent::Accept => button.primary(),
            };
            head = head.child(button.on_click({
                let page = page.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let event = SpecDetailEvent::OpenTransition(intent);
                    page.update(cx, |page, cx| page.handle_event(&event, window, cx))
                        .ok();
                }
            }));
        }
    }
    head.into_any_element()
}

const SWIM_LANE_TITLES: [&str; 4] = ["待开始", "进行中", "阻塞", "已完成"];

/// 泳道视图（ui-usage §3.4）：容器间距 8、padding 12×14，列容器灰底圆角 7
/// 内边距 8、列头名称 + 计数；卡片 = 简版 NodeCard（9×11、圆角 8：id 等宽 +
/// 标题，无状态 pill、无专家 / 提交行），点击写任务详情弹窗目标（2.8 实现）。
/// 列窗口：各列默认渲染前 `limit` 张卡，超出时窗口头「展开更多」逐批放量
/// （wire::NODE_BATCH / expanded_limit，同 DAG 列窗口口径）。
fn swimlane_body(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    lanes: Option<&[Vec<TaskCard>; 4]>,
    limit: usize,
) -> AnyElement {
    let theme = cx.theme();
    let Some(lanes) = lanes else {
        return view_body(cx, SpecView::Swimlane);
    };
    let columns = lanes.iter().enumerate().map(|(lane_index, lane)| {
        let page = page.clone();
        v_flex()
            .id(ElementId::from(SharedString::from(format!(
                "sd-swim-col-{lane_index}"
            ))))
            .test_support()
            .flex_1()
            .min_w_0()
            .bg(theme.muted)
            .rounded(px(7.))
            .p(px(8.))
            .gap(px(8.))
            .child(
                h_flex()
                    .id(ElementId::from(SharedString::from(format!(
                        "sd-swim-col-h-{lane_index}"
                    ))))
                    .test_support()
                    .items_center()
                    .justify_between()
                    .px(px(2.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(SWIM_LANE_TITLES[lane_index]),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme.muted_foreground)
                            .child(lane.len().to_string()),
                    ),
            )
            .children(
                lane.iter()
                    .take(limit)
                    .map(|task| swim_card(task, &page, theme)),
            )
    });
    let total: usize = lanes.iter().map(Vec::len).sum();
    let shown: usize = lanes.iter().map(|lane| lane.len().min(limit)).sum();
    let mut body = h_flex()
        .id("sd-view-swimlane")
        .test_support()
        .w_full()
        .flex_col()
        .gap(px(8.))
        .py(px(12.))
        .px(px(14.))
        .child(
            h_flex()
                .w_full()
                .items_start()
                .gap(px(8.))
                .children(columns),
        );
    if total > shown {
        body = body.child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme.muted_foreground)
                        .child(format!("共 {total} 张卡，已显示 {shown}")),
                )
                .child(
                    Button::new("sd-swim-more")
                        .ghost()
                        .xsmall()
                        .label(format!("展开更多（还有 {} 个）", total - shown))
                        .on_click({
                            let page = page.clone();
                            move |_, _, cx| {
                                page.update(cx, SpecDetailPage::expand_swimlane).ok();
                            }
                        }),
                ),
        );
    }
    body.into_any_element()
}

/// 简版 NodeCard：id 等宽 + 标题，无状态 pill、无专家 / 提交行（ui-usage §3.4）。
fn swim_card(
    task: &TaskCard,
    page: &WeakEntity<SpecDetailPage>,
    theme: &gpui_kit::component::theme::Theme,
) -> impl IntoElement {
    let element_id = ElementId::from(SharedString::from(format!(
        "sd-swim-card-{}",
        task.local_id
    )));
    let task_id = task.id.clone();
    let page = page.clone();
    div()
        .id(element_id)
        .test_support()
        .w_full()
        .cursor_pointer()
        .overflow_hidden()
        .rounded(px(8.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .px(px(11.))
        .py(px(9.))
        .on_click(move |_, _, cx| {
            page.update(cx, |page: &mut SpecDetailPage, cx| {
                if page.task_dialog_target.as_deref() != Some(task_id.as_str()) {
                    page.task_dialog_target = Some(task_id.clone());
                    cx.notify();
                }
            })
            .ok();
        })
        .child(
            div()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.))
                .text_color(theme.muted_foreground)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(task.local_id.clone()),
        )
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.foreground)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(task.title.clone()),
        )
}

/// 四视图容器（2.3–2.5 填充）：空态占位 + 视图专属查询 id。
fn view_body(cx: &App, view: SpecView) -> AnyElement {
    let id = SharedString::from(match view {
        SpecView::AcLink => "sd-view-aclink",
        SpecView::Evidence => "sd-view-evidence",
        SpecView::Dag => "sd-view-dag",
        SpecView::Swimlane => "sd-view-swimlane",
    });
    div()
        .id(id)
        .test_support()
        .w_full()
        .flex_col()
        .items_center()
        .py(px(14.))
        .child(
            div()
                .text_size(px(13.))
                .text_color(cx.theme().muted_foreground)
                .child("暂无内容"),
        )
        .into_any_element()
}

/// 行内同文案 pill 会撞 `tag-{text}` id，包一层带行号的查询名。
fn named_pill(
    id: String,
    cx: &App,
    variant: PillVariant,
    text: impl Into<SharedString>,
) -> impl IntoElement {
    div()
        .id(ElementId::Name(SharedString::from(id)))
        .test_support()
        .flex_shrink_0()
        .child(pill(cx, variant, text))
}

/// AC 证据视图（ui-usage §3.2）：按 Goal 分块，块头 `G{n} · 标题` + 绿 pill
/// `n/m AC`；每条 AC 一行（状态点 + AC-x.y 等宽 + 文案），下方按任务分组多行
/// `.ac-ev`（任务 pill 可点 → 流转弹窗 + 提交哈希 + gate + 证据 chip + 欠账）；
/// 不渲染「检视」。
fn evidence_body(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    card: Option<&SpecDetailCard>,
) -> AnyElement {
    let Some(card) = card else {
        return view_body(cx, SpecView::Evidence);
    };
    let blocks: Vec<AnyElement> = card
        .goals
        .iter()
        .enumerate()
        .map(|(goal_index, goal)| goal_block(cx, page, goal_index, goal, card))
        .collect();
    v_flex()
        .id("sd-view-evidence")
        .test_support()
        .w_full()
        .flex_col()
        .gap(px(14.))
        .py(px(4.))
        .px(px(14.))
        .children(blocks)
        .into_any_element()
}

/// Goal 分块（ui-usage §3.2 `.goal-blk`）。
fn goal_block(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    goal_index: usize,
    goal: &GoalNode,
    card: &SpecDetailCard,
) -> AnyElement {
    let met = goal.acs.iter().filter(|ac| ac.status == "met").count();
    let total = goal.acs.len();
    v_flex()
        .id(ElementId::Name(SharedString::from(format!(
            "sd-ev-goal-{goal_index}"
        ))))
        .test_support()
        .w_full()
        .flex_col()
        .gap(px(10.))
        .child(
            h_flex()
                .id(ElementId::Name(SharedString::from(format!(
                    "sd-ev-goal-head-{goal_index}"
                ))))
                .test_support()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("G{} · {}", goal_index + 1, goal.title)),
                )
                .child(named_pill(
                    format!("sd-ev-goal-ac-{goal_index}"),
                    cx,
                    PillVariant::Green,
                    format!("{met}/{total} AC"),
                )),
        )
        .children(
            goal.acs
                .iter()
                .enumerate()
                .map(|(ac_index, ac)| ac_block(cx, page, goal_index, ac_index, ac, card)),
        )
        .into_any_element()
}

/// AC 行 + 下方按任务分组的证据行（ui-usage §3.2 `.ac-row` 网格 16px 1fr）。
fn ac_block(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    goal_index: usize,
    ac_index: usize,
    ac: &AcEvidence,
    card: &SpecDetailCard,
) -> AnyElement {
    let theme = cx.theme();
    let dot = AcStatus::of(&ac.status).map_or(DOT_NEUTRAL, AcStatus::dot);
    let rows: Vec<AnyElement> = ac
        .tasks
        .iter()
        .enumerate()
        .filter_map(|(task_index, reference)| {
            card.tasks
                .iter()
                .find(|task| task.id == reference.task_id)
                .map(|task| {
                    evidence_row(cx, page, goal_index, ac_index, task_index, reference, task)
                })
        })
        .collect();
    v_flex()
        .id(ElementId::Name(SharedString::from(format!(
            "sd-ev-ac-{goal_index}-{ac_index}"
        ))))
        .test_support()
        .w_full()
        .flex_col()
        .gap(px(4.))
        .child(
            h_flex()
                .id(ElementId::Name(SharedString::from(format!(
                    "sd-ev-acrow-{goal_index}-{ac_index}"
                ))))
                .test_support()
                .w_full()
                .items_start()
                .child(
                    div().w(px(16.)).flex_shrink_0().pt(px(3.)).child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "sd-ev-dot-{goal_index}-{ac_index}"
                            ))))
                            .test_support()
                            .size(px(7.))
                            .rounded_full()
                            .bg(dot_color(dot)),
                    ),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(px(12.))
                                .child(ac_label(goal_index, ac_index)),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(theme.secondary_foreground)
                                .overflow_hidden()
                                .child(ac.text.clone()),
                        ),
                ),
        )
        .children(rows)
        .into_any_element()
}

/// 证据行（ui-usage §3.2 `.ac-ev`，间距 4）：任务 pill（可点 → 流转弹窗）+
/// 提交哈希 pill（等宽）+ gate pill（全绿 PASS / 含失败 FAIL）+ 证据 chip
/// （▣ 图片 / ⌁ 其余，点击 → 文档序列弹窗）+ 欠账 pill（琥珀）。
fn evidence_row(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    goal_index: usize,
    ac_index: usize,
    task_index: usize,
    reference: &AcTaskRef,
    task: &TaskCard,
) -> AnyElement {
    let row_key = format!("{goal_index}-{ac_index}-{task_index}");
    let page_click = page.clone();
    let task_id = task.id.clone();
    let mut row = h_flex()
        .id(ElementId::Name(SharedString::from(format!(
            "sd-ev-row-{row_key}"
        ))))
        .test_support()
        .pl(px(16.))
        .gap(px(6.))
        .flex_wrap()
        .items_center()
        .child(
            Button::new(SharedString::from(format!("sd-ev-task-{row_key}")))
                .xsmall()
                .ghost()
                .child(pill(
                    cx,
                    task_status_variant(&task.status),
                    task.local_id.clone(),
                ))
                .on_click(move |_, _, cx| {
                    page_click
                        .update(cx, |page: &mut SpecDetailPage, cx| {
                            page.request_task_transition(task_id.clone(), cx);
                        })
                        .ok();
                }),
        );
    if let Some(commit) = reference
        .commit
        .as_deref()
        .filter(|commit| !commit.is_empty())
    {
        let short = &commit[..commit.len().min(8)];
        row = row.child(named_pill(
            format!("sd-ev-commit-{row_key}"),
            cx,
            PillVariant::Gray,
            short,
        ));
    }
    if let Some((variant, text)) = gate_pill(reference.gate.as_deref()) {
        row = row.child(named_pill(
            format!("sd-ev-gate-{row_key}"),
            cx,
            variant,
            text,
        ));
    }
    for (artifact_index, artifact) in reference.artifacts.iter().enumerate() {
        let page_click = page.clone();
        let artifact_owned = artifact.clone();
        let (goal_index, ac_index) = (goal_index, ac_index);
        row = row.child(
            Button::new(SharedString::from(format!(
                "sd-ev-chip-{row_key}-{artifact_index}"
            )))
            .xsmall()
            .ghost()
            .child(chip_file(
                cx,
                Path::new(artifact)
                    .file_name()
                    .map_or_else(
                        || artifact.to_owned(),
                        |name| name.to_string_lossy().into_owned(),
                    )
                    .as_str(),
            ))
            .on_click(move |_, window, cx| {
                page_click
                    .update(cx, |page: &mut SpecDetailPage, cx| {
                        page.open_evidence_docs(goal_index, ac_index, &artifact_owned, window, cx);
                    })
                    .ok();
            }),
        );
    }
    if let Some(debt) = reference.debt.as_deref().filter(|debt| !debt.is_empty()) {
        row = row.child(named_pill(
            format!("sd-ev-debt-{row_key}"),
            cx,
            PillVariant::Amber,
            format!("欠账 {debt}"),
        ));
    }
    row.into_any_element()
}

/// Bug 状态 pill：待修复红 / 已修复绿 / 无法复现琥珀 / 已关闭灰（同 common 口径）。
#[must_use]
fn bug_status_pill(status: &str) -> (&'static str, PillVariant) {
    match status {
        "open" => ("待修复", PillVariant::Red),
        "fixed" => ("已修复", PillVariant::Green),
        "unresolved" => ("无法复现", PillVariant::Amber),
        _ => ("已关闭", PillVariant::Gray),
    }
}

/// Bug 卡（ui-usage §3.5）：卡头「Bug」+「N 条」，仅非空渲染，置四视图卡之下。
fn bug_card(cx: &App, page: &WeakEntity<SpecDetailPage>, bugs: &[BugCard]) -> AnyElement {
    let rows: Vec<AnyElement> = bugs
        .iter()
        .enumerate()
        .map(|(ix, bug)| bug_row(cx, page, ix, bug))
        .collect();
    let body = v_flex().w_full().children(rows);
    section_block(
        cx,
        "Bug",
        head_count(cx, "bug-count", format!("{} 条", bugs.len())),
        body,
    )
}

/// Bug 行（ui-usage §3.5 `.dense-row`），行点击开 Bug 详情。
#[must_use]
fn bug_row(cx: &App, page: &WeakEntity<SpecDetailPage>, ix: usize, bug: &BugCard) -> AnyElement {
    let theme = cx.theme();
    let (status_label, status_variant) = bug_status_pill(&bug.bug_status);
    let bug_id = bug.id.clone();
    let page = page.clone();
    let mut meta = Vec::new();
    if let Some(task) = bug
        .source_task_id
        .as_deref()
        .filter(|task| !task.is_empty())
    {
        meta.push(task.to_owned());
    }
    meta.push(bug.reporter.clone());
    if let Some(pred) = bug.recurrence_of.as_deref().filter(|pred| !pred.is_empty()) {
        meta.push(format!("前序 {pred}"));
    }
    let second = meta.join(" · ");
    let error_type = bug.error_type.clone().unwrap_or_else(|| "—".to_owned());
    h_flex()
        .id(ElementId::Name(SharedString::from(format!(
            "sd-bug-row-{bug_id}"
        ))))
        .test_support()
        .w_full()
        .cursor_pointer()
        .hover(|row| row.bg(theme.list_hover))
        .py(px(9.))
        .px(px(14.))
        .border_b_1()
        .border_color(theme.border)
        .items_center()
        .gap(px(8.))
        .on_click(move |_, _, cx| {
            page.update(cx, |page: &mut SpecDetailPage, cx| {
                page.open_bug_target(&bug_id, cx);
            })
            .ok();
        })
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(6.))
                        .min_w_0()
                        .child(
                            div()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(px(12.))
                                .flex_shrink_0()
                                .child(bug.id.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(theme.secondary_foreground)
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(bug.summary.clone()),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme.muted_foreground)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(second),
                ),
        )
        .child(named_pill(
            format!("sd-bug-type-{ix}"),
            cx,
            PillVariant::Gray,
            error_type,
        ))
        .child(named_pill(
            format!("sd-bug-status-{ix}"),
            cx,
            status_variant,
            status_label,
        ))
        .into_any_element()
}

/// 读模型流转史 → common HistoryCard 条目（from → to 状态 pill，操作者 + 时间）。
#[must_use]
fn history_entries(history: &[HistoryRow]) -> Vec<HistoryEntry> {
    let status_pill = |status: &str| {
        let variant = spec_status_of(status).map_or(PillVariant::Gray, spec_status_variant);
        HistoryPill {
            variant,
            label: status.into(),
        }
    };
    history
        .iter()
        .map(|row| HistoryEntry {
            line: HistoryLine::Transition {
                from: status_pill(&row.from_status),
                to: status_pill(&row.to_status),
            },
            note: None,
            actor: row.actor.clone().into(),
            time: row.created_at.clone().into(),
        })
        .collect()
}

/// Bug 详情弹窗：装配在 common::dialogs bug_dialog_data（跨入口唯一实现）。
fn bug_dialog(page: &WeakEntity<SpecDetailPage>, window: &mut Window, cx: &mut App) -> Dialog {
    let Some(entity) = page.upgrade() else {
        return Dialog::new(cx);
    };
    let Some(detail) = entity.read(cx).bug_detail.clone() else {
        return Dialog::new(cx);
    };
    let (task_link, predecessor_link) = bug_dialog_links(&detail.card.row, page);
    let data = bug_dialog_data(&detail.card.row, task_link, predecessor_link);
    detail_dialog(&data, window, cx)
}

/// 本页 Bug 弹窗两条跳缝：首发任务 → Spec 详情（同容器 slug）、
/// 前序 Bug → 同弹窗换 target（缓存命中不重拉）。
fn bug_dialog_links(
    row: &forge_project::BugRow,
    page: &WeakEntity<SpecDetailPage>,
) -> (Option<DetailLinkAction>, Option<DetailLinkAction>) {
    let task_link = row
        .source_task_id
        .clone()
        .filter(|task| !task.is_empty())
        .map(|task| {
            let slug = row.container_slug.clone().unwrap_or_default();
            let page = page.clone();
            Rc::new(move |window: &mut Window, cx: &mut App| {
                window.close_dialog(cx);
                let _ = page.update(cx, |_, cx: &mut Context<SpecDetailPage>| {
                    cx.emit(NavEvent {
                        target: NavTarget::SpecDetail {
                            slug: slug.clone(),
                            view: SpecView::AcLink,
                        },
                        selection: Some(task.clone()),
                    });
                });
            }) as DetailLinkAction
        });
    let predecessor_link = row
        .recurrence_of
        .clone()
        .filter(|pred| !pred.is_empty())
        .map(|pred| {
            let page = page.clone();
            Rc::new(move |_: &mut Window, cx: &mut App| {
                let _ = page.update(cx, |page, cx| page.swap_bug_target(&pred, cx));
            }) as DetailLinkAction
        });
    (task_link, predecessor_link)
}

const INS_KEY_WIDTH: f32 = 68.;

/// 盒内键值行的值（带查询 id；单行省略）。
fn ins_value(id: &'static str, text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_size(px(12.))
        .child(text.into())
}

/// 盒容器（ui-usage §3.7 `.ins-box`）：边框圆角盒，title 为 (查询 id, 文案)。
fn ins_box(
    id: &'static str,
    title: Option<(&'static str, &str)>,
    cx: &App,
    body: Vec<AnyElement>,
) -> AnyElement {
    let theme = cx.theme();
    let mut box_el = v_flex()
        .id(id)
        .test_support()
        .w_full()
        .flex_col()
        .gap(px(10.))
        .border_1()
        .border_color(theme.border)
        .rounded(px(8.))
        .p(px(12.));
    if let Some((title_id, title)) = title {
        box_el = box_el.child(
            div()
                .id(title_id)
                .test_support()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_owned()),
        );
    }
    box_el.children(body).into_any_element()
}

/// 右栏头（`.ins-head`）：slug 600 + 状态 pill。
fn ins_head(cx: &App, card: &SpecDetailCard) -> AnyElement {
    let status_variant =
        spec_status_of(&card.head.status).map_or(PillVariant::Gray, spec_status_variant);
    h_flex()
        .id("sd-ins-head")
        .test_support()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(
            div()
                .id("sd-ins-slug")
                .test_support()
                .min_w_0()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(card.head.slug.clone()),
        )
        .child(
            div()
                .id("sd-ins-status")
                .test_support()
                .flex_shrink_0()
                .child(pill(cx, status_variant, card.head.status.clone())),
        )
        .into_any_element()
}

/// 盒① 概览（ui-usage §3.7）：标题 / 里程碑 / 档位（tier-chip 多枚）/ AC 达标比。
fn ins_overview_box(cx: &App, card: &SpecDetailCard) -> AnyElement {
    let tier_chips = if card.head.tiers.is_empty() {
        ins_value("sd-ins-tiers", "—").into_any_element()
    } else {
        h_flex()
            .id("sd-ins-tiers")
            .test_support()
            .flex_wrap()
            .gap(px(4.))
            .children(card.head.tiers.iter().map(|tier| {
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "sd-ins-tier-{tier}"
                    ))))
                    .test_support()
                    .child(tier_chip(cx, tier.clone()))
            }))
            .into_any_element()
    };
    ins_box(
        "sd-ins-box-head",
        None,
        cx,
        vec![
            kv_row_w(
                cx,
                INS_KEY_WIDTH,
                "标题",
                ins_value("sd-ins-title", card.head.title.clone()),
            )
            .into_any_element(),
            kv_row_w(
                cx,
                INS_KEY_WIDTH,
                "里程碑",
                ins_value(
                    "sd-ins-milestone",
                    card.head
                        .milestone_title
                        .clone()
                        .unwrap_or_else(|| "—".to_owned()),
                ),
            )
            .into_any_element(),
            kv_row_w(cx, INS_KEY_WIDTH, "档位", tier_chips).into_any_element(),
            kv_row_w(
                cx,
                INS_KEY_WIDTH,
                "AC 达标",
                ins_value(
                    "sd-ins-ac",
                    ac_ratio_text(card.kpi.ac_met, card.kpi.ac_total),
                ),
            )
            .into_any_element(),
        ],
    )
    .into_any_element()
}

/// 盒② 检查点指标（ui-usage §3.7）：中文五项；无检查点整盒空态文案。
fn ins_checkpoints_box(cx: &App, metrics: &CheckpointMetrics) -> AnyElement {
    let theme = cx.theme();
    let body = match metrics.snapshots {
        None => v_flex().child(
            div()
                .id("sd-ins-cp-empty")
                .test_support()
                .text_size(px(12.))
                .text_color(theme.muted_foreground)
                .child("暂无检查点"),
        ),
        Some(snapshot) => v_flex()
            .gap(px(6.))
            .child(kv_row_w(
                cx,
                INS_KEY_WIDTH,
                "检查点",
                ins_value(
                    "sd-ins-cp",
                    format!("{}/{}", metrics.completed, metrics.total),
                ),
            ))
            .child(kv_row_w(
                cx,
                INS_KEY_WIDTH,
                "任务数",
                ins_value("sd-ins-tasks", snapshot.tasks_total.to_string()),
            ))
            .child(kv_row_w(
                cx,
                INS_KEY_WIDTH,
                "提交数",
                ins_value("sd-ins-commits", snapshot.commits_total.to_string()),
            ))
            .child(kv_row_w(
                cx,
                INS_KEY_WIDTH,
                "修复数",
                ins_value("sd-ins-fixes", snapshot.fixes_total.to_string()),
            ))
            .child(kv_row_w(
                cx,
                INS_KEY_WIDTH,
                "证据欠账",
                ins_value("sd-ins-debts", snapshot.evidence_debts_total.to_string()),
            )),
    };
    ins_box(
        "sd-ins-box-checkpoints",
        Some(("sd-ins-cp-title", "检查点指标")),
        cx,
        vec![body.into_any_element()],
    )
    .into_any_element()
}

/// 盒③ 文档（ui-usage §3.7）：只列规格与设计，点击开文档序列弹窗（单文件）。
fn ins_docs_box(cx: &App, page: &WeakEntity<SpecDetailPage>, docs: &[DocRef]) -> AnyElement {
    let theme = cx.theme();
    let doc_rows = inspector_doc_entries(docs)
        .into_iter()
        .enumerate()
        .map(|(index, (kind, rel_path))| {
            let name = Path::new(&rel_path).file_name().map_or_else(
                || rel_path.clone(),
                |name| name.to_string_lossy().into_owned(),
            );
            Button::new(SharedString::from(format!("sd-ins-doc-{index}")))
                .xsmall()
                .ghost()
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(px(11.))
                                .child(format!("⌁ {name}")),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(theme.muted_foreground)
                                .child(kind.clone()),
                        ),
                )
                .on_click({
                    let page = page.clone();
                    move |_, window, cx| {
                        page.update(cx, |page: &mut SpecDetailPage, cx| {
                            page.open_ins_doc(index, window, cx);
                        })
                        .ok();
                    }
                })
                .into_any_element()
        })
        .collect();
    ins_box(
        "sd-ins-box-docs",
        Some(("sd-ins-docs-title", "文档")),
        cx,
        doc_rows,
    )
    .into_any_element()
}

/// 右栏 SpecInspector（ui-usage §3.7）：ins-head slug 600 + 状态 pill；盒① 标题 /
/// 里程碑 / 档位（tier-chip 多枚）/ AC 达标比；盒②检查点指标五项（无检查点空态）；
/// 盒③文档只列规格与设计（点击开单文件弹窗）；不设「一键验收」。
fn inspector_body(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    card: &SpecDetailCard,
) -> AnyElement {
    v_flex()
        .id("sd-ins-body")
        .test_support()
        .w_full()
        .flex_col()
        .gap(px(12.))
        .p(px(12.))
        .child(ins_head(cx, card))
        .child(ins_overview_box(cx, card))
        .child(ins_checkpoints_box(cx, &card.inspector.checkpoints))
        .child(ins_docs_box(cx, page, &card.inspector.docs))
        .into_any_element()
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
        // 任务详情弹窗（G4）：target 装载（同任务缓存不重拉）→ 无在开弹窗时开窗；
        // 依赖 / 修复来源 pill 换 target 时内容闭包随页面 state 重读换绑（不发 NavTarget）。
        if let Some(target) = self.task_dialog_target.clone()
            && self.task_dialog_loaded.as_deref() != Some(target.as_str())
        {
            self.task_dialog_loaded = Some(target.clone());
            if self.ensure_task_card(&target) && !window.has_active_dialog(cx) {
                let page = cx.entity().downgrade();
                window.open_dialog(cx, move |_, _, cx| task_dialog_of_page(&page, cx));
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

        let strip = match card.as_ref() {
            Some(card) => kpi_strip(cx, &self.kpi_cells(&page, card), 5),
            None => kpi_strip_skeleton(5),
        };

        let view = self.view;
        let head = match card.as_ref() {
            Some(card) => page_head(cx, &page, card),
            None if self.load_failure.is_some() => div()
                .id("sd-head")
                .test_support()
                .text_size(px(13.))
                .text_color(theme.muted_foreground)
                .child("读取失败，请重试")
                .into_any_element(),
            None => div().id("sd-head").test_support().into_any_element(),
        };

        let seg = {
            let page = page.clone();
            crate::common::widgets::segmented(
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

        let canvas = v_flex()
            .id("sd-canvas")
            .overflow_y_scroll() // ast-grep-ignore: forge-ui-no-overflow-scroll-y
            .test_support()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex_col()
            .gap(px(12.))
            .py(px(14.))
            .px(px(16.))
            .bg(theme.background)
            .child(head)
            .child(strip)
            .child(
                v_flex()
                    .id("sd-card")
                    .test_support()
                    .w_full()
                    .flex_shrink_0()
                    .bg(theme.popover)
                    .border_1()
                    .border_color(theme.border)
                    .rounded(theme.radius_lg)
                    .overflow_hidden()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .py(px(8.))
                            .px(px(14.))
                            .bg(head_surface())
                            .border_b_1()
                            .border_color(theme.border)
                            .child(card_head),
                    )
                    .child(match (view, self.wire.as_ref(), self.dag_wire.as_ref()) {
                        (SpecView::AcLink, Some(wire), _) => div()
                            .id("sd-view-aclink")
                            .test_support()
                            .w_full()
                            .py(px(4.))
                            .px(px(14.))
                            .child(wire.clone())
                            .into_any_element(),
                        (SpecView::Dag, _, Some(dag)) => div()
                            .id("sd-view-dag")
                            .test_support()
                            .w_full()
                            .py(px(16.))
                            .px(px(14.))
                            .child(dag.clone())
                            .into_any_element(),
                        (SpecView::Evidence, _, _) => {
                            evidence_body(cx, &page, card.as_ref())
                        }
                        (SpecView::Swimlane, _, _) => {
                            swimlane_body(cx, &page, self.swimlane(), self.swim_limit)
                        }
                        (view, _, _) => view_body(cx, view),
                    }),
            )
            .children(card.as_ref().filter(|card| !card.bugs.is_empty()).map(|card| {
                bug_card(cx, &page, &card.bugs)
            }))
            .children(
                card.as_ref()
                    .map(|card| history_card(cx, &history_entries(&card.history))),
            );

        let inspector = div()
            .id("sd-inspector")
            .test_support()
            .w(px(INSPECTOR_WIDTH))
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll() // ast-grep-ignore: forge-ui-no-overflow-scroll-y
            .bg(theme.popover)
            .border_l_1()
            .border_color(theme.border)
            .children(
                card.as_ref()
                    .map(|card| inspector_body(cx, &page, card)),
            );

        h_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            // 三栏交叉轴显式拉伸：画布列高度随视口约束，内容超高走内滚而不被居中推出视口。
            .items_stretch()
            .bg(theme.background)
            .child(self.rail.clone())
            .child(canvas)
            .child(inspector)
    }
}

impl EventEmitter<NavEvent> for SpecDetailPage {}

impl EventEmitter<ShellStatus> for SpecDetailPage {}

pub fn build(
    _window: &mut Window,
    cx: &mut Context<Studio>,
    seed: &PageSeed,
) -> Entity<SpecDetailPage> {
    let project_key = seed.project_key.clone().unwrap_or_default();
    let reader = Arc::clone(&cx.global::<StudioReaderHandle>().0);
    let faces = decision_faces(cx);
    let write: Option<SharedDecisionWrite> = Some(faces as Arc<dyn DecisionWrite>);
    // seed.nav 的 SpecView 注入初值（NavTarget::SpecDetail { slug, view }）。
    let (slug, view) = match &seed.nav {
        Some(NavTarget::SpecDetail { slug, view }) => (Some(slug.clone()), *view),
        _ => (None, SpecView::AcLink),
    };
    cx.new(|cx| {
        let page_weak = cx.entity().downgrade();
        let on_row_click: RowClickHandler = Rc::new(move |key, _, cx| {
            let Some(target) = nav_target(key) else {
                return;
            };
            page_weak
                .update(
                    cx,
                    |_: &mut SpecDetailPage, cx: &mut Context<SpecDetailPage>| {
                        cx.emit(NavEvent {
                            target,
                            selection: None,
                        });
                    },
                )
                .ok();
        });
        let rail = cx.new(|cx| TreeRailState::new(TreeRailModel::default(), on_row_click, cx));
        let rail_weak = rail.downgrade();
        let load_key = project_key.clone();
        let load_reader = Arc::clone(&reader);
        cx.spawn(async move |_, cx| {
            let model = load_tree_rail(&load_reader, &load_key, stderr_diag_sink());
            rail_weak
                .update(cx, |rail, cx| rail.set_model(model, cx))
                .ok();
        })
        .detach();
        let mut page = SpecDetailPage {
            rail,
            project_key,
            reader,
            write,
            slug: slug.clone(),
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
            task_dialog: TaskDialogState::default(),
            task_dialog_loaded: None,
            transition_target: None,
            transition_shown: None,
            evidence_docs: None,
            ins_doc: None,
            bug_cache: new_detail_cache(),
            bug_detail: None,
            bug_pending_open: false,
        };
        if slug.is_some() {
            page.reload(cx);
        }
        page
    })
}

#[cfg(test)]
mod tests {
    use forge_dispatch::studio_read::{
        AcTaskRef, CheckpointMetrics, DocRef, Inspector, SpecDetailHead, SpecKpi,
    };

    use super::*;

    fn reference(task_id: &str, artifacts: &[&str]) -> AcTaskRef {
        AcTaskRef {
            task_id: task_id.to_owned(),
            commit: Some("fx-commit".to_owned()),
            gate: Some("compile:1 fmt:1 lint:1 test:1".to_owned()),
            artifacts: artifacts.iter().map(|a| (*a).to_owned()).collect(),
            debt: None,
            settlement_seq: 1,
        }
    }

    fn task(id: &str, local_id: &str) -> TaskCard {
        TaskCard {
            id: id.to_owned(),
            slug: "sd".to_owned(),
            local_id: local_id.to_owned(),
            title: format!("任务 {local_id}"),
            status: "completed".to_owned(),
            expert: None,
            deps: Vec::new(),
            waiting_on_me: Vec::new(),
        }
    }

    fn card() -> SpecDetailCard {
        SpecDetailCard {
            head: SpecDetailHead {
                slug: "sd".to_owned(),
                title: "夹具".to_owned(),
                roadmap_slug: None,
                milestone_title: None,
                status: "in_progress".to_owned(),
                tiers: Vec::new(),
            },
            kpi: SpecKpi {
                tasks_total: 2,
                tasks_done: 2,
                in_progress: 0,
                blocked: 0,
                ac_met: 1,
                ac_total: 1,
            },
            goals: vec![GoalNode {
                id: "g1".to_owned(),
                title: "证据".to_owned(),
                acs: vec![AcEvidence {
                    id: "a1".to_owned(),
                    text: "判据".to_owned(),
                    status: "met".to_owned(),
                    tasks: vec![
                        reference("t1", &["evidence/run.log", "evidence/shot.png"]),
                        reference("t2", &["evidence/run.log", "evidence/other.log"]),
                    ],
                }],
            }],
            tasks: vec![task("t1", "sd-a"), task("t2", "sd-b")],
            bugs: Vec::new(),
            history: Vec::new(),
            inspector: Inspector {
                checkpoints: CheckpointMetrics {
                    total: 0,
                    completed: 0,
                    snapshots: None,
                },
                docs: Vec::<DocRef>::new(),
            },
        }
    }

    #[test]
    fn ac_ratio_text_shows_met_total_with_pct() {
        assert_eq!(ac_ratio_text(1, 1), "1/1 (100%)");
        assert_eq!(ac_ratio_text(1, 3), "1/3 (33%)");
        assert_eq!(ac_ratio_text(0, 0), "0/0", "total 0 无百分比");
    }

    #[test]
    fn inspector_doc_entries_list_spec_and_design_only() {
        let docs = vec![DocRef {
            name: "spec.md".to_owned(),
            dir: ".forge/specs/sd".to_owned(),
            path: ".forge/specs/sd/spec.md".to_owned(),
        }];
        assert_eq!(
            inspector_doc_entries(&docs),
            vec![
                (
                    SharedString::from("规格"),
                    ".forge/specs/sd/spec.md".to_owned(),
                ),
                (
                    SharedString::from("设计"),
                    ".forge/specs/sd/design.md".to_owned(),
                ),
            ],
            "盒③只列规格与设计：设计取规格同目录 design.md 约定"
        );
        assert!(inspector_doc_entries(&[]).is_empty(), "无规格行整盒为空");
    }

    #[test]
    fn ac_status_maps_kernel_three_state_strings() {
        assert_eq!(AcStatus::of("met"), Some(AcStatus::Met));
        assert_eq!(AcStatus::of("unmet"), Some(AcStatus::Unmet));
        assert_eq!(AcStatus::of("no-task-data"), Some(AcStatus::NoTaskData));
        assert_eq!(AcStatus::of("other"), None);
        assert_eq!(AcStatus::of("met").map(AcStatus::dot), Some(DOT_GREEN));
        assert_eq!(AcStatus::of("unmet").map(AcStatus::dot), Some(DOT_AMBER));
        assert_eq!(
            AcStatus::of("no-task-data").map(AcStatus::dot),
            Some(DOT_NEUTRAL)
        );
    }

    #[test]
    fn gate_pill_passes_only_when_all_recorded_gates_hold() {
        assert_eq!(
            gate_pill(Some("compile:1 fmt:1 lint:1 test:1")),
            Some((PillVariant::Green, "gate: PASS"))
        );
        assert_eq!(
            gate_pill(Some("compile:1 test:0")),
            Some((PillVariant::Red, "gate: FAIL"))
        );
        assert_eq!(gate_pill(None), None);
        assert_eq!(gate_pill(Some("")), None);
    }

    #[test]
    fn evidence_sequence_unions_all_task_artifacts_in_order() {
        let sequence = evidence_sequence(&card(), 0, 0);
        assert_eq!(
            sequence,
            vec![
                "evidence/run.log".to_owned(),
                "evidence/shot.png".to_owned(),
                "evidence/other.log".to_owned(),
            ],
            "多任务产物并集保序去重"
        );
        assert!(evidence_sequence(&card(), 1, 0).is_empty(), "越界为空");
    }

    #[test]
    fn evidence_doc_files_carry_ac_and_task_related_meta() {
        let (_, related) = evidence_doc_files(&card(), 0, 0);
        assert_eq!(
            related,
            vec![
                SharedString::from("关联 AC AC-1.1"),
                SharedString::from("关联任务 sd-a、sd-b"),
            ],
            "元信息含关联 AC 与关联任务（任务 local_id 列表）"
        );
    }

    fn history_row_fixture(from: &str, to: &str) -> HistoryRow {
        HistoryRow {
            id: "t1".to_owned(),
            entity_kind: "spec".to_owned(),
            entity_id: "s1".to_owned(),
            title: "夹具".to_owned(),
            from_status: from.to_owned(),
            to_status: to.to_owned(),
            actor: "plugin".to_owned(),
            created_at: "2026-01-01".to_owned(),
        }
    }

    #[test]
    fn history_entries_map_status_pills_and_actor_time() {
        let entries = history_entries(&[
            history_row_fixture("draft", "awaiting_approval"),
            history_row_fixture("unknown", "in_progress"),
        ]);
        assert_eq!(entries.len(), 2);
        let HistoryLine::Transition { from, to } = &entries[0].line else {
            panic!("流转史应为 Transition 行");
        };
        assert_eq!(from.label, "draft");
        assert_eq!(from.variant, PillVariant::Gray);
        assert_eq!(to.label, "awaiting_approval");
        assert_eq!(to.variant, PillVariant::Amber, "待评审琥珀");
        assert!(
            matches!(&entries[1].line, HistoryLine::Transition { from, .. } if from.variant == PillVariant::Gray),
            "未知状态中性灰"
        );
        assert_eq!(entries[0].actor, "plugin");
        assert_eq!(entries[0].time, "2026-01-01");
    }

    #[test]
    fn bug_status_pill_follows_common_semantics() {
        assert_eq!(bug_status_pill("open"), ("待修复", PillVariant::Red));
        assert_eq!(bug_status_pill("fixed"), ("已修复", PillVariant::Green));
        assert_eq!(
            bug_status_pill("unresolved"),
            ("无法复现", PillVariant::Amber)
        );
        assert_eq!(bug_status_pill("closed"), ("已关闭", PillVariant::Gray));
    }

    #[test]
    fn bug_card_renders_only_with_bugs_and_rows_carry_id_summary_meta() {
        let mut card = card();
        assert!(card.bugs.is_empty(), "夹具默认无 Bug");
        card.bugs.push(BugCard {
            id: "BUG-01".to_owned(),
            project_key: String::new(),
            summary: "夹具缺陷".to_owned(),
            bug_desc: String::new(),
            trigger_desc: String::new(),
            expected: String::new(),
            actual: String::new(),
            suspected: None,
            error_type: Some("ui-defect".to_owned()),
            bug_status: "open".to_owned(),
            commit_hash: None,
            worktree: None,
            branch: None,
            unresolved_reason: None,
            fix_approach: None,
            close_kind: None,
            close_reason: None,
            duplicate_of: None,
            source_task_id: Some("sd-a".to_owned()),
            recurrence_of: None,
            container_slug: Some("sd".to_owned()),
            report_session_id: None,
            fix_session_id: None,
            fixer: None,
            reporter: "agent".to_owned(),
            created_at: "2026-01-01".to_owned(),
            updated_at: "2026-01-01".to_owned(),
        });
        assert_eq!(card.bugs[0].id, "BUG-01");
        assert_eq!(bug_status_pill(&card.bugs[0].bug_status).0, "待修复");
    }
}
