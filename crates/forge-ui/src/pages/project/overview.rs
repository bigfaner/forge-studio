//! 概览页 L5（ui-usage §1 / architecture §3–§4）：三栏装配（224 / 1fr / 310）、
//! 中画布区块顺序与显示条件、KPI 五格、响应式 <1120；`OverviewEvent` 一次定全，
//! 后续区块卡只发不增。读面装配全部经 `overview_data`，本文件不直接调内核。

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use forge_spec::machines::{SPEC_MACHINE, SpecStatus};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::Size;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Axis, Bounds, ClickEvent, Context, DragMoveEvent, ElementId,
    Entity, EventEmitter, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Render, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, WeakEntity, Window, div, px,
};

use forge_dispatch::studio_read::{AttemptRow, SpecCard, WORKER_SLOT_CAPACITY, WorkerCard};
use forge_dispatch::timeline::TimelineFilter;

use crate::Studio;
use crate::common::bug_read::{BugDetailCache, new_detail_cache, open_bug};
use crate::common::dialogs::{
    CommitDetailDialogState, CommitDialogHost, DetailDialogData, DetailDialogKind,
    DetailLinkAction, DetailRow, DocFile, DocSequenceState, TransitionCheck, TransitionDialogData,
    TransitionDialogState, TransitionEdge, TransitionEdgeVerdict, bug_dialog_data, detail_dialog,
    doc_failure_parts, doc_path_of, doc_sequence_dialog, doc_size_label, doc_updated_label,
    read_doc_file, transition_dialog,
};
use crate::common::pager::window as pager_window;
use crate::common::pager::{PagerState, list_cap, pager_bar};
use crate::common::widgets::{self as widgets};
use crate::common::widgets::{
    KpiCell, KpiClick, KpiTone, PillVariant, kpi_strip, kpi_strip_skeleton, pill,
};
use crate::common::wire::{TREE_RAIL_WIDTH, TreeRailState};
use crate::pages::project::config::{self, ProjectConfig};
use crate::pages::project::overview_data::{
    self, BugTopRow, DecisionItem, DecisionSource, KernelOverview, KpiCounts, LoadFailure,
    OverviewReadSource, TimelineRow, WorkerDetailView,
};

use crate::pages::project::worker_inspector::{expert_label_of, worker_inspector};
use crate::pages::{NavEvent, NavTarget, PageSeed, SpecView};
use crate::shell_counts::ShellStatus;
use crate::studio_read::{
    DecisionWrite, SharedDecisionWrite, SharedReader, StudioReaderHandle, WriteFailure,
    stderr_diag_sink,
};
use crate::theme::{DOT_AMBER, dot_color, head_surface, soft_amber};
use gpui_kit::base::TestTextExt as _;
use gpui_kit::base::text::TextViewState;

/// 窄屏断点（ui-usage §2）：主区宽低于该值收右栏、左树与 KPI 布局。
const NARROW_BREAKPOINT: f32 = 1120.;
const RAIL_NARROW_WIDTH: f32 = 200.;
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
/// 进行中列表每页行数（AC：列表分页每页 10）。
const ACTIVE_PAGE_SIZE: u64 = 10;

/// 进行中四分段（ui-usage §1.2 ③）：工人 / 尝试 / 时间线 / 审计，默认工人。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActiveTab {
    #[default]
    Workers,
    Attempts,
    Timeline,
    Audit,
}

impl ActiveTab {
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Workers => 0,
            Self::Attempts => 1,
            Self::Timeline => 2,
            Self::Audit => 3,
        }
    }

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Attempts,
            2 => Self::Timeline,
            3 => Self::Audit,
            _ => Self::Workers,
        }
    }
}

/// 页内滚动锚点区块（KPI 格 1 / 5 点击定位，不换页）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverviewBlock {
    Decisions,
    Active,
}

/// 概览页事件词汇表（architecture §3）：区块回调一律上抛本枚举，页面统一分派。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverviewEvent {
    OpenSpec {
        slug: String,
        view: SpecView,
    },
    OpenRoadmap {
        slug: String,
    },
    OpenLedger,
    OpenBug {
        bug_id: String,
    },
    SelectWorker {
        session_id: String,
    },
    CloseWorker,
    OpenHostItem {
        item: String,
    },
    ScrollTo(OverviewBlock),
    OpenTransitionDialog {
        slug: String,
    },
    OpenDocSequence {
        key: String,
        title: String,
        paths: Vec<String>,
    },
    TransitionRequested {
        slug: String,
        to: SpecStatus,
    },
    AcceptDecision {
        key: String,
        slug: String,
    },
    DeriveFix {
        key: String,
    },
    InterruptDecision {
        key: String,
    },
}

/// 事件 → 跨页导航目标（`None` = 页内消化）。
#[must_use]
fn event_nav_target(event: &OverviewEvent) -> Option<NavTarget> {
    match event {
        OverviewEvent::OpenSpec { slug, view } => Some(NavTarget::SpecDetail {
            slug: slug.clone(),
            view: *view,
        }),
        OverviewEvent::OpenRoadmap { slug } => Some(NavTarget::Roadmap { slug: slug.clone() }),
        OverviewEvent::OpenLedger => Some(NavTarget::Ledger),
        OverviewEvent::ScrollTo(_)
        | OverviewEvent::OpenBug { .. }
        | OverviewEvent::SelectWorker { .. }
        | OverviewEvent::CloseWorker
        | OverviewEvent::OpenHostItem { .. }
        | OverviewEvent::OpenTransitionDialog { .. }
        | OverviewEvent::OpenDocSequence { .. }
        | OverviewEvent::TransitionRequested { .. }
        | OverviewEvent::AcceptDecision { .. }
        | OverviewEvent::DeriveFix { .. }
        | OverviewEvent::InterruptDecision { .. } => None,
    }
}

/// 待裁决行阶段 pill 文案（ui-design §3.3 四行名）。
#[must_use]
fn phase_label(phase: &str) -> &str {
    match phase {
        "acceptance" => "待验收",
        "blocked" => "受阻 · 待处置",
        "dispatch" => "输入未送达",
        "escalation" => "等待回答",
        other => other,
    }
}

/// 参考文件序列中的 spec slug（acceptance 行的「核对 AC」跳转目标）。
#[must_use]
fn spec_slug_from_refs(refs: &[String]) -> Option<String> {
    refs.iter().find_map(|path| {
        let rest = path.strip_prefix(".forge/specs/")?;
        rest.strip_suffix("/spec.md").map(str::to_owned)
    })
}

/// 待裁决行动作模型（原型 studio-v4 dec-row 动作表；内核写缝四动作）。
#[derive(Debug, Clone, PartialEq, Eq)]
enum DecisionAction {
    CheckAc { slug: String },
    Accept { slug: String },
    Reject { slug: String },
    DeriveFix,
    Interrupt,
}

/// 行动作计划：验收行走 核对 AC / 验收通过 / 打回；受阻行 批准派生修复卡 / 转中断；
/// 等待回答行 转中断；输入未送达行的内核动作（重试）无 UI 写缝背书，不渲染。
#[must_use]
fn action_plan(item: &DecisionItem) -> Vec<DecisionAction> {
    let slug = spec_slug_from_refs(&item.refs);
    match item.phase.as_str() {
        "acceptance" => {
            let mut plan = Vec::new();
            if let Some(slug) = slug.clone() {
                plan.push(DecisionAction::CheckAc { slug });
            }
            if let Some(slug) = slug {
                plan.push(DecisionAction::Accept { slug: slug.clone() });
                plan.push(DecisionAction::Reject { slug });
            }
            plan
        }
        "blocked" => vec![DecisionAction::DeriveFix, DecisionAction::Interrupt],
        "escalation" => vec![DecisionAction::Interrupt],
        _ => Vec::new(),
    }
}

/// 待裁决区显示条件：有待裁决才显示（读面未就绪按无待裁决收敛）。
#[must_use]
fn decisions_shown(kpi: Option<&KpiCounts>) -> bool {
    kpi.is_some_and(|kpi| kpi.pending_decisions > 0)
}

/// 滚动锚点的画布子项序号：KPI 恒在第 0 位，其后按显示条件排。
#[must_use]
fn block_index(decisions: bool, block: OverviewBlock) -> usize {
    match block {
        OverviewBlock::Decisions => 1,
        OverviewBlock::Active => usize::from(decisions) + 1,
    }
}

/// 进行中裁决动作键（动作 stem + 目标 slug / item key）：禁用与转圈只作用于该行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionActionKey(SharedString);

impl DecisionActionKey {
    fn new(stem: &str, target: &str) -> Self {
        Self(SharedString::from(format!("{stem}|{target}")))
    }
}

/// 待裁决写动作任务：键与成功文案随动作定死，写径落点为注入的 `DecisionWrite`。
enum DecisionWriteJob {
    Accept {
        slug: String,
        title: String,
    },
    Reject {
        slug: String,
        note: String,
    },
    DeriveFix {
        task_id: String,
        title: String,
    },
    Interrupt {
        task_id: String,
        title: String,
    },
    TransitionSpec {
        slug: String,
        to: SpecStatus,
        note: String,
    },
}

/// 写径结算：成功只带 toast 文案（结果走 toast，不落报告行），失败带动作名与 typed 失败。
enum DecisionWriteOutcome {
    Done {
        toast: String,
        reload_specs: bool,
    },
    Failed {
        action: &'static str,
        failure: WriteFailure,
    },
}

/// 失败 toast 文案：`{动作名}失败：[code] detail`（studio_read 写径契约）。
#[must_use]
fn failure_toast(action: &str, failure: &WriteFailure) -> String {
    format!("{action}失败：{failure}")
}

/// 行动作对应的写径键（核对 AC 是读动作，不进写径）。
#[must_use]
fn action_inflight_key(action: &DecisionAction, item: &DecisionItem) -> Option<DecisionActionKey> {
    match action {
        DecisionAction::CheckAc { .. } => None,
        DecisionAction::Accept { slug } => Some(DecisionActionKey::new("dec-accept", slug)),
        DecisionAction::Reject { slug } => Some(DecisionActionKey::new("dec-reject", slug)),
        DecisionAction::DeriveFix | DecisionAction::Interrupt => Some(DecisionActionKey::new(
            decision_write_stem(action),
            &item.key,
        )),
    }
}

#[must_use]
fn decision_write_stem(action: &DecisionAction) -> &'static str {
    match action {
        DecisionAction::DeriveFix => "dec-fix",
        DecisionAction::Interrupt => "dec-interrupt",
        DecisionAction::Accept { .. } => "dec-accept",
        DecisionAction::Reject { .. } => "dec-reject",
        DecisionAction::CheckAc { .. } => "dec-check-ac",
    }
}

/// 写径 inflight 多槽计数：每槽 acquire/release 配对，重复 release 幂等，
/// 全部释放清零（乱序回执不悬挂其余槽）。
#[derive(Default)]
struct DecisionInflight {
    slots: Vec<DecisionActionKey>,
}

impl DecisionInflight {
    fn acquire(&mut self, key: DecisionActionKey) {
        self.slots.push(key);
    }

    fn release(&mut self, key: &DecisionActionKey) {
        if let Some(pos) = self.slots.iter().position(|slot| slot == key) {
            self.slots.remove(pos);
        }
    }

    #[cfg(test)]
    fn contains(&self, key: &DecisionActionKey) -> bool {
        self.slots.iter().any(|slot| slot == key)
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    fn slots(&self) -> &[DecisionActionKey] {
        &self.slots
    }
}

impl DecisionWriteJob {
    fn inflight_key(&self) -> DecisionActionKey {
        match self {
            Self::Accept { slug, .. } => DecisionActionKey::new("dec-accept", slug),
            Self::Reject { slug, .. } => DecisionActionKey::new("dec-reject", slug),
            Self::DeriveFix { task_id, .. } => DecisionActionKey::new("dec-fix", task_id),
            Self::Interrupt { task_id, .. } => DecisionActionKey::new("dec-interrupt", task_id),
            Self::TransitionSpec { slug, .. } => DecisionActionKey::new("spec-transition", slug),
        }
    }

    /// 后台写径落点：只经 `DecisionWrite` 缝触碰内核，结果折成结算值。
    fn run(self, write: &dyn DecisionWrite, project_key: &str) -> DecisionWriteOutcome {
        match self {
            Self::Accept { slug, title } => match write.accept_spec(project_key, &slug) {
                Ok(()) => DecisionWriteOutcome::Done {
                    toast: format!("已验收通过 {title}"),
                    reload_specs: false,
                },
                Err(failure) => DecisionWriteOutcome::Failed {
                    action: "验收通过",
                    failure,
                },
            },
            Self::Reject { slug, note } => match write.reject_spec(project_key, &slug, &note) {
                Ok(()) => DecisionWriteOutcome::Done {
                    toast: format!("已打回 {slug}"),
                    reload_specs: false,
                },
                Err(failure) => DecisionWriteOutcome::Failed {
                    action: "打回",
                    failure,
                },
            },
            Self::DeriveFix { task_id, title } => {
                match write.derive_fix_card(project_key, &task_id, &title) {
                    Ok(local_id) => DecisionWriteOutcome::Done {
                        toast: format!("已派生修复卡 {local_id}"),
                        reload_specs: false,
                    },
                    Err(failure) => DecisionWriteOutcome::Failed {
                        action: "派生修复卡",
                        failure,
                    },
                }
            }
            Self::Interrupt { task_id, title } => {
                match write.interrupt_task(project_key, &task_id) {
                    Ok(()) => DecisionWriteOutcome::Done {
                        toast: format!("已转中断 {title}"),
                        reload_specs: false,
                    },
                    Err(failure) => DecisionWriteOutcome::Failed {
                        action: "转中断",
                        failure,
                    },
                }
            }
            Self::TransitionSpec { slug, to, note } => {
                match write.transition_spec(project_key, &slug, to, &note) {
                    Ok(()) => DecisionWriteOutcome::Done {
                        toast: format!("已流转 {slug} → {}", to.label()),
                        reload_specs: true,
                    },
                    Err(failure) => DecisionWriteOutcome::Failed {
                        action: "状态流转",
                        failure,
                    },
                }
            }
        }
    }
}

/// 区块首装载标记：区分「装载中」（骨架）与「确实为空」（空态）——ui-shape §0.5
/// 空态只在确实没数据时出场。置位随各 reload 收敛（成功或失败都算装载完成）。
#[expect(
    clippy::struct_excessive_bools,
    reason = "七个区块的首装载标记语义平铺，位打包反而不可读"
)]
#[derive(Debug, Default, Clone, Copy)]
struct BlockLoaded {
    decisions: bool,
    workers: bool,
    attempts: bool,
    timeline: bool,
    audit: bool,
    specs: bool,
    bugs: bool,
}

pub struct OverviewPage {
    /// 壳层左树实体（seed 接线）：只渲染与收窄，不自建不装配模型。
    rail: Option<WeakEntity<TreeRailState>>,
    /// 壳层实体：右栏宽度读面（Studio 持有，跨页保持）；测试装配可缺省。
    studio: Option<WeakEntity<Studio>>,
    project_key: String,
    project_name: Option<String>,
    reader: SharedReader,
    /// 直取读面统一装配缝：KPI / 工人 / 尝试 / 规格进度 / 工人详情取数，
    /// 组装根注入可替换替身构造读失败，正式装配传 KernelOverview。
    read_source: Arc<dyn OverviewReadSource>,
    /// 待裁决读缝（组合根构造，全局句柄一次登记）。
    decisions_source: Arc<dyn DecisionSource>,
    /// 待裁决写缝（组合根构造）：动作按钮的内核写径出口。
    decision_write: Option<SharedDecisionWrite>,
    /// 进行中裁决动作槽集（多槽并发）：非空时对应行动作禁用、主动作加转圈。
    decision_inflight: DecisionInflight,
    /// KPI 读面缓存；None 渲染 Skeleton。
    kpi: Option<KpiCounts>,
    /// 各读面区块失败槽：Some 渲染「读取失败，请重试」兜底态，与空态互斥。
    kpi_failure: Option<LoadFailure>,
    /// 各区块首装载标记：装载中出骨架，不落空态。
    loaded: BlockLoaded,
    /// 待裁决行缓存（api-usage §2.2 一次聚合）。
    decisions: Vec<DecisionItem>,
    decisions_failure: Option<LoadFailure>,
    first_roadmap: Option<String>,
    /// 挂载期 `project_tree` 结果缓存：首条 Roadmap 派生复用同源，不重复调用读面。
    tree: Option<Arc<forge_dispatch::studio_read::ProjectTree>>,
    /// 规格进度里程碑筛选游标（KPI 格 2 的筛选态来源）。
    spec_milestone_filter: Option<String>,
    /// 规格进度卡缓存（内核分页一页，读模型排序：未完成在前）。
    spec_cards: Vec<SpecCard>,
    spec_total: u64,
    spec_pager: PagerState,
    specs_failure: Option<LoadFailure>,
    /// 待修复 Bug 卡缓存（open 前 3 + 全量计数，经 OpenBugSource 装配缝）。
    bug_rows: Vec<BugTopRow>,
    bug_total: u64,
    bug_source: Option<Arc<dyn overview_data::OpenBugSource>>,
    bugs_failure: Option<LoadFailure>,
    /// 进行中四分段游标（默认工人）。
    active_tab: ActiveTab,
    /// 工人分段缓存（读面整集，分页在 UI 层切窗）。
    workers: Vec<WorkerCard>,
    worker_pager: PagerState,
    workers_failure: Option<LoadFailure>,
    /// 尝试分段缓存（内核 offset/limit 分页）。
    attempts: Vec<AttemptRow>,
    attempts_total: u64,
    attempt_pager: PagerState,
    attempts_failure: Option<LoadFailure>,
    /// 时间线分段缓存（三源归并，内核分页）。
    timeline_rows: Vec<TimelineRow>,
    timeline_total: u64,
    timeline_pager: PagerState,
    timeline_failure: Option<LoadFailure>,
    /// 审计分段缓存（两源，内核分页）。
    audit_rows: Vec<TimelineRow>,
    audit_total: u64,
    audit_pager: PagerState,
    audit_failure: Option<LoadFailure>,
    /// 时间线 / 审计读缝（组合根注入；缺服务按空分段收敛）。
    timeline_source: Option<Arc<dyn overview_data::TimelineSource>>,
    /// 当前选中的工人会话（右栏工人态开关）。
    selected_worker: Option<String>,
    /// 右栏默认态项目配置缓存。
    config: Option<ProjectConfig>,
    worker_detail: Option<WorkerDetailView>,
    worker_detail_failure: Option<LoadFailure>,
    /// Bug 详情读面缓存（ledger_data open_bug，同 bug 不重拉）；回执 + 待开标记供 render 开窗。
    bug_cache: BugDetailCache,
    bug_detail: Option<Arc<forge_dispatch::studio_read::GetBugResponse>>,
    bug_pending_open: bool,
    commit_open_request: Option<String>,
    commit_host: CommitDialogHost,
    /// 画布滚动句柄：KPI 格 1 / 5 的程序化锚点滚动（scroll_to_item）。
    canvas_scroll: ScrollHandle,
    inspector_scroll: ScrollHandle,
    /// 页根实际主区宽（prepaint 量得）：显示态绑定真实布局宽，跨断点一帧收敛。
    main_width: Rc<Cell<Option<f32>>>,
}

impl std::fmt::Debug for OverviewPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OverviewPage")
            .field("project_key", &self.project_key)
            .field("kpi", &self.kpi)
            .field("first_roadmap", &self.first_roadmap)
            .field("spec_milestone_filter", &self.spec_milestone_filter)
            .finish_non_exhaustive()
    }
}

impl OverviewPage {
    /// KPI 读面装配：`overview_summary` 一次调用 + 复用挂载期树结果派生首条
    /// Roadmap（api-usage §8：project_tree 每次挂载恰 1 次，不重复调用）。
    pub fn reload_overview(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = Arc::clone(&self.read_source);
        let tree = self.tree.clone();
        let project_key = self.project_key.clone();
        cx.spawn(async move |_, cx| {
            let loaded = source.kpi(&project_key);
            let first_roadmap = tree.as_deref().and_then(overview_data::first_roadmap_of);
            page.update(cx, |page, cx| {
                match loaded {
                    Ok(kpi) => {
                        page.kpi = Some(kpi);
                        page.kpi_failure = None;
                    }
                    Err(failure) => {
                        page.kpi_failure = Some(failure);
                        page.kpi = None;
                    }
                }
                page.first_roadmap = first_roadmap;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 待裁决行缓存读数（走查与状态断言用）。
    #[must_use]
    pub fn decisions(&self) -> &[DecisionItem] {
        &self.decisions
    }

    #[must_use]
    pub fn bug_detail(&self) -> Option<&forge_dispatch::studio_read::GetBugResponse> {
        self.bug_detail.as_deref()
    }

    #[must_use]
    pub fn commit_open_request(&self) -> Option<&str> {
        self.commit_open_request.as_deref()
    }

    /// 提交 pill 点击：上抛「打开提交详情」请求并开提交详情弹窗。
    pub fn request_commit_detail(
        &mut self,
        commit_hash: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_open_request = Some(commit_hash.to_owned());
        let deps = crate::studio_read::commit_read_deps(&self.project_key);
        self.commit_host.consume(commit_hash, deps, window, cx);
        cx.notify();
    }

    /// 提交详情弹窗实体（走查断言 §8 状态机）。
    #[must_use]
    pub fn commit_dialog_entity(&self) -> Option<Entity<CommitDetailDialogState>> {
        self.commit_host.state()
    }

    /// 规格进度里程碑筛选游标读数（走查与规格进度卡共用）。
    #[must_use]
    pub fn milestone_filter(&self) -> Option<&str> {
        self.spec_milestone_filter.as_deref()
    }

    /// 规格进度里程碑筛选游标写入口（规格进度卡落地后由卡头筛选器驱动）。
    pub fn set_milestone_filter(&mut self, filter: Option<String>, cx: &mut Context<Self>) {
        if self.spec_milestone_filter != filter {
            self.spec_milestone_filter = filter;
            self.spec_pager = self.spec_pager.with_page(1);
            self.reload_specs(cx);
            cx.notify();
        }
    }

    /// 规格进度卡行集读数（走查断言行数与分页）。
    #[must_use]
    pub fn spec_cards(&self) -> &[SpecCard] {
        &self.spec_cards
    }

    /// 规格进度卡总数读数（走查断言筛选与分页）。
    #[must_use]
    pub fn spec_total(&self) -> u64 {
        self.spec_total
    }

    /// 待修复 Bug 卡行集读数（走查断言前 3 条）。
    #[must_use]
    pub fn bug_rows(&self) -> &[BugTopRow] {
        &self.bug_rows
    }

    /// 待修复 Bug 全量计数读数（走查断言「全部 (N)」）。
    #[must_use]
    pub fn bug_total(&self) -> u64 {
        self.bug_total
    }

    /// 进行中当前分段读数（走查与右栏共用）。
    #[must_use]
    pub fn active_tab(&self) -> ActiveTab {
        self.active_tab
    }

    /// 当前选中工人会话读数（走查断言行点击事件）。
    #[must_use]
    pub fn selected_worker(&self) -> Option<&str> {
        self.selected_worker.as_deref()
    }

    /// 尝试分段行集读数（走查断言行数与字段）。
    #[must_use]
    pub fn attempts_state(&self) -> &[AttemptRow] {
        &self.attempts
    }

    /// 时间线分段行集读数（走查断言分页窗口）。
    #[must_use]
    pub fn timeline_state(&self) -> &[TimelineRow] {
        &self.timeline_rows
    }

    /// 时间线分段总行数读数（走查断言分页）。
    #[must_use]
    pub fn timeline_total(&self) -> u64 {
        self.timeline_total
    }

    /// 时间线分段当前页码读数（走查断言翻页）。
    #[must_use]
    pub fn timeline_page(&self) -> usize {
        self.timeline_pager.page
    }

    /// 审计分段行集读数（走查断言行集）。
    #[must_use]
    pub fn audit_state(&self) -> &[TimelineRow] {
        &self.audit_rows
    }

    /// 进行中分段装配：工人（整集）+ 尝试（当前页）+ 当前分段的时间线 / 审计页。
    pub fn reload_active(&mut self, cx: &mut Context<Self>) {
        self.reload_workers(cx);
        self.reload_attempts(cx);
        match self.active_tab {
            ActiveTab::Timeline => self.reload_timeline(cx),
            ActiveTab::Audit => self.reload_audit(cx),
            ActiveTab::Workers | ActiveTab::Attempts => {}
        }
    }

    /// 工人分段装配：`active_workers` 一次调用（api-usage §2.3），UI 层分页。
    pub fn reload_workers(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = Arc::clone(&self.read_source);
        let project_key = self.project_key.clone();
        cx.spawn(async move |_, cx| {
            let loaded = source.workers(&project_key);
            page.update(cx, |page, cx| {
                if let Some(workers) =
                    overview_data::settle_result(&mut page.workers_failure, loaded)
                {
                    page.worker_pager.total = u64::try_from(workers.len()).unwrap_or(u64::MAX);
                    page.workers = workers;
                } else {
                    page.workers.clear();
                    page.worker_pager.total = 0;
                }
                page.loaded.workers = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 尝试分段装配：`list_attempts` 一次一页（api-usage §2.5）。
    pub fn reload_attempts(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = Arc::clone(&self.read_source);
        let project_key = self.project_key.clone();
        let offset = pager_window(&self.attempt_pager).offset;
        cx.spawn(async move |_, cx| {
            let loaded = source.attempt_page(&project_key, offset);
            page.update(cx, |page, cx| {
                if let Some(loaded) =
                    overview_data::settle_result(&mut page.attempts_failure, loaded)
                {
                    page.attempts = loaded.rows;
                    page.attempts_total = loaded.total;
                    page.attempt_pager.total = loaded.total;
                } else {
                    page.attempts.clear();
                    page.attempts_total = 0;
                    page.attempt_pager.total = 0;
                }
                page.loaded.attempts = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 时间线分段装配：三源归并一页（api-usage §2.6）。
    pub fn reload_timeline(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = self.timeline_source.clone();
        let project_key = self.project_key.clone();
        let offset = pager_window(&self.timeline_pager).offset;
        cx.spawn(async move |_, cx| {
            let loaded = timeline_source_loaded(source, &project_key, offset);
            page.update(cx, |page, cx| {
                if let Some(loaded) =
                    overview_data::settle_result(&mut page.timeline_failure, loaded)
                {
                    page.timeline_rows = loaded.rows;
                    page.timeline_total = loaded.total;
                } else {
                    page.timeline_rows.clear();
                    page.timeline_total = 0;
                }
                page.loaded.timeline = true;
                page.timeline_pager.total = page.timeline_total;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 审计分段装配：两源一页（api-usage §2.6）。
    pub fn reload_audit(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = self.timeline_source.clone();
        let project_key = self.project_key.clone();
        let offset = pager_window(&self.audit_pager).offset;
        cx.spawn(async move |_, cx| {
            let loaded = audit_source_loaded(source, &project_key, offset);
            page.update(cx, |page, cx| {
                if let Some(loaded) = overview_data::settle_result(&mut page.audit_failure, loaded)
                {
                    page.audit_rows = loaded.rows;
                    page.audit_total = loaded.total;
                } else {
                    page.audit_rows.clear();
                    page.audit_total = 0;
                }
                page.loaded.audit = true;
                page.audit_pager.total = page.audit_total;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 规格进度卡装配：`spec_cards` 一次一页（api-usage §2.4，读模型排序与分页）。
    pub fn reload_specs(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = Arc::clone(&self.read_source);
        let project_key = self.project_key.clone();
        let milestone = self.spec_milestone_filter.clone();
        let offset = pager_window(&self.spec_pager).offset;
        cx.spawn(async move |_, cx| {
            let loaded = source.spec_page(&project_key, milestone.as_deref(), offset);
            page.update(cx, |page, cx| {
                if let Some(loaded) = overview_data::settle_result(&mut page.specs_failure, loaded)
                {
                    page.spec_cards = loaded.rows;
                    page.spec_total = loaded.total;
                    page.spec_pager.total = loaded.total;
                } else {
                    page.spec_cards.clear();
                    page.spec_total = 0;
                    page.spec_pager.total = 0;
                }
                page.loaded.specs = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 待修复 Bug 卡装配：`list_bugs(status=open) limit 3` 经装配缝一次调用（api-usage §2.7）。
    pub fn reload_bugs(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = self.bug_source.clone();
        let project_key = self.project_key.clone();
        cx.spawn(async move |_, cx| {
            let loaded = bug_source_loaded(source, &project_key);
            page.update(cx, |page, cx| {
                if let Some(loaded) = overview_data::settle_result(&mut page.bugs_failure, loaded) {
                    page.bug_rows = loaded.rows;
                    page.bug_total = loaded.total;
                } else {
                    page.bug_rows.clear();
                    page.bug_total = 0;
                }
                page.loaded.bugs = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 右栏默认态项目配置装配：宿主产物目录 + 注册表解析（视图函数零 Result）。
    /// 项目名经种子注入（壳项目清单投影），本装配不再新增读面调用。
    pub fn reload_config(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let project_key = self.project_key.clone();
        let project_name = self.project_name.clone().unwrap_or_default();
        cx.spawn(async move |_, cx| {
            let forge_home = crate::catalog::forge_home();
            let loaded = config::load_project_config(
                &forge_home,
                &crate::studio_read::decision_doc_root(&project_key),
                &project_key,
                &project_name,
            );
            page.update(cx, |page, cx| {
                page.config = Some(loaded);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 右栏工人态装配：`worker_detail` 读面一次（不存在会话按空结构收敛）。
    pub fn reload_worker_detail(&mut self, cx: &mut Context<Self>) {
        let Some(session_id) = self.selected_worker.clone() else {
            return;
        };
        let page = cx.entity().downgrade();
        let source = Arc::clone(&self.read_source);
        cx.spawn(async move |_, cx| {
            let loaded = source.worker_detail(&session_id);
            page.update(cx, |page, cx| {
                page.worker_detail =
                    overview_data::settle_result(&mut page.worker_detail_failure, loaded);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 右栏默认态项目配置读数（走查断言装配收敛）。
    #[must_use]
    pub fn config(&self) -> Option<&ProjectConfig> {
        self.config.as_ref()
    }

    /// 本页项目键（走查诊断文档根解析用）。
    #[must_use]
    pub fn project_key(&self) -> &str {
        &self.project_key
    }

    #[must_use]
    pub fn worker_detail_state(&self) -> Option<&WorkerDetailView> {
        self.worker_detail.as_ref()
    }

    /// 规格进度分页翻页：换游标后重装配一页。
    pub fn set_spec_page(&mut self, page_no: usize, cx: &mut Context<Self>) {
        self.spec_pager = self.spec_pager.with_page(page_no);
        self.reload_specs(cx);
    }

    /// 分段切换：换游标并按需装配该分段一页。
    pub fn set_active_tab(&mut self, tab: ActiveTab, cx: &mut Context<Self>) {
        if self.active_tab == tab {
            return;
        }
        self.active_tab = tab;
        match tab {
            ActiveTab::Workers => self.reload_workers(cx),
            ActiveTab::Attempts => self.reload_attempts(cx),
            ActiveTab::Timeline => self.reload_timeline(cx),
            ActiveTab::Audit => self.reload_audit(cx),
        }
    }

    /// 分页翻页：写游标后重装配该分段当前页（工人分段为 UI 层切窗，只通知）。
    fn set_active_page(&mut self, tab: ActiveTab, page_no: usize, cx: &mut Context<Self>) {
        match tab {
            ActiveTab::Workers => {
                self.worker_pager = self.worker_pager.with_page(page_no);
                cx.notify();
            }
            ActiveTab::Attempts => {
                self.attempt_pager = self.attempt_pager.with_page(page_no);
                self.reload_attempts(cx);
            }
            ActiveTab::Timeline => {
                self.timeline_pager = self.timeline_pager.with_page(page_no);
                self.reload_timeline(cx);
            }
            ActiveTab::Audit => {
                self.audit_pager = self.audit_pager.with_page(page_no);
                self.reload_audit(cx);
            }
        }
    }

    /// 待裁决读面装配：`pending_decisions` 一次聚合（api-usage §2.2）。
    pub fn reload_decisions(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = Arc::clone(&self.decisions_source);
        let project_key = self.project_key.clone();
        cx.spawn(async move |_, cx| {
            let loaded = overview_data::load_decisions(source.as_ref(), &project_key);
            page.update(cx, |page, cx| {
                page.decisions = overview_data::settle_result(&mut page.decisions_failure, loaded)
                    .unwrap_or_default();
                page.loaded.decisions = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 写径成功后的读模型缓存失效链：壳计数失效重读 + 待裁决行与 KPI 重读。
    fn after_decision_write(&mut self, cx: &mut Context<Self>) {
        cx.emit(ShellStatus::Pending);
        self.reload_decisions(cx);
        self.reload_overview(cx);
    }

    /// 待裁决写径后台化：pending 先置、写径进后台 Task（UI 线程零落盘、
    /// 零事务），回 UI 线程清 pending 并经 toast 回流，成功后走失效链。
    fn run_decision_write(&mut self, job: DecisionWriteJob, cx: &mut Context<Self>) {
        let Some(write) = self.decision_write.clone() else {
            return;
        };
        let key = job.inflight_key();
        self.decision_inflight.acquire(key.clone());
        cx.notify();
        let project_key = self.project_key.clone();
        cx.spawn(async move |page, cx| {
            let outcome = cx
                .background_spawn(async move { job.run(write.as_ref(), &project_key) })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                page.settle_decision_write(outcome, &key, window, cx);
            });
        })
        .detach();
    }

    /// 写径回执：pending 清（仅本动作键）、toast 回流，成功后走失效链与规格重读。
    fn settle_decision_write(
        &mut self,
        outcome: DecisionWriteOutcome,
        key: &DecisionActionKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.decision_inflight.release(key);
        match outcome {
            DecisionWriteOutcome::Done {
                toast,
                reload_specs,
            } => {
                window.push_notification(Notification::success(toast), cx);
                self.after_decision_write(cx);
                if reload_specs {
                    self.reload_specs(cx);
                }
            }
            DecisionWriteOutcome::Failed { action, failure } => {
                window.push_notification(Notification::error(failure_toast(action, &failure)), cx);
            }
        }
    }

    fn decision_row(&self, key: &str) -> Option<&DecisionItem> {
        self.decisions.iter().find(|row| row.key == key)
    }

    /// OpenBug 落地：详情装载成功置待开标记，失败不开窗（显示与行为不分叉）。
    fn open_bug_target(&mut self, bug_id: &str, cx: &mut Context<Self>) {
        match open_bug(&mut self.bug_cache, &self.reader, bug_id) {
            Ok(detail) => {
                self.bug_detail = Some(detail);
                self.bug_pending_open = true;
            }
            Err(_) => self.bug_pending_open = false,
        }
        cx.notify();
    }

    /// 同弹窗换 target：装载前序详情并通知弹窗重渲（缓存命中不重拉）。
    fn swap_bug_target(&mut self, bug_id: &str, cx: &mut Context<Self>) {
        if let Ok(detail) = open_bug(&mut self.bug_cache, &self.reader, bug_id) {
            self.bug_detail = Some(detail);
            cx.notify();
        }
    }

    /// Bug 详情读缝：OpenBug 事件 → 本 spec G2 弹窗（跳缝口径与台账 ledger_dialog_links 一致）。
    fn bug_dialog_links(
        row: &forge_project::BugRow,
        page: &WeakEntity<OverviewPage>,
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
                    let _ = page.update(cx, |_, cx: &mut Context<OverviewPage>| {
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

    /// 事件统一分派：跨页目标上抛 NavEvent，页内目标就地消化。
    pub fn handle_event(
        &mut self,
        event: &OverviewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(target) = event_nav_target(event) {
            cx.emit(NavEvent {
                target,
                selection: None,
            });
            return;
        }
        match event {
            OverviewEvent::ScrollTo(block) => {
                let index = block_index(decisions_shown(self.kpi.as_ref()), *block);
                self.canvas_scroll.scroll_to_item(index);
                cx.notify();
            }
            OverviewEvent::OpenDocSequence { key, title, paths } => {
                self.open_decision_docs(key, title, paths, window, cx);
            }
            OverviewEvent::OpenTransitionDialog { slug } => {
                self.open_reject_dialog(slug, window, cx);
            }
            OverviewEvent::AcceptDecision { key, slug } => {
                let title = self
                    .decision_row(key)
                    .map_or_else(|| slug.clone(), |row| row.title.clone());
                self.run_decision_write(
                    DecisionWriteJob::Accept {
                        slug: slug.clone(),
                        title,
                    },
                    cx,
                );
            }
            OverviewEvent::DeriveFix { key } => {
                let Some(row) = self.decision_row(key) else {
                    return;
                };
                let (title, task_id) = (row.title.clone(), row.key.clone());
                self.run_decision_write(DecisionWriteJob::DeriveFix { task_id, title }, cx);
            }
            OverviewEvent::InterruptDecision { key } => {
                let Some(row) = self.decision_row(key) else {
                    return;
                };
                let (title, task_id) = (row.title.clone(), row.key.clone());
                self.run_decision_write(DecisionWriteJob::Interrupt { task_id, title }, cx);
            }
            // 各区块卡落地前的预留宿主：事件词汇先行定全，宿主卡逐张接线。
            OverviewEvent::SelectWorker { session_id } => {
                self.selected_worker = Some(session_id.clone());
                self.worker_detail = None;
                self.reload_worker_detail(cx);
                cx.notify();
            }
            OverviewEvent::OpenBug { bug_id } => self.open_bug_target(bug_id, cx),
            OverviewEvent::CloseWorker => {
                self.selected_worker = None;
                self.worker_detail = None;
                cx.notify();
            }
            OverviewEvent::OpenHostItem { item } => {
                self.open_host_item_dialog(item, window, cx);
            }
            OverviewEvent::TransitionRequested { .. }
            | OverviewEvent::OpenSpec { .. }
            | OverviewEvent::OpenRoadmap { .. }
            | OverviewEvent::OpenLedger => {}
        }
    }

    /// 参考文件 chip → 文档序列弹窗：序列 = 该裁决项全部参考文件，
    /// 元信息「裁决项 {key} · 标题」（原型 openDocSequenceDialog owner 元信息）。
    /// 文档根按本页项目键解析（裁决项 key 是任务键，不能当项目键查项目行）。
    fn open_decision_docs(
        &self,
        key: &str,
        title: &str,
        paths: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let root = crate::studio_read::decision_doc_root(&self.project_key);
        let related = SharedString::from(format!("裁决项 {key} · {title}"));
        let files: Vec<DocFile> = paths
            .iter()
            .map(|rel| doc_file_of(&root, rel, &related))
            .collect();
        let state = DocSequenceState::new(files, |_, _, _| (), cx);
        window.open_dialog(cx, move |_, window, cx| {
            doc_sequence_dialog(&state, window, cx)
        });
    }

    /// 宿主条目 → 详情弹窗（ui-usage §1.3：wide 800 两列元信息 + pill「宿主 · 类别」
    /// +「说明」markdown 正文，无 footer）。
    fn open_host_item_dialog(&self, item_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(config) = self.config.as_ref() else {
            return;
        };
        let Some(item) = config.find_item(item_id) else {
            return;
        };
        let markdown = if item.detail.is_empty() {
            "暂无说明"
        } else {
            &item.detail
        };
        let data = DetailDialogData {
            headline: None,
            status: None,
            copy_value: None,
            sections: Vec::new(),
            title: item.dialog_title().into(),
            badge: Some(format!("{} · {}", item.host, item.kind.category()).into()),
            desc: Some("说明".into()),
            kind: DetailDialogKind::Wide,
            rows: vec![
                DetailRow::text("名称", item.name.clone()),
                DetailRow::text("类型", item.kind.category()),
                DetailRow::text("文件", item.file.clone()),
            ],
            markdown: Some(cx.new(|cx| TextViewState::markdown(markdown, cx))),
            action: None,
        };
        window.open_dialog(cx, move |_, window, cx| detail_dialog(&data, window, cx));
    }

    /// 打回 → 状态流转弹窗（awaiting_acceptance → in_progress，须填说明边）；
    /// 确认即关窗，写径进后台 Task（transition_write_guard 同口径）。
    fn open_reject_dialog(&self, slug: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.decision_write.is_none() {
            return;
        }
        let slug = slug.to_owned();
        let page = cx.entity().downgrade();
        let data = TransitionDialogData {
            title: format!("状态流转 · spec {slug}").into(),
            status_variant: PillVariant::Amber,
            status_label: "待验收".into(),
            checks: vec![TransitionCheck {
                label: "规格在待裁决清单（待验收行）".into(),
                passed: true,
            }],
            docs: Vec::new(),
            edges: vec![TransitionEdge {
                id: "reject-in-progress".into(),
                from_label: "待验收".into(),
                from_variant: PillVariant::Amber,
                to_label: "进行中".into(),
                to_variant: PillVariant::Gray,
                verdict: TransitionEdgeVerdict::NoteRequired,
                description: "打回实现：存在未达标项，须填说明。".into(),
                blocked_reason: None,
            }],
            on_confirm: Some(Rc::new(move |_, note, window, cx| {
                window.close_dialog(cx);
                let job = DecisionWriteJob::Reject {
                    slug: slug.clone(),
                    note: note.to_owned(),
                };
                let _ = page.update_in(cx, |page, _, cx| {
                    page.run_decision_write(job, cx);
                });
            })),
            on_docs: None,
        };
        let state = TransitionDialogState::new(data, window, cx);
        window.open_dialog(cx, move |_, window, cx| {
            transition_dialog(&state, window, cx)
        });
    }

    /// 规格状态 pill → 流转弹窗：边表取内核 `SPEC_MACHINE`（显示 = 实际可切换边），
    /// 确认即关窗，写径进后台 Task；成功后 toast 回流并重读规格进度与 KPI。
    fn open_spec_transition_dialog(
        &self,
        slug: &str,
        status: SpecStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.decision_write.is_none() {
            return;
        }
        let slug = slug.to_owned();
        let page = cx.entity().downgrade();
        let edges: Vec<TransitionEdge> = SPEC_MACHINE
            .available_transitions(status)
            .into_iter()
            .map(|(to, meta)| TransitionEdge {
                id: SharedString::from(format!("spec-transition-{}", spec_status_key(to))),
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
        let data = TransitionDialogData {
            title: format!("状态流转 · spec {slug}").into(),
            status_variant: spec_status_variant(status),
            status_label: status.label().into(),
            checks: Vec::new(),
            docs: Vec::new(),
            edges,
            on_confirm: Some(Rc::new(move |edge, note, window, cx| {
                let Some(to) = edge
                    .id
                    .strip_prefix("spec-transition-")
                    .and_then(spec_status_of)
                else {
                    return;
                };
                window.close_dialog(cx);
                let job = DecisionWriteJob::TransitionSpec {
                    slug: slug.clone(),
                    to,
                    note: note.to_owned(),
                };
                let _ = page.update_in(cx, |page, _, cx| {
                    page.run_decision_write(job, cx);
                });
            })),
            on_docs: None,
        };
        let state = TransitionDialogState::new(data, window, cx);
        window.open_dialog(cx, move |_, window, cx| {
            transition_dialog(&state, window, cx)
        });
    }

    fn kpi_cells(&self, page: &WeakEntity<Self>) -> Vec<KpiCell> {
        let Some(kpi) = self.kpi.as_ref() else {
            return Vec::new();
        };
        let dispatch = {
            move |event: OverviewEvent| -> KpiClick {
                let page = page.clone();
                Rc::new(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    page.update(cx, |page, cx| page.handle_event(&event, window, cx))
                        .ok();
                })
            }
        };
        let clear_filter: KpiClick = {
            let page = page.clone();
            Rc::new(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                page.update(cx, |page, cx| page.set_milestone_filter(None, cx))
                    .ok();
            })
        };
        let tone_unhealthy = |count: u64| {
            if count > 0 {
                KpiTone::Amber
            } else {
                KpiTone::Green
            }
        };
        vec![
            KpiCell {
                id: "kpi-decisions",
                label: "待裁决",
                value: kpi.pending_decisions.to_string().into(),
                tone: tone_unhealthy(kpi.pending_decisions),
                active: false,
                tooltip: "点击定位到下方「待裁决」区",
                on_click: Some(dispatch(OverviewEvent::ScrollTo(OverviewBlock::Decisions))),
            },
            KpiCell {
                id: "kpi-specs",
                label: "待验收规格",
                value: kpi.awaiting_acceptance_specs.to_string().into(),
                tone: tone_unhealthy(kpi.awaiting_acceptance_specs),
                active: self.spec_milestone_filter.is_some(),
                tooltip: "点击查看全部规格进度",
                on_click: Some(Rc::clone(&clear_filter)),
            },
            KpiCell {
                id: "kpi-acs",
                label: "AC 达标",
                value: format!("{}/{}", kpi.ac_met, kpi.ac_total).into(),
                tone: KpiTone::Green,
                active: false,
                tooltip: "点击打开 Roadmap 透视，逐条查看 AC",
                on_click: self
                    .first_roadmap
                    .clone()
                    .map(|slug| dispatch(OverviewEvent::OpenRoadmap { slug })),
            },
            KpiCell {
                id: "kpi-bugs",
                label: "未闭环 Bug",
                value: kpi.open_bugs.to_string().into(),
                tone: if kpi.open_bugs > 0 {
                    KpiTone::Red
                } else {
                    KpiTone::Green
                },
                active: false,
                tooltip: "点击打开 Bug 台账",
                on_click: Some(dispatch(OverviewEvent::OpenLedger)),
            },
            KpiCell {
                id: "kpi-active",
                label: "正在执行的任务",
                value: format!("{}/{}", kpi.running_workers, kpi.max_slots).into(),
                tone: KpiTone::Green,
                active: false,
                tooltip: "点击定位到下方「进行中」区",
                on_click: Some(dispatch(OverviewEvent::ScrollTo(OverviewBlock::Active))),
            },
        ]
    }
}

/// 读缝缺席的失败收敛（与 studio_read.rs 组装根 service-missing 同码）：读面
/// 装配缝缺席按读失败上抛，不折成空数据。
fn service_missing_failure() -> LoadFailure {
    LoadFailure {
        code: "ERR_STUDIO_SERVICE_UNAVAILABLE",
        detail: "内核服务句柄未就绪（FORGE_HOME 打开失败）".to_owned(),
    }
}

fn timeline_source_loaded(
    source: Option<Arc<dyn overview_data::TimelineSource>>,
    project_key: &str,
    offset: u64,
) -> Result<forge_dispatch::timeline::TimelinePage, LoadFailure> {
    let Some(source) = source else {
        return Err(service_missing_failure());
    };
    overview_data::load_timeline(
        source.as_ref(),
        project_key,
        &TimelineFilter::all(),
        offset,
        ACTIVE_PAGE_SIZE,
    )
}

fn audit_source_loaded(
    source: Option<Arc<dyn overview_data::TimelineSource>>,
    project_key: &str,
    offset: u64,
) -> Result<forge_dispatch::timeline::TimelinePage, LoadFailure> {
    let Some(source) = source else {
        return Err(service_missing_failure());
    };
    overview_data::load_audit(source.as_ref(), project_key, offset, ACTIVE_PAGE_SIZE)
}

fn bug_source_loaded(
    source: Option<Arc<dyn overview_data::OpenBugSource>>,
    project_key: &str,
) -> Result<overview_data::BugTopPage, LoadFailure> {
    let Some(source) = source else {
        return Err(service_missing_failure());
    };
    overview_data::load_bug_top(source.as_ref(), project_key)
}

/// 读面失败态的区块词表：兜底行 id 与重试出口按 face 键派生。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FailureFace {
    Kpi,
    Decisions,
    Workers,
    Attempts,
    Timeline,
    Audit,
    Specs,
    Bugs,
    WorkerDetail,
}

impl FailureFace {
    const fn key(self) -> &'static str {
        match self {
            Self::Kpi => "kpi",
            Self::Decisions => "decisions",
            Self::Workers => "workers",
            Self::Attempts => "attempts",
            Self::Timeline => "timeline",
            Self::Audit => "audit",
            Self::Specs => "specs",
            Self::Bugs => "bugs",
            Self::WorkerDetail => "worker-detail",
        }
    }

    fn clear(self, page: &mut OverviewPage) {
        let slot = match self {
            Self::Kpi => &mut page.kpi_failure,
            Self::Decisions => &mut page.decisions_failure,
            Self::Workers => &mut page.workers_failure,
            Self::Attempts => &mut page.attempts_failure,
            Self::Timeline => &mut page.timeline_failure,
            Self::Audit => &mut page.audit_failure,
            Self::Specs => &mut page.specs_failure,
            Self::Bugs => &mut page.bugs_failure,
            Self::WorkerDetail => &mut page.worker_detail_failure,
        };
        *slot = None;
    }

    fn reload(self, page: &mut OverviewPage, cx: &mut Context<OverviewPage>) {
        match self {
            Self::Kpi => page.reload_overview(cx),
            Self::Decisions => page.reload_decisions(cx),
            Self::Workers => page.reload_workers(cx),
            Self::Attempts => page.reload_attempts(cx),
            Self::Timeline => page.reload_timeline(cx),
            Self::Audit => page.reload_audit(cx),
            Self::Specs => page.reload_specs(cx),
            Self::Bugs => page.reload_bugs(cx),
            Self::WorkerDetail => page.reload_worker_detail(cx),
        }
    }
}

/// 读失败兜底行（共用 failure_bar）：`读取失败：{原因短语}——[重试]`，与空态
/// （无红点无动作）区分；id 前缀 ov-failure-{face} / ov-retry-{face}。
fn failure_row(
    cx: &App,
    face: FailureFace,
    failure: &LoadFailure,
    page: &WeakEntity<OverviewPage>,
) -> AnyElement {
    let retry_page = page.clone();
    let face_key = face.key();
    widgets::failure_bar(
        cx,
        &format!("ov-failure-{face_key}"),
        failure.code,
        widgets::next_step_button(SharedString::from(format!("ov-retry-{face_key}")), "重试")
            .on_click(move |_, _, cx| {
                retry_page
                    .update(cx, |page, cx| {
                        face.clear(page);
                        face.reload(page, cx);
                    })
                    .ok();
            })
            .into_any_element(),
    )
    .into_any_element()
}

/// 卡容器（原型 `.card`）：白底、边线、radius-lg。核销结论：gpui-kit GroupBox 的
/// 标题在框外，原型卡头在卡内带底色与下边线——无同语义组件，自研（L4 区块卡共用）。
fn card(
    cx: &App,
    id: &'static str,
    head: AnyElement,
    amber: bool,
    body: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    let theme = cx.theme();
    let border = if amber {
        soft_amber().border
    } else {
        theme.border
    };
    let head_bg = if amber {
        soft_amber().bg
    } else {
        head_surface()
    };
    v_flex()
        .id(id)
        .test_support()
        .w_full()
        .flex_shrink_0()
        .bg(theme.popover)
        .border_1()
        .border_color(border)
        .rounded(theme.radius_lg)
        .overflow_hidden()
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .py(px(8.))
                .px(px(14.))
                .bg(head_bg)
                .border_b_1()
                .border_color(border)
                .child(head),
        )
        .children(body)
        .into_any_element()
}

fn card_title(text: &str) -> AnyElement {
    div()
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.to_string())
        .into_any_element()
}

fn amber_dot_head(count: u64) -> AnyElement {
    h_flex()
        .items_center()
        .gap(px(7.))
        .child(
            div()
                .w(px(6.))
                .h(px(6.))
                .rounded_full()
                .bg(dot_color(DOT_AMBER)),
        )
        .child(card_title(&format!("待裁决 ({count})")))
        .into_any_element()
}

/// 待裁决卡体（ui-usage §1.2 ②）：行 = 阶段 pill + 标题 + 参考文件 chip + 动作组。
/// 内核读面无描述字段（studio-read-faces api-usage §2.2 六字段），描述行待读面补字段后接。
fn decisions_card(
    cx: &App,
    page: &WeakEntity<OverviewPage>,
    items: &[DecisionItem],
    failure: Option<&LoadFailure>,
    loaded: BlockLoaded,
    inflight: &[DecisionActionKey],
) -> AnyElement {
    let count = u64::try_from(items.len()).unwrap_or(u64::MAX);
    let rows: Vec<AnyElement> = match failure {
        Some(failure) => vec![failure_row(cx, FailureFace::Decisions, failure, page)],
        None if !loaded.decisions => vec![widgets::loading_skeleton("ov-dec-skeleton", 3)],
        None => items
            .iter()
            .enumerate()
            .map(|(ix, item)| decision_row(cx, page, item, ix + 1 == items.len(), inflight))
            .collect(),
    };
    card(cx, "ov-dec-card", amber_dot_head(count), true, rows)
}

fn decision_row(
    cx: &App,
    page: &WeakEntity<OverviewPage>,
    item: &DecisionItem,
    last: bool,
    inflight: &[DecisionActionKey],
) -> AnyElement {
    let theme = cx.theme();
    let weak = page.clone();
    let row_id = SharedString::from(format!("ov-dec-row-{}", item.key));
    let title = SharedString::from(item.title.clone());
    let key = item.key.clone();
    let refs = item.refs.clone();
    let title_text = item.title.clone();
    let plan = action_plan(item);
    // 进行中行：动作组全禁用防重复提交，主动作另加转圈。
    let row_inflight = plan
        .iter()
        .filter_map(|action| action_inflight_key(action, item))
        .any(|candidate| inflight.contains(&candidate));
    h_flex()
        .id(ElementId::Name(row_id))
        .test_support()
        .w_full()
        .items_start()
        .justify_between()
        .gap(px(12.))
        .py(px(9.))
        .px(px(14.))
        .when(!last, |row| row.border_b_1().border_color(theme.border))
        .child(
            v_flex()
                .min_w_0()
                .flex_1()
                .gap(px(3.))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(7.))
                        .child(pill(cx, PillVariant::Amber, phase_label(&item.phase)))
                        .child(
                            div()
                                .min_w_0()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .gap(px(5.))
                        .children(refs.iter().enumerate().map(|(ix, path)| {
                            let weak = weak.clone();
                            let key = key.clone();
                            let title = title_text.clone();
                            let paths = refs.clone();
                            let chip_id = SharedString::from(format!("dec-ref-{key}-{ix}"));
                            Button::new(chip_id)
                                .xsmall()
                                .ghost()
                                .child(
                                    Tag::secondary()
                                        .outline()
                                        .rounded(px(5.))
                                        .child(SharedString::from(format!("⌁ {path}"))),
                                )
                                .on_click(move |_, window, cx: &mut App| {
                                    weak.update(cx, |page, cx| {
                                        page.handle_event(
                                            &OverviewEvent::OpenDocSequence {
                                                key: key.clone(),
                                                title: title.clone(),
                                                paths: paths.clone(),
                                            },
                                            window,
                                            cx,
                                        );
                                    })
                                    .ok();
                                })
                        })),
                ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(6.))
                .children(plan.iter().map(|action| {
                    decision_action_button(page, item, action, inflight, row_inflight)
                })),
        )
        .into_any_element()
}

fn decision_action_button(
    page: &WeakEntity<OverviewPage>,
    item: &DecisionItem,
    action: &DecisionAction,
    inflight: &[DecisionActionKey],
    row_inflight: bool,
) -> AnyElement {
    let (stem, label) = match action {
        DecisionAction::CheckAc { .. } => ("dec-check-ac", "核对 AC"),
        DecisionAction::Accept { .. } => ("dec-accept", "✓ 验收通过"),
        DecisionAction::Reject { .. } => ("dec-reject", "打回"),
        DecisionAction::DeriveFix => ("dec-fix", "批准派生修复卡"),
        DecisionAction::Interrupt => ("dec-interrupt", "转中断"),
    };
    let event = match action {
        DecisionAction::CheckAc { slug } => OverviewEvent::OpenSpec {
            slug: slug.clone(),
            view: SpecView::Evidence,
        },
        DecisionAction::Accept { slug } => OverviewEvent::AcceptDecision {
            key: item.key.clone(),
            slug: slug.clone(),
        },
        DecisionAction::Reject { slug } => {
            OverviewEvent::OpenTransitionDialog { slug: slug.clone() }
        }
        DecisionAction::DeriveFix => OverviewEvent::DeriveFix {
            key: item.key.clone(),
        },
        DecisionAction::Interrupt => OverviewEvent::InterruptDecision {
            key: item.key.clone(),
        },
    };
    let button_id = SharedString::from(format!("{stem}-{}", item.key));
    let page = page.clone();
    let busy = action_inflight_key(action, item).is_some_and(|key| inflight.contains(&key));
    let label: SharedString = if busy {
        format!("⟳ {label}").into()
    } else {
        label.into()
    };
    let mut button = Button::new(button_id).compact();
    match action {
        DecisionAction::Accept { .. } => button = button.success(),
        DecisionAction::Reject { .. } => button = button.danger(),
        DecisionAction::DeriveFix => button = button.warning(),
        _ => button = button.outline(),
    }
    button
        .label(label)
        .disabled(row_inflight)
        .on_click(move |_, window, cx: &mut App| {
            page.update(cx, |page, cx| page.handle_event(&event, window, cx))
                .ok();
        })
        .into_any_element()
}

/// 进行中卡（ui-usage §1.2 ③）：卡头「进行中」+ 右侧四分段；正文 ListCap + Pager。
/// 分段标签带动态计数（n / 槽位、尝试 n），故直接组 gpui-kit TabBar 而不走
/// `widgets::segmented`（其入参只收静态文案）。
fn active_card(cx: &App, page: &WeakEntity<OverviewPage>, state: &OverviewPage) -> AnyElement {
    let head = h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(card_title("进行中"))
        .child(active_segmented(cx, page, state));
    let body = match state.active_tab {
        ActiveTab::Workers => worker_rows(cx, page, state),
        ActiveTab::Attempts => attempts_rows(cx, page, state),
        ActiveTab::Timeline => timeline_rows(cx, page, state),
        ActiveTab::Audit => audit_rows(cx, page, state),
    };
    let pager_state = match state.active_tab {
        ActiveTab::Workers => state.worker_pager,
        ActiveTab::Attempts => state.attempt_pager,
        ActiveTab::Timeline => state.timeline_pager,
        ActiveTab::Audit => state.audit_pager,
    };
    card(
        cx,
        "ov-active-card",
        head.into_any_element(),
        false,
        [list_cap("ov-active-list", body)]
            .into_iter()
            .chain(pager_bar(cx, "ov-active", &pager_state, {
                let page = page.clone();
                let tab = state.active_tab;
                move |page_no: &usize, _, cx| {
                    page.update(cx, |page, cx| page.set_active_page(tab, *page_no, cx))
                        .ok();
                }
            })),
    )
}

fn active_segmented(
    _cx: &App,
    page: &WeakEntity<OverviewPage>,
    state: &OverviewPage,
) -> AnyElement {
    let slots = state
        .kpi
        .as_ref()
        .map_or(WORKER_SLOT_CAPACITY, |kpi| kpi.max_slots);
    let labels = [
        format!("任务 ({}/{slots})", state.workers.len()),
        format!("尝试 ({})", state.attempts_total),
        "时间线".to_owned(),
        "审计".to_owned(),
    ];
    let selected = state.active_tab.index();
    let page = page.clone();
    TabBar::new("ov-active-seg")
        .segmented()
        .small()
        .children(labels.into_iter().enumerate().map(|(ix, label)| {
            Tab::new()
                .label(SharedString::from(label))
                .selected(ix == selected)
        }))
        .on_click(move |index, _, cx| {
            page.update(cx, |page, cx| {
                page.set_active_tab(ActiveTab::from_index(*index), cx);
            })
            .ok();
        })
        .into_any_element()
}

/// 行右侧状态 pill 词色（运行绿、待派发琥珀、失败红、其余灰）。
#[must_use]
pub(crate) fn active_status_variant(status: &str) -> PillVariant {
    match status {
        "running" => PillVariant::Green,
        "dispatching" => PillVariant::Amber,
        "failed" => PillVariant::Red,
        _ => PillVariant::Gray,
    }
}

/// 规格状态机状态键（流转弹窗边的回读编码，与读模型 status 串同词表）。
#[must_use]
fn spec_status_key(status: SpecStatus) -> &'static str {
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

#[must_use]
fn spec_status_of(status: &str) -> Option<SpecStatus> {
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

/// 规格 pill 词色（待评审 / 待验收琥珀、已批准 / 实现中主色、完成绿、其余灰）。
#[must_use]
fn spec_status_variant(status: SpecStatus) -> PillVariant {
    match status {
        SpecStatus::AwaitingApproval | SpecStatus::AwaitingAcceptance => PillVariant::Amber,
        SpecStatus::Approved | SpecStatus::InProgress => PillVariant::Accent,
        SpecStatus::Completed => PillVariant::Green,
        _ => PillVariant::Gray,
    }
}

/// Bug 状态 pill 词色（open 红、unresolved 琥珀、fixed 绿、closed 灰）。
#[must_use]
fn bug_status_variant(status: &str) -> PillVariant {
    match status {
        "open" => PillVariant::Red,
        "unresolved" => PillVariant::Amber,
        "fixed" => PillVariant::Green,
        _ => PillVariant::Gray,
    }
}

fn mono_text(cx: &App, text: impl Into<SharedString>) -> AnyElement {
    div()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
        .into_any_element()
}

/// 密行（原型 `.dense-row`）：网格 1fr auto auto，下边线，hover 浅底，可点发事件。
/// `body_click` = 点击区收在左侧内容列（右缀 pill 自带点击时用，避免行导航与
/// pill 点击在嵌套命中下竞争——gpui 内外层命中不保证内层先序）。
#[expect(
    clippy::too_many_arguments,
    reason = "四类行共用的密行装配：键 / 主行 / 元行 / 右缀 / 点击语义一次给全"
)]
fn dense_row(
    cx: &App,
    id: String,
    strong: impl IntoIterator<Item = AnyElement>,
    meta: AnyElement,
    trailing: AnyElement,
    event: Option<&OverviewEvent>,
    body_click: bool,
    page: &WeakEntity<OverviewPage>,
    last: bool,
) -> AnyElement {
    let theme = cx.theme();
    let make_click = |event: &OverviewEvent| {
        let page = page.clone();
        let event = event.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            page.update(cx, |page, cx| page.handle_event(&event, window, cx))
                .ok();
        }
    };
    let body = {
        let base = v_flex()
            .min_w_0()
            .flex_1()
            .gap(px(3.))
            .child(
                h_flex()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.))
                    .children(strong),
            )
            .child(meta);
        if let (true, Some(on_click)) = (body_click, event.map(make_click)) {
            base.id(ElementId::Name(SharedString::from(format!("{id}-body"))))
                .test_support()
                .hover(|style| style.bg(head_surface()))
                .on_click(on_click)
                .into_any_element()
        } else {
            base.into_any_element()
        }
    };
    let mut row = h_flex()
        .id(ElementId::Name(SharedString::from(id)))
        .test_support()
        .w_full()
        .items_start()
        .justify_between()
        .gap(px(12.))
        .py(px(9.))
        .px(px(14.))
        .hover(|style| style.bg(head_surface()))
        .when(!last, |row| row.border_b_1().border_color(theme.border))
        .child(body)
        .child(h_flex().flex_shrink_0().items_center().child(trailing));
    if let Some(on_click) = event.map(make_click).filter(|_| !body_click) {
        row = row.on_click(on_click);
    }
    row.into_any_element()
}

fn strong_text(text: impl Into<SharedString>) -> AnyElement {
    div()
        .min_w_0()
        .text_ellipsis()
        .whitespace_nowrap()
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
        .into_any_element()
}

fn meta_line(cx: &App, text: impl Into<SharedString>) -> AnyElement {
    let text = text.into();
    div()
        .min_w_0()
        .text_ellipsis()
        .whitespace_nowrap()
        .text_size(px(11.5))
        .text_color(cx.theme().muted_foreground)
        .test_text(text.clone())
        .child(text)
        .into_any_element()
}

fn trailing_pill(cx: &App, status: &str) -> AnyElement {
    let label = crate::common::labels::run_status_label(status);
    pill(cx, label.variant, label.label)
}

fn trailing_time(cx: &App, at: &str) -> AnyElement {
    div()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(11.5))
        .text_color(cx.theme().muted_foreground)
        .child(crate::common::labels::time_label(at))
        .into_any_element()
}

/// 工人行：任务标识(等宽) + 标题 / 专家 · 会话号 · 开始时间 / 状态 pill；点击发 SelectWorker。
fn worker_rows(cx: &App, page: &WeakEntity<OverviewPage>, state: &OverviewPage) -> Vec<AnyElement> {
    if let Some(failure) = state.workers_failure.as_ref() {
        return vec![failure_row(cx, FailureFace::Workers, failure, page)];
    }
    if !state.loaded.workers {
        return vec![widgets::loading_skeleton("ov-workers-skeleton", 3)];
    }
    if state.workers.is_empty() {
        // 空态（ui-usage 空态表「进行中」）：现状句 + 去路线图挑一个规格；
        // 项目还没有路线图时无去向，只写现状句。
        let action = state.first_roadmap.clone().map(|slug| {
            let page = page.clone();
            widgets::next_step_button("ov-active-to-roadmap", "去路线图挑一个规格")
                .on_click(move |_, window, cx: &mut App| {
                    page.update(cx, |page, cx| {
                        page.handle_event(
                            &OverviewEvent::OpenRoadmap { slug: slug.clone() },
                            window,
                            cx,
                        );
                    })
                    .ok();
                })
                .into_any_element()
        });
        return vec![widgets::empty_next(
            cx,
            "ov-active-idle",
            "没有进行中的工作",
            action,
        )];
    }
    let window = pager_window(&state.worker_pager);
    let start = usize::try_from(window.offset).unwrap_or(usize::MAX);
    let size = state.worker_pager.size;
    state
        .workers
        .iter()
        .skip(start)
        .take(size)
        .enumerate()
        .map(|(ix, worker)| {
            let event = OverviewEvent::SelectWorker {
                session_id: worker.session_id.clone(),
            };
            dense_row(
                cx,
                format!("ov-worker-row-{}", worker.session_id),
                [
                    mono_text(cx, worker.task_id.clone()),
                    strong_text(worker.task_title.clone()),
                ],
                meta_parts(
                    cx,
                    [
                        worker.expert.clone(),
                        worker.session_id.clone(),
                        crate::common::labels::time_label(&worker.started_at),
                    ],
                ),
                trailing_pill(cx, &worker.status),
                Some(&event),
                false,
                page,
                start + ix + 1 == state.workers.len(),
            )
        })
        .collect()
}

/// 尝试行：att-id(等宽) + 任务 / 专家 · 时间 · 结果 / 状态 pill；有工人（按任务号对上
/// 工人分段会话）才可点发 SelectWorker——尝试读面不投影会话号，不猜。
fn attempts_rows(
    cx: &App,
    page: &WeakEntity<OverviewPage>,
    state: &OverviewPage,
) -> Vec<AnyElement> {
    if let Some(failure) = state.attempts_failure.as_ref() {
        return vec![failure_row(cx, FailureFace::Attempts, failure, page)];
    }
    if !state.loaded.attempts {
        return vec![widgets::loading_skeleton("ov-attempts-skeleton", 3)];
    }
    state
        .attempts
        .iter()
        .enumerate()
        .map(|(ix, attempt)| {
            let event = state
                .workers
                .iter()
                .find(|worker| worker.task_id == attempt.task_id)
                .map(|worker| OverviewEvent::SelectWorker {
                    session_id: worker.session_id.clone(),
                });
            let task = mono_text(cx, attempt.task_id.clone());
            dense_row(
                cx,
                format!("ov-attempt-row-{}", attempt.attempt_id),
                [mono_text(cx, attempt.attempt_id.clone()), task],
                meta_parts(
                    cx,
                    [
                        attempt.expert.clone(),
                        crate::common::labels::time_label(&attempt.created_at),
                        attempt.result.clone(),
                    ],
                ),
                trailing_pill(cx, &attempt.status),
                event.as_ref(),
                false,
                page,
                ix + 1 == state.attempts.len(),
            )
        })
        .collect()
}

/// 时间线行：事件文案 / stream=…(等宽) / 右侧时间等宽。
fn timeline_rows(
    cx: &App,
    page: &WeakEntity<OverviewPage>,
    state: &OverviewPage,
) -> Vec<AnyElement> {
    if let Some(failure) = state.timeline_failure.as_ref() {
        return vec![failure_row(cx, FailureFace::Timeline, failure, page)];
    }
    if !state.loaded.timeline {
        return vec![widgets::loading_skeleton("ov-timeline-skeleton", 3)];
    }
    state
        .timeline_rows
        .iter()
        .enumerate()
        .map(|(ix, row)| {
            dense_row(
                cx,
                format!("ov-timeline-row-{}", row.id),
                [strong_text(crate::common::labels::event_label(&row.title))],
                mono_text(cx, format!("stream={}", row.stream_label)),
                trailing_time(cx, &row.created_at),
                None,
                false,
                page,
                ix + 1 == state.timeline_rows.len(),
            )
        })
        .collect()
}

/// 审计行：动作(等宽) + 操作者（dispatch 事件行无 actor，显示 `-`）/ 对象 · 来源流 / 右侧时间。
/// 操作者元素的 id 编码显示文本（`ov-audit-actor-{行键}-{文本}`），走查按此断言第二列。
fn audit_rows(cx: &App, page: &WeakEntity<OverviewPage>, state: &OverviewPage) -> Vec<AnyElement> {
    if let Some(failure) = state.audit_failure.as_ref() {
        return vec![failure_row(cx, FailureFace::Audit, failure, page)];
    }
    if !state.loaded.audit {
        return vec![widgets::loading_skeleton("ov-audit-skeleton", 3)];
    }
    state
        .audit_rows
        .iter()
        .enumerate()
        .map(|(ix, row)| {
            dense_row(
                cx,
                format!("ov-audit-row-{}", row.id),
                [
                    mono_text(cx, crate::common::labels::event_label(&row.kind)),
                    audit_actor(cx, &row.id, row.actor.as_deref()),
                ],
                meta_parts(cx, [row.title.clone(), row.stream_label.clone()]),
                trailing_time(cx, &row.created_at),
                None,
                false,
                page,
                ix + 1 == state.audit_rows.len(),
            )
        })
        .collect()
}

/// 审计第二列：操作者显示词（词表映射，无操作者显示「未知」）。
fn audit_actor(cx: &App, row_id: &str, actor: Option<&str>) -> AnyElement {
    let text = crate::common::labels::actor_label(actor);
    div()
        .id(ElementId::Name(SharedString::from(format!(
            "ov-audit-actor-{row_id}-{text}"
        ))))
        .test_support()
        .min_w_0()
        .text_ellipsis()
        .whitespace_nowrap()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
        .into_any_element()
}

/// 规格进度卡（ui-usage §1.2 ④）：卡头「规格进度」(筛选时 · 里程碑名) + 「N 份」；
/// 行 = slug + 标题 / 出身 · 任务 · 欠账 / 迷你进度条 + AC + 状态 pill（可点弹流转）。
fn spec_card(cx: &App, page: &WeakEntity<OverviewPage>, state: &OverviewPage) -> AnyElement {
    let milestone_name = state
        .spec_cards
        .first()
        .and_then(|card| card.milestone_title.clone())
        .or_else(|| state.spec_milestone_filter.clone());
    let mut head = h_flex()
        .w_full()
        .items_center()
        .gap(px(8.))
        .child(card_title("规格进度"));
    if let Some(name) = milestone_name {
        head = head.child(
            div()
                .id("ov-spec-filter-name")
                .test_support()
                .text_size(px(11.5))
                .text_color(cx.theme().muted_foreground)
                .child(format!("· {name}")),
        );
    }
    head = head.child(
        div()
            .id("ov-spec-count")
            .test_support()
            .text_size(px(11.5))
            .text_color(cx.theme().muted_foreground)
            .child(format!("{} 份", state.spec_total)),
    );
    let rows: Vec<AnyElement> = if let Some(failure) = state.specs_failure.as_ref() {
        vec![failure_row(cx, FailureFace::Specs, failure, page)]
    } else if !state.loaded.specs {
        vec![widgets::loading_skeleton("ov-specs-skeleton", 3)]
    } else if state.spec_cards.is_empty() {
        // 空态（ui-usage 空态表「规格列表」）：现状句 + 创建入口（去路线图）；
        // 项目还没有路线图时无去向，只写现状句。
        let action = state.first_roadmap.clone().map(|slug| {
            let page = page.clone();
            widgets::next_step_button("ov-spec-create", "创建第一个规格")
                .on_click(move |_, window, cx: &mut App| {
                    page.update(cx, |page, cx| {
                        page.handle_event(
                            &OverviewEvent::OpenRoadmap { slug: slug.clone() },
                            window,
                            cx,
                        );
                    })
                    .ok();
                })
                .into_any_element()
        });
        vec![widgets::empty_next(
            cx,
            "ov-spec-empty",
            "该项目还没有规格",
            action,
        )]
    } else {
        state
            .spec_cards
            .iter()
            .enumerate()
            .map(|(ix, card)| spec_row(cx, page, card, ix + 1 == state.spec_cards.len()))
            .collect()
    };
    card(
        cx,
        "ov-spec-card",
        head.into_any_element(),
        false,
        [list_cap("ov-spec-list", rows)]
            .into_iter()
            .chain(pager_bar(cx, "ov-spec", &state.spec_pager, {
                let page = page.clone();
                move |page_no: &usize, _, cx| {
                    page.update(cx, |page, cx| page.set_spec_page(*page_no, cx))
                        .ok();
                }
            })),
    )
}

fn spec_row(cx: &App, page: &WeakEntity<OverviewPage>, card: &SpecCard, last: bool) -> AnyElement {
    let origin = match (&card.roadmap_slug, &card.milestone_title) {
        (Some(roadmap), Some(milestone)) => format!("{roadmap} › {milestone}"),
        _ => "独立 Spec".to_owned(),
    };
    let status = spec_status_of(&card.status);
    let pill_id = SharedString::from(format!("ov-spec-pill-{}", card.slug));
    let mut trailing = h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(8.))
        .child(mini_bar(cx, &card.slug, card.ac_met, card.ac_total))
        .child(
            div()
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(11.5))
                .text_color(cx.theme().muted_foreground)
                .child(format!("{}/{} AC", card.ac_met, card.ac_total)),
        );
    if let Some(status) = status {
        let event_page = page.clone();
        let event_slug = card.slug.clone();
        trailing = trailing.child(
            Button::new(pill_id)
                .xsmall()
                .ghost()
                .child(pill(cx, spec_status_variant(status), status.label()))
                .on_click(move |_, window, cx: &mut App| {
                    event_page
                        .update(cx, |page, cx| {
                            page.open_spec_transition_dialog(&event_slug, status, window, cx);
                        })
                        .ok();
                }),
        );
    }
    let event = OverviewEvent::OpenSpec {
        slug: card.slug.clone(),
        view: SpecView::AcLink,
    };
    dense_row(
        cx,
        format!("ov-spec-row-{}", card.slug),
        [
            mono_text(cx, card.slug.clone()),
            strong_text(card.title.clone()),
        ],
        meta_parts(
            cx,
            [
                origin,
                format!("{}/{} 任务", card.tasks_done, card.tasks_total),
                format!("欠账 {}", card.debt_count),
            ],
        ),
        trailing.into_any_element(),
        Some(&event),
        true,
        page,
        last,
    )
}

/// 迷你进度条（原型 `.mini-bar` 58×5 绿条）：gpui-kit 官方 `Progress` 收窄定高复用。
#[expect(
    clippy::cast_precision_loss,
    reason = "AC 达标率展示用百分比，u64 计数在此量级无精度风险"
)]
fn mini_bar(cx: &App, slug: &str, met: u64, total: u64) -> AnyElement {
    let pct = if total == 0 {
        0.
    } else {
        met as f32 / total as f32 * 100.
    };
    Progress::new(ElementId::Name(SharedString::from(format!(
        "ov-spec-bar-{slug}"
    ))))
    .with_size(Size::Size(px(5.)))
    .value(pct.clamp(0., 100.))
    .color(cx.theme().success_foreground)
    .w(px(58.))
    .into_any_element()
}

/// 待修复 Bug 卡（ui-usage §1.2 ⑤）：open 前 3 条 + 「全部 (N) ›」→ Bug 台账；
/// 行点击发 `OpenBug`（弹窗宿主在 studio-project-ledger，落地前不响应）。
fn bug_card(cx: &App, page: &WeakEntity<OverviewPage>, state: &OverviewPage) -> AnyElement {
    let head = h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(card_title("待修复 Bug"))
        .child(
            Button::new("ov-bug-all")
                .xsmall()
                .ghost()
                .label(format!("全部 ({}) ›", state.bug_total))
                .on_click({
                    let page = page.clone();
                    move |_, window, cx: &mut App| {
                        page.update(cx, |page, cx| {
                            page.handle_event(&OverviewEvent::OpenLedger, window, cx);
                        })
                        .ok();
                    }
                }),
        );
    let rows: Vec<AnyElement> = if let Some(failure) = state.bugs_failure.as_ref() {
        vec![failure_row(cx, FailureFace::Bugs, failure, page)]
    } else if !state.loaded.bugs {
        vec![widgets::loading_skeleton("ov-bugs-skeleton", 3)]
    } else if state.bug_rows.is_empty() {
        // 空态（ui-usage 空态表机械判据：至少一个可点入口）：现状句 + 去 Bug 台账看全部记录。
        let page = page.clone();
        let action = widgets::next_step_button("ov-bug-to-ledger", "去 Bug 台账")
            .on_click(move |_, window, cx: &mut App| {
                page.update(cx, |page, cx| {
                    page.handle_event(&OverviewEvent::OpenLedger, window, cx);
                })
                .ok();
            })
            .into_any_element();
        vec![widgets::empty_next(
            cx,
            "ov-bug-empty",
            "没有待修复 Bug",
            Some(action),
        )]
    } else {
        state
            .bug_rows
            .iter()
            .enumerate()
            .map(|(ix, bug)| bug_row(cx, page, bug, ix + 1 == state.bug_rows.len()))
            .collect()
    };
    card(cx, "ov-bug-card", head.into_any_element(), false, rows)
}

fn bug_row(cx: &App, page: &WeakEntity<OverviewPage>, bug: &BugTopRow, last: bool) -> AnyElement {
    let mut trailing = h_flex().flex_shrink_0().items_center().gap(px(6.));
    if let Some(error_type) = bug.error_type.as_deref().filter(|ty| !ty.is_empty()) {
        trailing = trailing.child(div().id("ov-bug-error-type").test_support().child(pill(
            cx,
            PillVariant::Accent,
            error_type,
        )));
    }
    let bug_status = crate::common::labels::bug_status_label(&bug.status);
    trailing = trailing.child(
        div()
            .id(SharedString::from(format!("ov-bug-status-{}", bug.id)))
            .test_support()
            .test_text(SharedString::from(bug_status))
            .child(pill(cx, bug_status_variant(&bug.status), bug_status)),
    );
    let event = OverviewEvent::OpenBug {
        bug_id: bug.id.clone(),
    };
    dense_row(
        cx,
        format!("ov-bug-row-{}", bug.id),
        [strong_text(bug.summary.clone())],
        meta_parts(
            cx,
            [
                format!("Bug {}", crate::common::labels::short_id(&bug.id)),
                bug.source_task_id.clone().unwrap_or_default(),
                crate::common::labels::actor_label(Some(&bug.reporter)),
                bug.previous.clone().map_or_else(String::new, |previous| {
                    format!("前序 {}", crate::common::labels::short_id(&previous))
                }),
            ],
        ),
        trailing.into_any_element(),
        Some(&event),
        false,
        page,
        last,
    )
}

fn meta_parts(cx: &App, parts: impl IntoIterator<Item = String>) -> AnyElement {
    let text = parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    meta_line(cx, text)
}

/// 参考文件 → 文档弹窗条目：路径相对项目根（forge 根下 project/），
/// 元信息「裁决项 {key} · 标题」经 related 芯片随行；
/// 读失败按 `DocReadFailure` 分类落占位文案（文档未找到 / 编码不支持 / 读取被拒）。
fn doc_file_of(root: &Path, rel: &str, related: &SharedString) -> DocFile {
    if is_image_path(rel) {
        // 图片产物不走文本解码：绝对路径图片引用内嵌显示，元数据取文件信息。
        let path = doc_path_of(root, rel);
        let name = path
            .file_name()
            .map_or_else(
                || rel.to_owned(),
                |name| name.to_string_lossy().into_owned(),
            )
            .clone();
        let markdown = format!("![{name}]({})", path.display());
        let updated = doc_updated_label(&path).unwrap_or_else(|| "—".to_owned());
        let size = doc_size_label(&path);
        return DocFile {
            name: SharedString::from(name),
            path,
            markdown: SharedString::from(markdown),
            kind: SharedString::from("图片"),
            updated: SharedString::from(updated),
            size: SharedString::from(size),
            related: vec![related.clone()],
        };
    }
    let (name, path, markdown, size, updated) =
        read_doc_file(root, rel).unwrap_or_else(|failure| doc_failure_parts(root, rel, failure));
    DocFile {
        name: SharedString::from(name),
        path,
        markdown: SharedString::from(markdown),
        kind: SharedString::from("文档"),
        updated: SharedString::from(updated.unwrap_or_else(|| "—".to_owned())),
        size: SharedString::from(size),
        related: vec![related.clone()],
    }
}

#[must_use]
fn is_image_path(path: &str) -> bool {
    matches!(
        path.rsplit('.').next(),
        Some("png" | "jpg" | "jpeg" | "gif" | "svg" | "webp")
    )
}

/// 主区宽度自量：根容器子项联合宽度写入 Cell，跨断点刷新一帧。
/// （壳侧无法在读渲染期回读 Studio：宽绑定真实布局而非猜测的视口减算。）
fn measure_main_width(
    page: &WeakEntity<OverviewPage>,
    main_width: &Rc<Cell<Option<f32>>>,
) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
    let page = page.clone();
    let main_width = Rc::clone(main_width);
    move |children: Vec<Bounds<Pixels>>, _, cx: &mut App| {
        let width = union_width(&children);
        let switched = match main_width.get() {
            Some(previous) => (previous < NARROW_BREAKPOINT) != (width < NARROW_BREAKPOINT),
            None => false,
        };
        main_width.set(Some(width));
        if switched {
            page.update(cx, |_, cx| cx.notify()).ok();
        }
    }
}

#[must_use]
fn union_width(children: &[Bounds<Pixels>]) -> f32 {
    children
        .iter()
        .map(|bounds| bounds.origin.x.as_f32() + bounds.size.width.as_f32())
        .fold(0.0_f32, f32::max)
}

/// Bug 详情弹窗：装配在 common::dialogs bug_dialog_data（跨入口唯一实现）。
fn bug_dialog(page: &WeakEntity<OverviewPage>, window: &mut Window, cx: &mut App) -> Dialog {
    let Some(entity) = page.upgrade() else {
        return Dialog::new(cx);
    };
    let Some(detail) = entity.read(cx).bug_detail.clone() else {
        return Dialog::new(cx);
    };
    let project_key = entity.read(cx).project_key.clone();
    let task_label = crate::studio_read::source_task_label(
        &project_key,
        detail.card.row.source_task_id.as_deref(),
    );
    let (task_link, predecessor_link) = OverviewPage::bug_dialog_links(&detail.card.row, page);
    let data = bug_dialog_data(
        &detail.card.row,
        task_label,
        task_link,
        predecessor_link,
        Some(commit_open_link(page)),
    );
    detail_dialog(&data, window, cx)
}

/// 「提交哈希」pill 跳缝：上抛打开提交详情请求并开提交详情弹窗。
fn commit_open_link(page: &WeakEntity<OverviewPage>) -> DetailLinkAction {
    let page = page.clone();
    Rc::new(move |window: &mut Window, cx: &mut App| {
        let _ = page.update(cx, |page, cx| {
            let hash = page
                .bug_detail
                .as_ref()
                .and_then(|detail| detail.card.row.commit_hash.clone());
            if let Some(hash) = hash {
                page.request_commit_detail(&hash, window, cx);
            }
        });
    }) as DetailLinkAction
}

impl Render for OverviewPage {
    #[expect(
        clippy::too_many_lines,
        reason = "三栏装配与各区块三态互斥分支同处一函数，拆分会割裂画布装配次序"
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
        let theme = cx.theme().clone();
        let page = cx.entity().downgrade();

        let narrow = self
            .main_width
            .get()
            .is_some_and(|width| width < NARROW_BREAKPOINT);
        if let Some(rail) = self.rail.clone().and_then(|rail| rail.upgrade()) {
            // 用户拖定宽度后响应式收窄让位（宽度随 Studio 实体跨页保持）。
            let manual = rail.read(cx).manual_width();
            rail.update(cx, |rail, cx| {
                let width = if manual {
                    rail.width()
                } else if narrow {
                    RAIL_NARROW_WIDTH
                } else {
                    TREE_RAIL_WIDTH
                };
                rail.set_rail_width(width, cx);
            });
        }
        let rail_element = self.rail.clone().and_then(|rail| rail.upgrade());

        let strip = if let Some(failure) = self.kpi_failure.as_ref() {
            failure_row(cx, FailureFace::Kpi, failure, &page)
        } else if self.kpi.is_some() {
            let cells = self.kpi_cells(&page);
            kpi_strip(cx, &cells, if narrow { 3 } else { 5 })
        } else {
            kpi_strip_skeleton(if narrow { 3 } else { 5 })
        };

        let border = theme.border;
        let canvas = v_flex()
            .id("overview-canvas")
            // 画布自填行高并内部纵向滚动（ui-usage §1.2）：行父容器 items_center，
            // 不 self_stretch 时画布按内容高居中，超高内容会同时溢出顶栏与状态栏。
            .self_stretch()
            // 程序化锚点滚动需自有 ScrollHandle（gpui-kit Scrollable 不外借句柄），
            // 滚动条经 vertical_scrollbar 补齐——规则防的是无滚动条的裸滚动容器。
            .overflow_y_scroll() // ast-grep-ignore: forge-ui-no-overflow-scroll-y
            .track_scroll(&self.canvas_scroll)
            .vertical_scrollbar(&self.canvas_scroll)
            .test_support()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex_col()
            .gap_3()
            .py(px(14.))
            .px(px(16.))
            .bg(theme.background)
            .child(strip)
            .when(
                !self.decisions.is_empty()
                    || self.decisions_failure.is_some()
                    || !self.loaded.decisions,
                |canvas| {
                    canvas.child(decisions_card(
                        cx,
                        &page,
                        &self.decisions,
                        self.decisions_failure.as_ref(),
                        self.loaded,
                        self.decision_inflight.slots(),
                    ))
                },
            )
            .child(active_card(cx, &page, self))
            .child(spec_card(cx, &page, self))
            .child(bug_card(cx, &page, self));

        let inspector_content = if let Some(session_id) = self.selected_worker.as_deref() {
            match self.worker_detail_failure.as_ref() {
                Some(failure) => failure_row(cx, FailureFace::WorkerDetail, failure, &page),
                None => worker_inspector(
                    cx,
                    &page,
                    &expert_label_of(&self.workers, session_id),
                    self.worker_detail.as_ref(),
                ),
            }
        } else {
            let page_for_cfg = page.clone();
            config::project_config_panel(
                cx,
                self.project_name.as_deref().unwrap_or(&self.project_key),
                self.config.as_ref(),
                move |item_id, window, cx| {
                    let _ = page_for_cfg.update(cx, |page, cx| {
                        page.handle_event(
                            &OverviewEvent::OpenHostItem {
                                item: item_id.to_owned(),
                            },
                            window,
                            cx,
                        );
                    });
                },
            )
        };
        let inspector_width = self
            .studio
            .clone()
            .and_then(|studio| studio.upgrade())
            .map_or(INSPECTOR_WIDTH, |studio| studio.read(cx).inspector_width());
        let inspector_studio = self.studio.clone();
        // 右栏外层不滚动（拖宽手柄贴左缘，不随内容滚动），
        // 内层滚动容器承接既有滚动语义。
        let inspector_scroll = div()
            .id("ov-inspector-scroll")
            .h_full()
            .flex_col()
            .overflow_y_scroll() // ast-grep-ignore: forge-ui-no-overflow-scroll-y
            .track_scroll(&self.inspector_scroll)
            .vertical_scrollbar(&self.inspector_scroll)
            .child(inspector_content);
        let inspector = div()
            .id("ov-inspector")
            .test_support()
            .relative()
            .w(px(inspector_width))
            .flex_shrink_0()
            .h_full()
            .bg(theme.popover)
            .border_l_1()
            .border_color(border)
            .p(px(12.))
            .child(inspector_scroll)
            .child(
                // 右栏左缘分隔线拖宽：Studio 持有宽度，跨页保持。
                resize_handle::<InspectorResize, InspectorResizeGhost>(
                    "ov-inspector-resize",
                    Axis::Horizontal,
                )
                .inside(HandleEdge::Leading)
                .on_drag(InspectorResize, |_, _, _, cx| {
                    cx.new(|_| InspectorResizeGhost)
                }),
            )
            .on_drag_move(
                move |event: &DragMoveEvent<InspectorResize>, _, cx: &mut App| {
                    // 指针贴左缘：宽度 = 右缘固定 − 指针 x（向左拖加宽）。
                    let Some(studio) = inspector_studio.clone() else {
                        return;
                    };
                    let width = (event.bounds.right() - event.event.position.x).as_f32();
                    studio
                        .update(cx, |studio, cx| studio.drag_inspector_width(width, cx))
                        .ok();
                },
            );

        h_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(theme.background)
            .on_children_prepainted(measure_main_width(&page, &self.main_width))
            .when_some(rail_element, gpui_kit::ParentElement::child)
            .child(canvas)
            .when(!narrow, |row| row.child(inspector))
    }
}

impl EventEmitter<NavEvent> for OverviewPage {}
impl EventEmitter<crate::pages::ScopeEvent> for OverviewPage {}

impl EventEmitter<ShellStatus> for OverviewPage {}

#[expect(
    clippy::too_many_lines,
    reason = "挂载装配：读缝注入与一次性重装配链同处一函数，拆分会割裂装配次序"
)]
pub fn build(_: &mut Window, cx: &mut Context<Studio>, seed: &PageSeed) -> Entity<OverviewPage> {
    let project_key = seed.project_key.clone().unwrap_or_default();
    let reader = Arc::clone(&cx.global::<StudioReaderHandle>().0);
    let faces = crate::studio_read::decision_faces(cx);
    let decisions_source: Arc<dyn DecisionSource> = Arc::clone(&faces) as Arc<dyn DecisionSource>;
    let decision_write: Option<SharedDecisionWrite> =
        Some(Arc::clone(&faces) as Arc<dyn DecisionWrite>);
    let timeline_source: Arc<dyn overview_data::TimelineSource> =
        Arc::clone(&faces) as Arc<dyn overview_data::TimelineSource>;
    let bug_source: Arc<dyn overview_data::OpenBugSource> =
        Arc::clone(&faces) as Arc<dyn overview_data::OpenBugSource>;
    let read_source: Arc<dyn OverviewReadSource> =
        Arc::new(KernelOverview::new(Arc::clone(&reader)));
    let rail = seed.rail.clone();
    let studio = Some(cx.entity().downgrade());
    cx.new(|cx| {
        let overview_weak: WeakEntity<OverviewPage> = cx.entity().downgrade();
        let load_key = project_key.clone();
        let load_reader = Arc::clone(&reader);
        // 挂载装配一次：project_tree ×1（首条 Roadmap 与左树模型同源；模型
        // 装配归壳层，本页只消费 first_roadmap）+ KPI/各区块重装配链。
        cx.spawn(async move |_, cx| {
            let tree = load_reader
                .project_tree(&forge_dispatch::studio_read::ProjectTreeInput {
                    project_key: load_key.clone(),
                })
                .map_err(|error| {
                    crate::studio_read::report_degraded(
                        stderr_diag_sink(),
                        "overview_mount",
                        &load_key,
                        error.code(),
                        &error.to_string(),
                    );
                })
                .ok();
            let first_roadmap = tree.as_ref().and_then(overview_data::first_roadmap_of);
            let tree_cache = tree.map(Arc::new);
            let kpi_loaded = overview_data::load_kpi(&load_reader, &load_key);
            overview_weak
                .update(cx, |page, cx| {
                    page.kpi = overview_data::settle_result(&mut page.kpi_failure, kpi_loaded);
                    page.first_roadmap = first_roadmap;
                    page.tree = tree_cache;
                    page.reload_decisions(cx);
                    page.reload_active(cx);
                    page.reload_specs(cx);
                    page.reload_bugs(cx);
                    page.reload_config(cx);
                    cx.notify();
                })
                .ok();
        })
        .detach();
        OverviewPage {
            rail,
            studio,
            project_key,
            project_name: seed.project_name.clone(),
            reader,
            read_source,
            decisions_source,
            decision_write,
            decision_inflight: DecisionInflight::default(),
            decisions: Vec::new(),
            decisions_failure: None,
            loaded: BlockLoaded::default(),
            kpi: None,
            kpi_failure: None,
            first_roadmap: None,
            tree: None,
            spec_milestone_filter: None,
            spec_cards: Vec::new(),
            spec_total: 0,
            spec_pager: PagerState::new(0),
            specs_failure: None,
            bug_rows: Vec::new(),
            bug_total: 0,
            bug_source: Some(bug_source),
            bugs_failure: None,
            active_tab: ActiveTab::default(),
            workers: Vec::new(),
            worker_pager: PagerState::new(0),
            workers_failure: None,
            attempts: Vec::new(),
            attempts_total: 0,
            attempt_pager: PagerState::new(0),
            attempts_failure: None,
            timeline_rows: Vec::new(),
            timeline_total: 0,
            timeline_pager: PagerState::new(0),
            timeline_failure: None,
            audit_rows: Vec::new(),
            audit_total: 0,
            audit_pager: PagerState::new(0),
            audit_failure: None,
            timeline_source: Some(timeline_source),
            selected_worker: None,
            config: None,
            worker_detail: None,
            worker_detail_failure: None,
            bug_cache: new_detail_cache(),
            bug_detail: None,
            bug_pending_open: false,
            commit_open_request: None,
            commit_host: CommitDialogHost::default(),
            canvas_scroll: ScrollHandle::default(),
            inspector_scroll: ScrollHandle::default(),
            main_width: Rc::new(Cell::new(None)),
        }
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    use super::{
        ActiveTab, BlockLoaded, CommitDialogHost, DecisionActionKey, DecisionInflight,
        DecisionWriteJob, DecisionWriteOutcome, LoadFailure, OverviewBlock, OverviewEvent,
        OverviewPage, PagerState, ScrollHandle, SharedDecisionWrite, SharedReader, WriteFailure,
        action_inflight_key, action_plan, block_index, decisions_shown, event_nav_target,
        failure_toast, new_detail_cache,
    };
    use crate::pages::project::overview_data::{DecisionItem, KernelOverview};
    use crate::pages::project::tree_source::nav_target;
    use crate::pages::{NavTarget, SpecView};
    use forge_dispatch::studio_read::OverviewSummary;
    use forge_spec::machines::SpecStatus;
    use gpui_kit::AppContext as _;

    fn kpi(pending: u64) -> OverviewSummary {
        OverviewSummary {
            pending_decisions: pending,
            awaiting_acceptance_specs: 0,
            ac_met: 0,
            ac_total: 0,
            open_bugs: 0,
            running_workers: 0,
            max_slots: 4,
        }
    }

    #[test]
    fn row_keys_map_to_nav_targets() {
        use crate::common::wire::TreeRowKey;

        assert_eq!(nav_target(&TreeRowKey::Overview), Some(NavTarget::Overview));
        assert_eq!(nav_target(&TreeRowKey::Ledger), Some(NavTarget::Ledger));
        assert_eq!(
            nav_target(&TreeRowKey::Roadmap("rm".into())),
            Some(NavTarget::Roadmap { slug: "rm".into() })
        );
        assert_eq!(
            nav_target(&TreeRowKey::Milestone {
                roadmap: "rm".into(),
                id: "m1".into()
            }),
            Some(NavTarget::Milestone {
                roadmap: "rm".into(),
                id: "m1".into()
            })
        );
        assert_eq!(
            nav_target(&TreeRowKey::Spec {
                slug: "spec".into(),
                standalone: true
            }),
            Some(NavTarget::SpecDetail {
                slug: "spec".into(),
                view: SpecView::AcLink
            })
        );
    }

    #[test]
    fn navigation_events_map_and_page_internal_events_do_not() {
        assert_eq!(
            event_nav_target(&OverviewEvent::OpenSpec {
                slug: "spec".into(),
                view: SpecView::Evidence
            }),
            Some(NavTarget::SpecDetail {
                slug: "spec".into(),
                view: SpecView::Evidence
            })
        );
        assert_eq!(
            event_nav_target(&OverviewEvent::OpenRoadmap { slug: "rm".into() }),
            Some(NavTarget::Roadmap { slug: "rm".into() })
        );
        assert_eq!(
            event_nav_target(&OverviewEvent::OpenLedger),
            Some(NavTarget::Ledger)
        );
        for event in [
            OverviewEvent::OpenBug {
                bug_id: "BUG-1".into(),
            },
            OverviewEvent::SelectWorker {
                session_id: "s".into(),
            },
            OverviewEvent::CloseWorker,
            OverviewEvent::OpenHostItem { item: "i".into() },
            OverviewEvent::ScrollTo(OverviewBlock::Decisions),
            OverviewEvent::ScrollTo(OverviewBlock::Active),
            OverviewEvent::OpenTransitionDialog { slug: "s".into() },
            OverviewEvent::OpenDocSequence {
                key: "dec-1".into(),
                title: "t".into(),
                paths: vec!["a.md".into()],
            },
            OverviewEvent::TransitionRequested {
                slug: "s".into(),
                to: SpecStatus::Completed,
            },
            OverviewEvent::AcceptDecision {
                key: "dec-1".into(),
                slug: "spec".into(),
            },
            OverviewEvent::DeriveFix {
                key: "dec-2".into(),
            },
            OverviewEvent::InterruptDecision {
                key: "dec-2".into(),
            },
        ] {
            assert_eq!(event_nav_target(&event), None, "{event:?} 应页内消化");
        }
    }

    #[test]
    fn action_plan_follows_row_phase_and_spec_refs() {
        use super::{DecisionAction, action_plan, phase_label, spec_slug_from_refs};
        use crate::pages::project::overview_data::DecisionItem;

        let item = |phase: &str, refs: &[&str]| DecisionItem {
            key: "dec-1".to_owned(),
            phase: phase.to_owned(),
            title: "裁决标题".to_owned(),
            refs: refs.iter().map(|path| (*path).to_owned()).collect(),
            actions: Vec::new(),
        };

        let acceptance = item(
            "acceptance",
            &[".forge/specs/task-dispatch/spec.md", "evidence/gate.log"],
        );
        assert_eq!(
            action_plan(&acceptance),
            vec![
                DecisionAction::CheckAc {
                    slug: "task-dispatch".to_owned()
                },
                DecisionAction::Accept {
                    slug: "task-dispatch".to_owned()
                },
                DecisionAction::Reject {
                    slug: "task-dispatch".to_owned()
                },
            ],
            "待验收行：核对 AC / 验收通过 / 打回"
        );
        assert_eq!(
            action_plan(&item("blocked", &[])),
            vec![DecisionAction::DeriveFix, DecisionAction::Interrupt],
            "受阻行：批准派生修复卡 / 转中断"
        );
        assert_eq!(
            action_plan(&item("escalation", &[])),
            vec![DecisionAction::Interrupt],
            "等待回答行：转中断"
        );
        assert_eq!(
            action_plan(&item("dispatch", &[])),
            Vec::<DecisionAction>::new(),
            "输入未送达行：内核「重试」无 UI 写缝背书，不渲染"
        );
        assert_eq!(phase_label("acceptance"), "待验收");
        assert_eq!(phase_label("blocked"), "受阻 · 待处置");
        assert_eq!(
            spec_slug_from_refs(&[".forge/specs/a-b/spec.md".to_owned()]),
            Some("a-b".to_owned())
        );
    }

    #[test]
    fn decisions_card_hides_without_pending_rows() {
        assert!(!decisions_shown(None));
        assert!(!decisions_shown(Some(&kpi(0))));
        assert!(decisions_shown(Some(&kpi(2))));
    }

    #[test]
    fn scroll_anchor_indices_follow_block_visibility() {
        assert_eq!(block_index(true, OverviewBlock::Decisions), 1);
        assert_eq!(block_index(true, OverviewBlock::Active), 2);
        assert_eq!(block_index(false, OverviewBlock::Active), 1);
    }

    #[test]
    fn active_tab_index_roundtrips() {
        use super::ActiveTab;
        for (index, tab) in [
            (0, ActiveTab::Workers),
            (1, ActiveTab::Attempts),
            (2, ActiveTab::Timeline),
            (3, ActiveTab::Audit),
        ] {
            assert_eq!(tab.index(), index);
            assert_eq!(ActiveTab::from_index(index), tab);
        }
        assert_eq!(ActiveTab::from_index(9), ActiveTab::Workers);
    }

    // ===================== 写径后台化（DecisionWrite 替身） =====================

    struct FakeDecisionWrite {
        fail_accept: bool,
        calls: Arc<Mutex<Vec<String>>>,
    }

    impl crate::studio_read::DecisionWrite for FakeDecisionWrite {
        fn accept_spec(&self, project_key: &str, slug: &str) -> Result<(), WriteFailure> {
            self.calls
                .lock()
                .expect("calls 锁")
                .push(format!("accept {project_key}:{slug}"));
            if self.fail_accept {
                Err(WriteFailure {
                    code: "ERR_HUMAN_ONLY".to_owned(),
                    detail: "人专边拒绝".to_owned(),
                })
            } else {
                Ok(())
            }
        }

        fn reject_spec(&self, _: &str, _: &str, _: &str) -> Result<(), WriteFailure> {
            Ok(())
        }

        fn derive_fix_card(&self, _: &str, _: &str, _: &str) -> Result<String, WriteFailure> {
            Ok("3.7".to_owned())
        }

        fn interrupt_task(&self, _: &str, _: &str) -> Result<(), WriteFailure> {
            Ok(())
        }

        fn transition_spec(
            &self,
            _: &str,
            _: &str,
            _: SpecStatus,
            _: &str,
        ) -> Result<(), WriteFailure> {
            Ok(())
        }
    }

    struct EmptyDecisions;

    impl crate::pages::project::overview_data::DecisionSource for EmptyDecisions {
        fn decisions(&self, _: &str) -> Result<Vec<DecisionItem>, LoadFailure> {
            Ok(Vec::new())
        }
    }

    fn test_overview_page(
        write: SharedDecisionWrite,
        _cx: &mut gpui_kit::Context<OverviewPage>,
    ) -> OverviewPage {
        let reader: SharedReader = Arc::new(forge_dispatch::studio_read::SqliteStudioReader::new(
            "test-unused.db",
        ));
        OverviewPage {
            rail: None,
            studio: None,
            project_key: "proj".to_owned(),
            project_name: None,
            reader: Arc::clone(&reader),
            read_source: Arc::new(KernelOverview::new(Arc::clone(&reader))),
            decisions_source: Arc::new(EmptyDecisions),
            decision_write: Some(write),
            decision_inflight: DecisionInflight::default(),
            kpi: None,
            kpi_failure: None,
            decisions: Vec::new(),
            decisions_failure: None,
            loaded: BlockLoaded::default(),
            first_roadmap: None,
            tree: None,
            spec_milestone_filter: None,
            spec_cards: Vec::new(),
            spec_total: 0,
            spec_pager: PagerState::new(0),
            specs_failure: None,
            bug_rows: Vec::new(),
            bug_total: 0,
            bug_source: None,
            bugs_failure: None,
            active_tab: ActiveTab::default(),
            workers: Vec::new(),
            worker_pager: PagerState::new(0),
            workers_failure: None,
            attempts: Vec::new(),
            attempts_total: 0,
            attempt_pager: PagerState::new(0),
            attempts_failure: None,
            timeline_rows: Vec::new(),
            timeline_total: 0,
            timeline_pager: PagerState::new(0),
            timeline_failure: None,
            audit_rows: Vec::new(),
            audit_total: 0,
            audit_pager: PagerState::new(0),
            audit_failure: None,
            timeline_source: None,
            selected_worker: None,
            config: None,
            worker_detail: None,
            worker_detail_failure: None,
            bug_cache: new_detail_cache(),
            bug_detail: None,
            bug_pending_open: false,
            commit_open_request: None,
            commit_host: CommitDialogHost::default(),
            canvas_scroll: ScrollHandle::default(),
            inspector_scroll: ScrollHandle::default(),
            main_width: Rc::new(Cell::new(None)),
        }
    }

    fn decision_item_for(key: &str, phase: &str) -> DecisionItem {
        DecisionItem {
            key: key.to_owned(),
            phase: phase.to_owned(),
            title: "裁决标题".to_owned(),
            refs: Vec::new(),
            actions: Vec::new(),
        }
    }

    #[test]
    fn decision_write_failure_toast_follows_code_detail_contract() {
        let failure = WriteFailure {
            code: "ERR_HUMAN_ONLY".to_owned(),
            detail: "人专边拒绝".to_owned(),
        };
        assert_eq!(
            failure_toast("验收通过", &failure),
            "验收通过失败：[ERR_HUMAN_ONLY] 人专边拒绝"
        );
    }

    #[test]
    fn decision_job_outcome_carries_toast_not_report_lines() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let ok = FakeDecisionWrite {
            fail_accept: false,
            calls: Arc::clone(&calls),
        };
        let outcome = DecisionWriteJob::Accept {
            slug: "spec-a".to_owned(),
            title: "标题".to_owned(),
        }
        .run(&ok, "proj");
        assert!(
            matches!(outcome, DecisionWriteOutcome::Done { toast, reload_specs: false } if toast == "已验收通过 标题"),
            "成功只走 toast 文案，不产生报告行"
        );
        let failing = FakeDecisionWrite {
            fail_accept: true,
            calls,
        };
        let outcome = DecisionWriteJob::Accept {
            slug: "spec-a".to_owned(),
            title: "标题".to_owned(),
        }
        .run(&failing, "proj");
        assert!(
            matches!(
                outcome,
                DecisionWriteOutcome::Failed {
                    action: "验收通过",
                    ..
                }
            ),
            "失败带动作名与 typed 失败"
        );
    }

    #[test]
    fn decision_inflight_multi_slot_release_clears_only_on_last_slot() {
        let mut inflight = DecisionInflight::default();
        let a = DecisionActionKey::new("dec-accept", "spec-a");
        let b = DecisionActionKey::new("dec-fix", "task-b");
        inflight.acquire(a.clone());
        inflight.acquire(b.clone());
        assert!(
            inflight.contains(&a) && inflight.contains(&b),
            "两槽并发均应在场"
        );
        inflight.release(&a);
        assert!(
            !inflight.contains(&a) && inflight.contains(&b),
            "乱序释放只清自己的槽，另一槽不悬挂"
        );
        inflight.release(&b);
        assert!(inflight.is_empty(), "最后一槽释放清零，spinner 停");
        inflight.release(&b);
        assert!(inflight.is_empty(), "对已清空槽重复 release 不回流");
    }

    #[test]
    fn decision_inflight_key_matches_row_action() {
        let item = decision_item_for("dec-9", "blocked");
        let job = DecisionWriteJob::Interrupt {
            task_id: "dec-9".to_owned(),
            title: "裁决标题".to_owned(),
        };
        let matched = action_plan(&item)
            .iter()
            .filter_map(|action| action_inflight_key(action, &item))
            .any(|candidate| candidate == job.inflight_key());
        assert!(matched, "进行中键应命中该行动作，驱动禁用与转圈");
    }

    #[gpui_kit::test]
    fn decision_write_pending_sets_then_clears_on_injected_fake(cx: &mut gpui_kit::TestAppContext) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let write: SharedDecisionWrite = Arc::new(FakeDecisionWrite {
            fail_accept: true,
            calls: Arc::clone(&calls),
        });
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut entity = None;
        let window = cx.add_window(|window, cx| {
            let page = cx.new(|cx| test_overview_page(write, cx));
            entity = Some(page.clone());
            gpui_kit::component::Root::new(page, window, cx)
        });
        let page = entity.expect("页面实体应在开窗时构造");
        cx.update_window(window.into(), |_, _window, cx| {
            page.update(cx, |page, cx| {
                page.run_decision_write(
                    DecisionWriteJob::Accept {
                        slug: "spec-a".to_owned(),
                        title: "标题".to_owned(),
                    },
                    cx,
                );
                assert_eq!(
                    page.decision_inflight.slots(),
                    &[DecisionActionKey::new("dec-accept", "spec-a")],
                    "pending 应在写径入后台前先置"
                );
            });
        })
        .expect("窗口更新失败");
        cx.run_until_parked();
        page.update(cx, |page, _| {
            assert!(
                page.decision_inflight.is_empty(),
                "写径回 UI 线程后 pending 应清"
            );
        });
        let recorded = calls.lock().expect("calls 锁").clone();
        assert_eq!(
            recorded,
            vec!["accept proj:spec-a"],
            "写径恰经注入替身执行一次"
        );
        let _ = window;
    }
}
