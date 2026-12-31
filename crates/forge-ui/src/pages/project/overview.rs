//! 概览页：三栏装配（224 / 1fr / 310）、
//! 中画布区块顺序与显示条件、KPI 五格、响应式 <1120；`OverviewEvent` 一次定全，
//! 后续区块卡只发不增。读面装配全部经 `overview_data`，本文件不直接调内核。

use std::cell::Cell;
use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use forge_dispatch::schedule::CHAIN_COMPLETED_REASON;
use forge_spec::machines::{SPEC_MACHINE, SpecStatus};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::Size;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::combobox::{Combobox, ComboboxState};
use gpui_kit::component::dialog::{Dialog, DialogFooter};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::component::searchable_list::{
    SearchableListDelegate, SearchableListItem, SearchableVec,
};
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, IndexPath, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Axis, Bounds, ClickEvent, Context, DragMoveEvent, ElementId,
    Entity, EventEmitter, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Render, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Task,
    TestSupportExt as _, WeakEntity, Window, div, px,
};

use forge_dispatch::studio_read::{AttemptRow, SpecCard, WorkerCard};
use forge_dispatch::timeline::TimelineFilter;
use forge_infra::worktree::{
    CompletionRole, WorktreeDeps, collect_candidates, probe_completion_inputs,
};

use crate::Studio;
use crate::common::bug_read::{
    BugDetailCache, BugPredecessor, load_predecessors, new_detail_cache, open_bug,
};
use crate::common::dialogs::{
    CommitDetailDialogState, CommitDialogHost, DetailLinkAction, DocFile, DocSequenceState,
    TransitionDialogState, TransitionEdge, TransitionEdgeVerdict, bug_dialog_data,
    doc_failure_parts, doc_path_of, doc_sequence_dialog, transition_dialog,
};
use crate::common::labels::{
    StatusLabel, UNKNOWN_STATUS, schedule_node_state_label, short_id, spec_status_label, time_label,
};
use crate::common::pager::window as pager_window;
use crate::common::pager::{PagerState, list_cap, pager_bar, scroll_cap};
use crate::common::widgets::{self as widgets};
use crate::common::widgets::{
    KpiCell, KpiClick, KpiTone, PillVariant, kpi_strip, kpi_strip_skeleton, pill,
};
use crate::common::wire::{TREE_RAIL_WIDTH, TreeRailState};
use crate::pages::project::config::{self, ProjectConfig};
use crate::pages::project::overview_data::{
    self, BugTopRow, ClosedScheduleSummary, DecisionItem, DecisionSource, KernelOverview,
    KpiCounts, LoadFailure, OpenScheduleView, OverviewReadSource, ProjectScheduleView,
    ReorderDirection, SchedulableSpecRow, ScheduleNodeView, ScheduleWrite, SharedScheduleWrite,
    TimelineRow, WorkerDetailView,
};
use crate::studio_read::{doc_size_label, doc_updated_label, read_doc_file};

use crate::pages::{NavEvent, NavTarget, PageSeed, SpecView};
use crate::shell_counts::ShellStatus;
use crate::studio_read::{
    DecisionWrite, SharedDecisionWrite, SharedReader, StudioReaderHandle, WriteFailure,
    stderr_diag_sink,
};
use crate::theme::{
    DOT_AMBER, DOT_GREEN, DOT_RED, dot_color, head_surface, soft_accent, soft_amber,
};
use gpui_kit::base::TestTextExt as _;

/// 窄屏断点：主区宽低于该值收右栏、左树与 KPI 布局。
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

/// 进行中四分段：工人 / 尝试 / 时间线 / 审计，默认工人。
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

/// 页内滚动锚点区块（KPI 格 1 点击定位，不换页）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverviewBlock {
    Decisions,
}

/// 概览页事件词汇表：区块回调一律上抛本枚举，页面统一分派。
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
    OpenOpenBugsLedger,
    OpenBug {
        bug_id: String,
    },
    SelectWorker {
        session_id: String,
    },
    CloseWorker,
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
    IgnoreDispatchDecision {
        key: String,
    },
    ToPendingDispatchDecision {
        key: String,
    },
    InterruptDispatchDecision {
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
        OverviewEvent::OpenLedger | OverviewEvent::OpenOpenBugsLedger => Some(NavTarget::Ledger),
        OverviewEvent::ScrollTo(_)
        | OverviewEvent::OpenBug { .. }
        | OverviewEvent::SelectWorker { .. }
        | OverviewEvent::CloseWorker
        | OverviewEvent::OpenTransitionDialog { .. }
        | OverviewEvent::OpenDocSequence { .. }
        | OverviewEvent::TransitionRequested { .. }
        | OverviewEvent::AcceptDecision { .. }
        | OverviewEvent::DeriveFix { .. }
        | OverviewEvent::InterruptDecision { .. }
        | OverviewEvent::IgnoreDispatchDecision { .. }
        | OverviewEvent::ToPendingDispatchDecision { .. }
        | OverviewEvent::InterruptDispatchDecision { .. } => None,
    }
}

/// 待裁决行阶段 pill 文案。
#[must_use]
fn phase_label(phase: &str) -> &str {
    match phase {
        "acceptance" => spec_status_label("awaiting_acceptance").label,
        "approval" => spec_status_label("awaiting_approval").label,
        "blocked" => "受阻 · 待处置",
        "branch_check" => "回滚失败 · 待处置",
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
    Review { slug: String },
    Accept { slug: String },
    Reject { slug: String },
    DeriveFix,
    Interrupt,
    IgnoreDispatch,
    ToPendingDispatch,
    InterruptDispatch,
}

#[must_use]
fn action_plan(item: &DecisionItem) -> Vec<DecisionAction> {
    let slug = spec_slug_from_refs(&item.refs);
    match item.phase.as_str() {
        "approval" => match slug {
            Some(slug) => vec![
                DecisionAction::CheckAc { slug: slug.clone() },
                DecisionAction::Review { slug },
            ],
            None => Vec::new(),
        },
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
        "branch_check" | "escalation" => vec![DecisionAction::Interrupt],
        "dispatch" => vec![
            DecisionAction::IgnoreDispatch,
            DecisionAction::ToPendingDispatch,
            DecisionAction::InterruptDispatch,
        ],
        _ => Vec::new(),
    }
}

/// 滚动锚点的画布子项序号：KPI 恒在第 0 位，其后是待裁决区。
#[derive(Clone, Debug, PartialEq, Eq)]
struct WorktreeOptionItem {
    name: String,
    is_custom: bool,
}

impl WorktreeOptionItem {
    fn candidate(name: String) -> Self {
        Self {
            name,
            is_custom: false,
        }
    }

    fn custom(name: String) -> Self {
        Self {
            name,
            is_custom: true,
        }
    }
}

impl SearchableListItem for WorktreeOptionItem {
    type Value = String;

    fn title(&self) -> SharedString {
        SharedString::from(self.name.clone())
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        if !self.is_custom {
            return div().child(self.name.clone()).into_any_element();
        }
        h_flex()
            .id("wt-create-name-custom")
            .test_support()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(format!("使用新名称「{}」", self.name))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(cx.theme().muted_foreground)
                    .child("回车采用"),
            )
            .into_any_element()
    }

    fn value(&self) -> &String {
        &self.name
    }

    fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty() || self.name.to_lowercase().contains(&query)
    }
}

struct WorktreeNameDelegate {
    candidates: Vec<WorktreeOptionItem>,
    filtered: Vec<WorktreeOptionItem>,
}

impl WorktreeNameDelegate {
    fn new(names: &[String]) -> Self {
        let candidates = worktree_option_items(names);
        Self {
            filtered: candidates.clone(),
            candidates,
        }
    }

    fn apply_filter(&mut self, query: &str) {
        let trimmed = query.trim();
        self.filtered = self
            .candidates
            .iter()
            .filter(|item| item.matches(trimmed))
            .cloned()
            .collect();
        if !trimmed.is_empty() && !self.candidates.iter().any(|item| item.name == trimmed) {
            self.filtered
                .push(WorktreeOptionItem::custom(trimmed.to_owned()));
        }
    }
}

impl SearchableListDelegate for WorktreeNameDelegate {
    type Item = WorktreeOptionItem;

    fn items_count(&self, _: usize) -> usize {
        self.filtered.len()
    }

    fn item(&self, ix: IndexPath) -> Option<&Self::Item> {
        self.filtered.get(ix.row)
    }

    fn position<V>(&self, value: &V) -> Option<IndexPath>
    where
        Self::Item: SearchableListItem<Value = V>,
        V: PartialEq,
    {
        self.filtered
            .iter()
            .position(|item| item.value() == value)
            .map(|row| IndexPath::default().row(row))
    }

    fn perform_search(&mut self, query: &str, _: &mut Window, _: &mut App) -> Task<()> {
        self.apply_filter(query);
        Task::ready(())
    }
}

fn worktree_option_items(names: &[String]) -> Vec<WorktreeOptionItem> {
    names
        .iter()
        .map(|name| WorktreeOptionItem::candidate(name.clone()))
        .collect()
}

fn field_label(text: &'static str) -> impl IntoElement {
    div()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .child(text)
}
#[must_use]
fn block_index(block: OverviewBlock) -> usize {
    match block {
        OverviewBlock::Decisions => 2,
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
    IgnoreDispatch {
        attempt_id: String,
        title: String,
    },
    ToPendingDispatch {
        attempt_id: String,
        title: String,
    },
    InterruptDispatch {
        attempt_id: String,
        title: String,
    },
    TransitionSpec {
        slug: String,
        to: SpecStatus,
        note: String,
    },
}

fn simple_task_outcome(
    action: &'static str,
    done_prefix: &'static str,
    title: &str,
    result: Result<(), WriteFailure>,
) -> DecisionWriteOutcome {
    match result {
        Ok(()) => DecisionWriteOutcome::Done {
            toast: format!("{done_prefix} {title}"),
            reload_specs: false,
            spec_slug: None,
        },
        Err(failure) => DecisionWriteOutcome::Failed { action, failure },
    }
}

/// 写径结算：成功只带 toast 文案（结果走 toast，不落报告行），失败带动作名与 typed 失败。
enum DecisionWriteOutcome {
    Done {
        toast: String,
        reload_specs: bool,
        spec_slug: Option<String>,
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
        DecisionAction::CheckAc { .. } | DecisionAction::Review { .. } => None,
        DecisionAction::Accept { slug } => Some(DecisionActionKey::new("dec-accept", slug)),
        DecisionAction::Reject { slug } => Some(DecisionActionKey::new("dec-reject", slug)),
        DecisionAction::DeriveFix
        | DecisionAction::Interrupt
        | DecisionAction::IgnoreDispatch
        | DecisionAction::ToPendingDispatch
        | DecisionAction::InterruptDispatch => Some(DecisionActionKey::new(
            decision_write_stem(action),
            &item.key,
        )),
    }
}

#[must_use]
fn decision_write_stem(action: &DecisionAction) -> &'static str {
    match action {
        DecisionAction::DeriveFix => "dec-fix",
        DecisionAction::Interrupt | DecisionAction::InterruptDispatch => "dec-interrupt",
        DecisionAction::IgnoreDispatch => "dec-ignore",
        DecisionAction::ToPendingDispatch => "dec-to-pending",
        DecisionAction::Accept { .. } => "dec-accept",
        DecisionAction::Reject { .. } => "dec-reject",
        DecisionAction::CheckAc { .. } => "dec-check-ac",
        DecisionAction::Review { .. } => "dec-review",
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
            Self::Interrupt { task_id, .. }
            | Self::InterruptDispatch {
                attempt_id: task_id,
                ..
            } => DecisionActionKey::new("dec-interrupt", task_id),
            Self::IgnoreDispatch { attempt_id, .. } => {
                DecisionActionKey::new("dec-ignore", attempt_id)
            }
            Self::ToPendingDispatch { attempt_id, .. } => {
                DecisionActionKey::new("dec-to-pending", attempt_id)
            }
            Self::TransitionSpec { slug, .. } => DecisionActionKey::new("spec-transition", slug),
        }
    }

    /// 后台写径落点：只经 `DecisionWrite` 缝触碰内核，结果折成结算值。
    fn run(self, write: &dyn DecisionWrite, project_key: &str) -> DecisionWriteOutcome {
        match self {
            Self::Accept { slug, title } => match write.accept_spec(project_key, &slug) {
                Ok(()) => DecisionWriteOutcome::Done {
                    toast: format!("已验收通过 {title}"),
                    reload_specs: true,
                    spec_slug: Some(slug),
                },
                Err(failure) => DecisionWriteOutcome::Failed {
                    action: "验收通过",
                    failure,
                },
            },
            Self::Reject { slug, note } => match write.reject_spec(project_key, &slug, &note) {
                Ok(()) => DecisionWriteOutcome::Done {
                    toast: format!("已打回 {slug}"),
                    reload_specs: true,
                    spec_slug: Some(slug),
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
                        spec_slug: None,
                    },
                    Err(failure) => DecisionWriteOutcome::Failed {
                        action: "派生修复卡",
                        failure,
                    },
                }
            }
            Self::Interrupt { task_id, title } => simple_task_outcome(
                "转中断",
                "已转中断",
                &title,
                write.interrupt_task(project_key, &task_id, "待裁决：转中断"),
            ),
            Self::IgnoreDispatch { attempt_id, title } => simple_task_outcome(
                "忽略",
                "已忽略",
                &title,
                write.ignore_undelivered(project_key, &attempt_id),
            ),
            Self::ToPendingDispatch { attempt_id, title } => simple_task_outcome(
                "转待处理",
                "已转待处理",
                &title,
                write.requeue_undelivered(project_key, &attempt_id),
            ),
            Self::InterruptDispatch { attempt_id, title } => simple_task_outcome(
                "转中断",
                "已转中断",
                &title,
                write.interrupt_undelivered(project_key, &attempt_id),
            ),
            Self::TransitionSpec { slug, to, note } => {
                match write.transition_spec(project_key, &slug, to, &note) {
                    Ok(()) => DecisionWriteOutcome::Done {
                        toast: format!("已流转 {slug} → {}", to.label()),
                        reload_specs: true,
                        spec_slug: Some(slug),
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

/// 区块首装载标记：区分「装载中」（骨架）与「确实为空」（空态）。
/// 空态只在确实没数据时出场。置位随各 reload 收敛（成功或失败都算装载完成）。
#[expect(
    clippy::struct_excessive_bools,
    reason = "七个区块的首装载标记语义平铺，位打包反而不可读"
)]
#[derive(Debug, Default, Clone, Copy)]
struct BlockLoaded {
    decisions: bool,
    schedule: bool,
    workers: bool,
    attempts: bool,
    timeline: bool,
    audit: bool,
    specs: bool,
    bugs: bool,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "概览页各区块展开态与防重入标志各自独立"
)]
pub struct OverviewPage {
    _escape_filter: crate::shell::EscapeExitGuard,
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
    schedule_write: Option<SharedScheduleWrite>,
    schedule: ProjectScheduleView,
    schedule_failure: Option<LoadFailure>,
    schedule_history_expanded: bool,
    schedule_inflight: bool,
    /// KPI 读面缓存；None 渲染 Skeleton。
    kpi: Option<KpiCounts>,
    /// 各读面区块失败槽：Some 渲染「读取失败，请重试」兜底态，与空态互斥。
    kpi_failure: Option<LoadFailure>,
    /// 各区块首装载标记：装载中出骨架，不落空态。
    loaded: BlockLoaded,
    /// 待裁决行缓存。
    decisions: Vec<DecisionItem>,
    decisions_failure: Option<LoadFailure>,
    first_roadmap: Option<String>,
    /// 挂载期 `project_tree` 结果缓存：首条 Roadmap 派生复用同源，不重复调用读面。
    tree: Option<Arc<forge_dispatch::studio_read::ProjectTree>>,
    /// 规格进度里程碑筛选游标（KPI 格 2 的筛选态来源）。
    spec_milestone_filter: Option<String>,
    completed_specs_expanded: bool,
    /// 规格进度卡缓存（内核分页一页，读模型排序：未完成在前）。
    spec_cards: Vec<SpecCard>,
    spec_total: u64,
    spec_pager: PagerState,
    specs_failure: Option<LoadFailure>,
    /// 待修复 Bug 卡缓存（open 前 3 + 全量计数，经 OpenBugSource 装配缝）。
    bug_rows: Vec<BugTopRow>,
    bug_total: u64,
    bug_predecessors: std::collections::HashMap<String, BugPredecessor>,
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
    create_wt_dialog_open: Rc<Cell<bool>>,
    schedule_spec_dialog_open: Rc<Cell<bool>>,
    schedule_stop_dialog_open: Rc<Cell<bool>>,
    schedule_stop_dialog_state: Option<Entity<ScheduleStopDialogState>>,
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
    /// Roadmap：复用挂载期树结果，不重复调用 `project_tree`。
    pub fn reload_overview(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = Arc::clone(&self.read_source);
        let tree = self.tree.clone();
        let project_key = self.project_key.clone();
        let task = cx.background_spawn(async move {
            let loaded = source.kpi(&project_key);
            let first_roadmap = tree.as_deref().and_then(overview_data::first_roadmap_of);
            (loaded, first_roadmap)
        });
        cx.spawn(async move |_, cx| {
            let (loaded, first_roadmap) = task.await;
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
    pub fn schedule(&self) -> &ProjectScheduleView {
        &self.schedule
    }

    #[must_use]
    pub fn bug_detail(&self) -> Option<&forge_dispatch::studio_read::GetBugResponse> {
        self.bug_detail.as_deref()
    }

    #[must_use]
    pub fn commit_open_request(&self) -> Option<&str> {
        self.commit_open_request.as_deref()
    }

    pub fn request_commit_detail(
        &mut self,
        commit_hash: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_open_request = Some(commit_hash.to_owned());
        let reader = Arc::clone(&self.reader);
        let project_key = self.project_key.clone();
        self.commit_host.open_with_loader(
            commit_hash,
            move || crate::studio_read::commit_read_deps_with_reader(&reader, &project_key),
            window,
            cx,
        );
        cx.notify();
    }

    /// 提交详情弹窗实体。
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

    /// 工人分段装配：`active_workers` 一次调用，UI 层分页。
    pub fn reload_workers(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = Arc::clone(&self.read_source);
        let project_key = self.project_key.clone();
        let task = cx.background_spawn(async move { source.workers(&project_key) });
        cx.spawn(async move |_, cx| {
            let loaded = task.await;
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

    /// 尝试分段装配：`list_attempts` 一次一页。
    pub fn reload_attempts(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = Arc::clone(&self.read_source);
        let project_key = self.project_key.clone();
        let offset = pager_window(&self.attempt_pager).offset;
        let task = cx.background_spawn(async move { source.attempt_page(&project_key, offset) });
        cx.spawn(async move |_, cx| {
            let loaded = task.await;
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

    /// 时间线分段装配：三源归并一页。
    pub fn reload_timeline(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = self.timeline_source.clone();
        let project_key = self.project_key.clone();
        let offset = pager_window(&self.timeline_pager).offset;
        let task = cx
            .background_spawn(async move { timeline_source_loaded(source, &project_key, offset) });
        cx.spawn(async move |_, cx| {
            let loaded = task.await;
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

    /// 审计分段装配：两源一页。
    pub fn reload_audit(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = self.timeline_source.clone();
        let project_key = self.project_key.clone();
        let offset = pager_window(&self.audit_pager).offset;
        let task =
            cx.background_spawn(async move { audit_source_loaded(source, &project_key, offset) });
        cx.spawn(async move |_, cx| {
            let loaded = task.await;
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

    pub fn reload_schedule(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = Arc::clone(&self.read_source);
        let project_key = self.project_key.clone();
        let task = cx.background_spawn(async move { source.schedule(&project_key) });
        cx.spawn(async move |_, cx| {
            let loaded = task.await;
            page.update(cx, |page, cx| {
                if let Some(loaded) =
                    overview_data::settle_result(&mut page.schedule_failure, loaded)
                {
                    page.schedule = loaded;
                } else {
                    page.schedule = ProjectScheduleView::default();
                }
                page.loaded.schedule = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 规格进度卡装配：`spec_cards` 一次一页，读模型排序与分页。
    pub fn reload_specs(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = Arc::clone(&self.read_source);
        let project_key = self.project_key.clone();
        let milestone = self.spec_milestone_filter.clone();
        let offset = pager_window(&self.spec_pager).offset;
        let task = cx.background_spawn(async move {
            source.spec_page(&project_key, milestone.as_deref(), offset)
        });
        cx.spawn(async move |_, cx| {
            let loaded = task.await;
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

    /// 待修复 Bug 卡装配：`list_bugs(status=open) limit 3`。
    pub fn reload_bugs(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = self.bug_source.clone();
        let reader = Arc::clone(&self.reader);
        let project_key = self.project_key.clone();
        let task = cx.background_spawn(async move {
            let loaded = bug_source_loaded(source, &project_key);
            let predecessors = match &loaded {
                Ok(page_data) => {
                    let ids = page_data
                        .rows
                        .iter()
                        .filter_map(|row| row.previous.clone())
                        .collect::<Vec<_>>();
                    load_predecessors(&reader, ids)
                }
                Err(_) => std::collections::HashMap::new(),
            };
            (loaded, predecessors)
        });
        cx.spawn(async move |_, cx| {
            let (loaded, predecessors) = task.await;
            page.update(cx, |page, cx| {
                if let Some(loaded) = overview_data::settle_result(&mut page.bugs_failure, loaded) {
                    let hashes = loaded
                        .rows
                        .iter()
                        .filter_map(|bug| bug.commit_hash.clone())
                        .collect::<Vec<_>>();
                    crate::common::commit_cache::CommitMetaCache::prewarm(
                        &page.project_key,
                        hashes,
                        cx,
                    );
                    page.bug_rows = loaded.rows;
                    page.bug_total = loaded.total;
                    page.bug_predecessors = predecessors;
                } else {
                    page.bug_rows.clear();
                    page.bug_total = 0;
                    page.bug_predecessors.clear();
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
        let reader = Arc::clone(&self.reader);
        let project_key = self.project_key.clone();
        let project_name = self.project_name.clone().unwrap_or_default();
        let task = cx.background_spawn(async move {
            let forge_home = crate::catalog::forge_home();
            let doc_root = reader
                .project_paths(&forge_dispatch::studio_read::ProjectInput {
                    project_key: project_key.clone(),
                })
                .ok()
                .flatten()
                .map_or_default(|paths| {
                    crate::studio_read::doc_root_of(Path::new(&paths.forge_dir))
                });
            let worktrees =
                forge_project::list_worktree_entries(&forge_infra::ports::SystemRunner, &doc_root);
            config::load_project_config(
                &forge_home,
                &doc_root,
                &project_key,
                &project_name,
                worktrees,
            )
        });
        cx.spawn(async move |_, cx| {
            let loaded = task.await;
            page.update(cx, |page, cx| {
                page.config = Some(loaded);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn open_create_schedule_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = ScheduleSpecDialogMode::Create {
            has_open_chains: !self.schedule.open.is_empty(),
        };
        self.open_schedule_spec_dialog(&mode, window, cx);
    }

    pub fn open_append_schedule_dialog(
        &mut self,
        chain_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = ScheduleSpecDialogMode::Append {
            chain_id: chain_id.to_owned(),
        };
        self.open_schedule_spec_dialog(&mode, window, cx);
    }

    pub fn open_stop_schedule_dialog(
        &mut self,
        chain_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.schedule_inflight || self.schedule_stop_dialog_open.get() {
            return;
        }
        let Some(chain) = self
            .schedule
            .open
            .iter()
            .find(|c| c.chain_id == chain_id)
            .cloned()
        else {
            return;
        };
        self.schedule_stop_dialog_open.set(true);
        let dialog_state = cx.new(|cx| ScheduleStopDialogState::new(chain, window, cx));
        self.schedule_stop_dialog_state = Some(dialog_state.clone());
        let page = cx.entity().downgrade();
        let flag = Rc::clone(&self.schedule_stop_dialog_open);
        window.open_dialog(cx, move |dialog, _, cx| {
            let inflight = page
                .upgrade()
                .is_some_and(|entity| entity.read(cx).schedule_inflight);
            build_schedule_stop_dialog(dialog, &dialog_state, &page, &flag, inflight, cx)
        });
    }

    fn open_schedule_spec_dialog(
        &mut self,
        mode: &ScheduleSpecDialogMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.schedule_inflight || self.schedule_spec_dialog_open.get() {
            return;
        }
        self.schedule_spec_dialog_open.set(true);
        let dialog_state = cx.new(|cx| ScheduleSpecDialogState::new(mode.clone(), window, cx));
        let page = cx.entity().downgrade();
        let flag = Rc::clone(&self.schedule_spec_dialog_open);
        let state_for_dialog = dialog_state.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let inflight = page
                .upgrade()
                .is_some_and(|entity| entity.read(cx).schedule_inflight);
            build_schedule_spec_dialog(dialog, &state_for_dialog, &page, &flag, inflight, cx)
        });

        let source = Arc::clone(&self.read_source);
        let project_key = self.project_key.clone();
        let page = cx.entity().downgrade();
        let target_chain_id = match mode {
            ScheduleSpecDialogMode::Create { .. } => None,
            ScheduleSpecDialogMode::Append { chain_id } => Some(chain_id.clone()),
        };
        let task = cx.background_spawn(async move { source.schedulable_specs(&project_key) });
        cx.spawn(async move |_, cx| {
            let loaded = task.await;
            let open_schedules = page
                .update(cx, |page, _| page.schedule.open.clone())
                .unwrap_or_default();
            dialog_state.update(cx, |state, cx| {
                state.loading = false;
                match loaded {
                    Ok(raw) => {
                        state.candidates = overview_data::filter_schedulable_specs(
                            &raw,
                            &open_schedules,
                            target_chain_id.as_deref(),
                        );
                        state.load_failure = None;
                    }
                    Err(failure) => {
                        state.candidates.clear();
                        state.load_failure = Some(failure);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn run_schedule_write<F>(
        &mut self,
        success_message: String,
        action_label: &'static str,
        op: F,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) where
        F: FnOnce(&dyn ScheduleWrite, &str) -> Result<(), WriteFailure> + Send + 'static,
    {
        if self.schedule_inflight {
            return;
        }
        let Some(writer) = self.schedule_write.as_ref().map(Arc::clone) else {
            return;
        };
        self.schedule_inflight = true;
        cx.notify();
        let project_key = self.project_key.clone();
        let page = cx.entity().downgrade();
        let window_handle = window.window_handle();
        let task = cx.background_spawn(async move { op(writer.as_ref(), &project_key) });
        cx.spawn(async move |_, cx| {
            let result = task.await;
            let _ = page.update(cx, |page, cx| {
                page.schedule_inflight = false;
                if result.is_ok() {
                    page.reload_schedule(cx);
                }
                cx.notify();
            });
            let _ = cx.update_window(window_handle, |_, window, cx| match result {
                Ok(()) => {
                    window.push_notification(Notification::success(success_message), cx);
                }
                Err(failure) => {
                    window.push_notification(
                        Notification::error(format!("{action_label}失败：{failure}"))
                            .autohide(false),
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    fn submit_schedule_spec_dialog(
        &mut self,
        mode: ScheduleSpecDialogMode,
        slugs: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if slugs.is_empty() {
            return;
        }
        let count = slugs.len();
        let (success_message, action_label) = match &mode {
            ScheduleSpecDialogMode::Create { .. } => {
                (format!("已创建执行队列（{count} 项）"), "创建队列")
            }
            ScheduleSpecDialogMode::Append { chain_id } => (
                format!("已将 {count} 项加入队列 #{}", short_id(chain_id)),
                "加入队列",
            ),
        };
        self.run_schedule_write(
            success_message,
            action_label,
            move |writer, project_key| match &mode {
                ScheduleSpecDialogMode::Create { .. } => writer.create_chain(project_key, &slugs),
                ScheduleSpecDialogMode::Append { chain_id } => {
                    writer.update_chain(project_key, chain_id, &slugs, &[])
                }
            },
            window,
            cx,
        );
    }

    fn reorder_schedule_node_by_move(
        &mut self,
        chain_id: &str,
        slug: &str,
        direction: ReorderDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chain) = self.schedule.open.iter().find(|c| c.chain_id == chain_id) else {
            return;
        };
        let Some(new_slugs) = overview_data::reorder_pending_by_move(&chain.nodes, slug, direction)
        else {
            return;
        };
        let chain_id = chain_id.to_owned();
        self.run_schedule_write(
            "已调整执行队列顺序".to_owned(),
            "调整队列顺序",
            move |writer, project_key| writer.reorder_chain(project_key, &chain_id, &new_slugs),
            window,
            cx,
        );
    }

    fn reorder_schedule_node_by_drop(
        &mut self,
        chain_id: &str,
        dragged_slug: &str,
        target_slug: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chain) = self.schedule.open.iter().find(|c| c.chain_id == chain_id) else {
            return;
        };
        let Some(new_slugs) =
            overview_data::reorder_pending_by_drop(&chain.nodes, dragged_slug, target_slug)
        else {
            return;
        };
        let chain_id = chain_id.to_owned();
        self.run_schedule_write(
            "已调整执行队列顺序".to_owned(),
            "调整队列顺序",
            move |writer, project_key| writer.reorder_chain(project_key, &chain_id, &new_slugs),
            window,
            cx,
        );
    }

    fn remove_schedule_node(
        &mut self,
        chain_id: &str,
        slug: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chain) = self.schedule.open.iter().find(|c| c.chain_id == chain_id) else {
            return;
        };
        if chain.nodes.len() <= 1 {
            return;
        }
        let auto_closes = chain.nodes.iter().filter(|n| !n.done).count() == 1
            && chain.nodes.iter().any(|n| !n.done && n.slug == slug);
        let success_message = if auto_closes {
            format!("已移出 {slug}，该队列已自动完成并归入历史")
        } else {
            format!("已从执行队列移出 {slug}")
        };
        let chain_id = chain_id.to_owned();
        let slug = slug.to_owned();
        self.run_schedule_write(
            success_message,
            "移出规格",
            move |writer, project_key| writer.update_chain(project_key, &chain_id, &[], &[slug]),
            window,
            cx,
        );
    }

    fn stop_schedule_chain(
        &mut self,
        chain_id: &str,
        reason: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reason_trimmed = reason.trim().to_owned();
        if reason_trimmed.is_empty() {
            return;
        }
        let chain_id = chain_id.to_owned();
        let success_message = format!("已停止执行队列 #{}", short_id(&chain_id));
        self.run_schedule_write(
            success_message,
            "停止队列",
            move |writer, project_key| writer.stop_chain(project_key, &chain_id, &reason_trimmed),
            window,
            cx,
        );
    }

    pub fn open_create_worktree_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.create_wt_dialog_open.get() {
            return;
        }
        let Some(project_root) = self.config.as_ref().map(|cfg| cfg.project_root.clone()) else {
            return;
        };
        self.create_wt_dialog_open.set(true);
        let (name_state, from_state) = Self::show_create_worktree_dialog(
            &project_root,
            &self.create_wt_dialog_open,
            window,
            cx,
        );
        let window_handle = window.window_handle();
        let probe_root = project_root;
        cx.spawn(async move |_, cx| {
            let inputs = cx
                .background_spawn(async move {
                    probe_completion_inputs(
                        &probe_root,
                        &WorktreeDeps {
                            runner: &forge_infra::ports::SystemRunner,
                            canonicalize: &forge_infra::ports::FsCanonicalize,
                        },
                    )
                })
                .await;
            let Some(inputs) = inputs else {
                return;
            };
            let name_candidates = collect_candidates(&inputs, CompletionRole::CreateName);
            let branch_candidates = collect_candidates(&inputs, CompletionRole::BranchRef);
            let _ = cx.update_window(window_handle, |_, window, cx| {
                name_state.update(cx, |state, cx| {
                    let query = state.query(cx);
                    let mut delegate = WorktreeNameDelegate::new(&name_candidates);
                    delegate.apply_filter(&query);
                    state.set_items(delegate, window, cx);
                });
                from_state.update(cx, |state, cx| {
                    state.set_items(
                        SearchableVec::new(worktree_option_items(&branch_candidates)),
                        window,
                        cx,
                    );
                });
            });
        })
        .detach();
    }

    fn show_create_worktree_dialog(
        project_root: &Path,
        open_flag: &Rc<Cell<bool>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (
        Entity<ComboboxState<WorktreeNameDelegate>>,
        Entity<SelectState<SearchableVec<WorktreeOptionItem>>>,
    ) {
        let name_state = cx.new(|cx| {
            ComboboxState::new(WorktreeNameDelegate::new(&[]), Vec::new(), window, cx)
                .searchable(true)
        });
        let from_state = cx.new(|cx| {
            SelectState::new(SearchableVec::new(Vec::new()), None, window, cx).searchable(true)
        });
        let name_out = name_state.clone();
        let from_out = from_state.clone();
        let page = cx.entity().downgrade();
        let root_for_ok = project_root.to_path_buf();
        let flag = Rc::clone(open_flag);
        window.open_dialog(cx, move |dialog, _, cx| {
            let name_for_ok = name_state.clone();
            let from_for_ok = from_state.clone();
            let page_for_ok = page.clone();
            let root_for_ok = root_for_ok.clone();
            let flag = Rc::clone(&flag);
            let name_combobox = Self::worktree_name_combobox(&name_state);
            dialog
                .title("新建 Worktree")
                .w(px(440.))
                .on_close(move |_, _, _| flag.set(false))
                .child(
                    v_flex()
                        .gap_3()
                        .child(field_label("名称 / 分支名"))
                        .child(name_combobox)
                        .child(field_label("基线分支（可选，留空取当前 HEAD）"))
                        .child(
                            Select::new(&from_state)
                                .id("wt-create-from")
                                .small()
                                .w_full()
                                .menu_width(px(400.))
                                .placeholder("当前 HEAD")
                                .search_placeholder("搜索分支")
                                .cleanable(true),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(cx.theme().muted_foreground)
                                .child("目录将自动创建在 .forge/worktrees/<名称> 下。"),
                        ),
                )
                .footer(widgets::dialog_footer_buttons(
                    "wt-create-cancel",
                    "wt-create-confirm",
                    "创建",
                    gpui_kit::component::button::ButtonVariants::primary,
                    move |_, window, cx| {
                        let name = name_for_ok
                            .read(cx)
                            .selected_value()
                            .or_else(|| {
                                let query = name_for_ok.read(cx).query(cx).to_string();
                                (!query.trim().is_empty()).then_some(query)
                            })
                            .unwrap_or_default();
                        let name = name.trim().to_owned();
                        if name.is_empty() {
                            window
                                .push_notification(Notification::error("请输入 Worktree 名称"), cx);
                            return;
                        }
                        let from = from_for_ok.read(cx).selected_value().cloned();
                        let _ = page_for_ok.update(cx, |_, cx| {
                            Self::spawn_create_worktree(
                                root_for_ok.clone(),
                                name.clone(),
                                from,
                                window,
                                cx,
                            );
                        });
                    },
                ))
        });
        (name_out, from_out)
    }
    fn worktree_name_combobox(
        name_state: &Entity<ComboboxState<WorktreeNameDelegate>>,
    ) -> impl IntoElement {
        div().id("wt-create-name").test_support().child(
            Combobox::new(name_state)
                .w_full()
                .menu_width(px(400.))
                .placeholder("选择候选，或输入新名称")
                .search_placeholder("搜索候选，或输入新名称后回车采用")
                .cleanable(true)
                .empty(|_, cx| {
                    div()
                        .id("wt-create-name-empty")
                        .test_support()
                        .text_size(px(12.))
                        .text_color(cx.theme().muted_foreground)
                        .child("暂无候选：输入新名称后按回车采用")
                }),
        )
    }

    fn spawn_create_worktree(
        project_root: std::path::PathBuf,
        name: String,
        from: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let window_handle = window.window_handle();
        let page = cx.entity().downgrade();
        let task = cx.background_spawn(async move {
            let deps = WorktreeDeps {
                runner: &forge_infra::ports::SystemRunner,
                canonicalize: &forge_infra::ports::FsCanonicalize,
            };
            let req = forge_infra::worktree::CreateRequest {
                cwd: &project_root,
                name: &name,
                branch: Some(&name),
                path: None,
                worktrees_root: None,
                from: from.as_deref(),
                includes: &[],
            };
            forge_infra::worktree::create(&deps, &req).map(|outcome| outcome.path)
        });
        cx.spawn(async move |_, cx| {
            let result = task.await;
            let _ = cx.update_window(window_handle, |_, window, cx| match result {
                Ok(path) => {
                    window.push_notification(
                        Notification::success(format!("已创建 Worktree：{}", path.display())),
                        cx,
                    );
                    let _ = page.update(cx, OverviewPage::reload_config);
                }
                Err(err) => {
                    window.push_notification(
                        Notification::error(format!("创建 Worktree 失败：{err}")).autohide(false),
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    pub fn request_remove_worktree(
        &mut self,
        wt: forge_project::WorktreeEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project_root) = self.config.as_ref().map(|cfg| cfg.project_root.clone()) else {
            return;
        };
        if wt.prunable || !wt.dirty {
            Self::spawn_remove_worktree(project_root, wt.path, false, wt.prunable, window, cx);
            return;
        }
        let page = cx.entity().downgrade();
        let path = wt.path.clone();
        let branch = wt.branch.unwrap_or_else(|| "detached".to_owned());
        window.open_dialog(cx, move |dialog, _, cx| {
            let page_for_ok = page.clone();
            let root_for_ok = project_root.clone();
            let path_for_ok = path.clone();
            dialog
                .title("确认强制删除 Worktree")
                .w(px(440.))
                .child(
                    v_flex()
                        .gap_2()
                        .child(div().text_size(px(13.)).child(format!(
                            "Worktree（{branch}）存在未提交改动，强制删除将丢弃这些改动："
                        )))
                        .child(
                            div()
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_size(px(11.5))
                                .text_color(cx.theme().muted_foreground)
                                .child(path.clone()),
                        ),
                )
                .footer(widgets::dialog_footer_buttons(
                    "wt-remove-cancel",
                    "wt-remove-confirm",
                    "强制删除",
                    gpui_kit::component::button::ButtonVariants::danger,
                    move |_, window, cx| {
                        let _ = page_for_ok.update(cx, |_, cx| {
                            Self::spawn_remove_worktree(
                                root_for_ok.clone(),
                                path_for_ok.clone(),
                                true,
                                false,
                                window,
                                cx,
                            );
                        });
                    },
                ))
        });
    }

    fn spawn_remove_worktree(
        project_root: std::path::PathBuf,
        target: String,
        force: bool,
        prunable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let window_handle = window.window_handle();
        let page = cx.entity().downgrade();
        let task = cx.background_spawn(async move {
            let deps = WorktreeDeps {
                runner: &forge_infra::ports::SystemRunner,
                canonicalize: &forge_infra::ports::FsCanonicalize,
            };
            let req = forge_infra::worktree::RemoveRequest {
                cwd: &project_root,
                target: &target,
                worktrees_root: None,
                force,
                delete_branch: false,
            };
            forge_infra::worktree::remove(&deps, &req)
        });
        cx.spawn(async move |_, cx| {
            let result = task.await;
            let _ = cx.update_window(window_handle, |_, window, cx| match result {
                Ok(_) => {
                    let msg = if prunable {
                        "已清理失效 Worktree"
                    } else {
                        "已删除 Worktree"
                    };
                    window.push_notification(Notification::success(msg), cx);
                    let _ = page.update(cx, OverviewPage::reload_config);
                }
                Err(err) => {
                    window.push_notification(
                        Notification::error(format!("操作 Worktree 失败：{err}")).autohide(false),
                        cx,
                    );
                }
            });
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
        let task = cx.background_spawn(async move { source.worker_detail(&session_id) });
        cx.spawn(async move |_, cx| {
            let loaded = task.await;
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

    /// 待裁决读面装配：`pending_decisions` 一次聚合。
    pub fn reload_decisions(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let source = Arc::clone(&self.decisions_source);
        let project_key = self.project_key.clone();
        let task = cx.background_spawn(async move {
            overview_data::load_decisions(source.as_ref(), &project_key)
        });
        cx.spawn(async move |_, cx| {
            let loaded = task.await;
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
    fn after_decision_write(&mut self, spec_slug: Option<String>, cx: &mut Context<Self>) {
        match spec_slug {
            Some(slug) => cx.emit(ShellStatus::SpecDetailCard { slug }),
            None => cx.emit(ShellStatus::Pending),
        }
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
                spec_slug,
            } => {
                window.push_notification(Notification::success(toast), cx);
                self.after_decision_write(spec_slug, cx);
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

    pub(crate) fn invalidate_bug(&mut self, bug_id: &str, cx: &mut Context<Self>) {
        self.bug_cache.invalidate(&bug_id.to_owned());
        self.reload_bugs(cx);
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

    pub(crate) fn open_bug_transition_dialog(
        &self,
        bug_id: &str,
        summary: &str,
        current_status: forge_project::BugStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let write = self.decision_write.clone();
        let project_key = self.project_key.clone();
        let bug_id = bug_id.to_owned();
        let page = cx.entity().downgrade();
        let data = crate::common::dialogs::BugTransitionDialogData {
            summary: SharedString::from(summary.to_owned()),
            current_status,
            on_confirm: Rc::new(move |choice, window, cx| {
                crate::common::dialog_stack::clear_in(cx);
                window.close_dialog(cx);
                let Some(write) = write.as_ref() else {
                    return;
                };
                let write = Arc::clone(write);
                let project_key = project_key.clone();
                let bug_id = bug_id.clone();
                let page = page.clone();
                let outcome = match choice {
                    crate::common::dialogs::BugTransitionChoice::Fixed {
                        commit_hash,
                        fix_approach,
                    } => crate::studio_read::BugTransitionOutcome::Fixed {
                        commit_hash,
                        fix_approach,
                    },
                    crate::common::dialogs::BugTransitionChoice::Unresolved { reason } => {
                        crate::studio_read::BugTransitionOutcome::Unresolved { reason }
                    }
                    crate::common::dialogs::BugTransitionChoice::Closed {
                        kind,
                        reason,
                        duplicate_of,
                    } => crate::studio_read::BugTransitionOutcome::Closed {
                        kind,
                        reason,
                        duplicate_of,
                    },
                };
                let task_bug_id = bug_id.clone();
                let task = cx.background_spawn(async move {
                    write.resolve_bug(&project_key, &task_bug_id, outcome)
                });
                window
                    .spawn(cx, async move |cx| {
                        let result = task.await;
                        let _ = page.update_in(cx, |page: &mut OverviewPage, window, cx| {
                            page.settle_bug_transition(result, &bug_id, window, cx);
                        });
                    })
                    .detach();
            }),
        };
        let state = crate::common::dialogs::BugTransitionDialogState::new(data, window, cx);
        window.open_dialog(cx, move |_, window, cx| {
            crate::common::dialogs::bug_transition_dialog(&state, window, cx)
        });
    }

    fn settle_bug_transition(
        &mut self,
        result: Result<(), WriteFailure>,
        bug_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                window.push_notification(Notification::success("已更新 Bug 状态"), cx);
                cx.emit(ShellStatus::Pending);
                self.bug_detail = None;
                self.invalidate_bug(bug_id, cx);
                self.reload_overview(cx);
            }
            Err(failure) => {
                window
                    .push_notification(Notification::error(format!("Bug 流转失败：{failure}")), cx);
            }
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
            let selection =
                matches!(event, OverviewEvent::OpenOpenBugsLedger).then(|| "open".to_owned());
            cx.emit(NavEvent { target, selection });
            return;
        }
        match event {
            OverviewEvent::ScrollTo(block) => {
                let index = block_index(*block);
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
            OverviewEvent::IgnoreDispatchDecision { key } => {
                let Some(row) = self.decision_row(key) else {
                    return;
                };
                let (title, attempt_id) = (row.title.clone(), row.key.clone());
                self.run_decision_write(DecisionWriteJob::IgnoreDispatch { attempt_id, title }, cx);
            }
            OverviewEvent::ToPendingDispatchDecision { key } => {
                let Some(row) = self.decision_row(key) else {
                    return;
                };
                let (title, attempt_id) = (row.title.clone(), row.key.clone());
                self.run_decision_write(
                    DecisionWriteJob::ToPendingDispatch { attempt_id, title },
                    cx,
                );
            }
            OverviewEvent::InterruptDispatchDecision { key } => {
                let Some(row) = self.decision_row(key) else {
                    return;
                };
                let (title, attempt_id) = (row.title.clone(), row.key.clone());
                self.run_decision_write(
                    DecisionWriteJob::InterruptDispatch { attempt_id, title },
                    cx,
                );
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
            OverviewEvent::TransitionRequested { .. }
            | OverviewEvent::OpenSpec { .. }
            | OverviewEvent::OpenRoadmap { .. }
            | OverviewEvent::OpenLedger
            | OverviewEvent::OpenOpenBugsLedger => {}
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
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let project_key = self.project_key.clone();
        let related = SharedString::from(format!("裁决项 {key} · {title}"));
        let paths = paths.to_vec();
        let task = cx.background_spawn(async move {
            let root = crate::studio_read::decision_doc_root(&project_key);
            paths
                .iter()
                .map(|rel| doc_file_of(&root, rel, &related))
                .collect::<Vec<DocFile>>()
        });
        cx.spawn(async move |page, cx| {
            let files = task.await;
            let _ = page.update_in(cx, |_, window, cx| {
                let state = DocSequenceState::new(
                    files,
                    |_, _, _| (),
                    crate::studio_read::decode_image_file,
                    cx,
                );
                window.open_dialog(cx, move |_, window, cx| {
                    doc_sequence_dialog(&state, window, cx)
                });
            });
        })
        .detach();
    }

    /// 打回 → 状态流转弹窗（awaiting_acceptance → in_progress，须填说明边）；
    /// 确认即关窗，写径进后台 Task（transition_write_guard 同口径）。
    fn open_reject_dialog(&self, slug: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.decision_write.is_none() {
            return;
        }
        let slug = slug.to_owned();
        let page = cx.entity().downgrade();
        let dialog_slug = slug.clone();
        let data = crate::pages::project::dialog_data::spec_reject_dialog(
            &dialog_slug,
            Rc::new(move |_, note, window, cx| {
                window.close_dialog(cx);
                let job = DecisionWriteJob::Reject {
                    slug: slug.clone(),
                    note: note.to_owned(),
                };
                let _ = page.update(cx, |page, cx| {
                    page.run_decision_write(job, cx);
                });
            }),
        );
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
        let dialog_slug = slug.clone();
        let data = crate::pages::project::dialog_data::spec_transition_dialog(
            &dialog_slug,
            status,
            edges,
            Rc::new(move |edge, note, window, cx| {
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
                let _ = page.update(cx, |page, cx| {
                    page.run_decision_write(job, cx);
                });
            }),
        );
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
                label: "活跃规格",
                value: kpi.active_specs.to_string().into(),
                tone: KpiTone::Green,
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
                tooltip: "点击打开 Bug 台账（待修复）",
                on_click: Some(dispatch(OverviewEvent::OpenOpenBugsLedger)),
            },
            KpiCell {
                id: "kpi-active",
                label: "正在执行的任务",
                value: format!("{}/{}", kpi.running_workers, kpi.max_slots).into(),
                tone: KpiTone::Green,
                active: false,
                tooltip: "正在执行的任务数 / 并发槽位上限",
                on_click: None,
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
    Schedule,
    Specs,
    Bugs,
}

impl FailureFace {
    const fn key(self) -> &'static str {
        match self {
            Self::Kpi => "kpi",
            Self::Decisions => "decisions",
            Self::Schedule => "schedule",
            Self::Specs => "specs",
            Self::Bugs => "bugs",
        }
    }

    fn clear(self, page: &mut OverviewPage) {
        let slot = match self {
            Self::Kpi => &mut page.kpi_failure,
            Self::Decisions => &mut page.decisions_failure,
            Self::Schedule => &mut page.schedule_failure,
            Self::Specs => &mut page.specs_failure,
            Self::Bugs => &mut page.bugs_failure,
        };
        *slot = None;
    }

    fn reload(self, page: &mut OverviewPage, cx: &mut Context<OverviewPage>) {
        match self {
            Self::Kpi => page.reload_overview(cx),
            Self::Decisions => page.reload_decisions(cx),
            Self::Schedule => page.reload_schedule(cx),
            Self::Specs => page.reload_specs(cx),
            Self::Bugs => page.reload_bugs(cx),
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

/// 待裁决卡体：行 = 阶段 pill + 标题 + 参考文件 chip + 动作组。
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
                .when_some(
                    item.reason
                        .as_deref()
                        .filter(|reason| !reason.trim().is_empty()),
                    |col, reason| {
                        col.child(
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "ov-dec-reason-{}",
                                    item.key
                                ))))
                                .test_support()
                                .text_size(px(11.5))
                                .text_color(theme.muted_foreground)
                                .child(SharedString::from(reason.to_owned())),
                        )
                    },
                )
                .child(decision_ref_chips(&weak, &key, &title_text, &refs)),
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

fn decision_ref_chips(
    weak: &WeakEntity<OverviewPage>,
    key: &str,
    title_text: &str,
    refs: &[String],
) -> AnyElement {
    h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(px(5.))
        .children(refs.iter().enumerate().map(|(ix, path)| {
            let weak = weak.clone();
            let key = key.to_owned();
            let title = title_text.to_owned();
            let paths = refs.to_vec();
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
        }))
        .into_any_element()
}

#[must_use]
fn decision_action_spec(action: &DecisionAction) -> (&'static str, &'static str) {
    match action {
        DecisionAction::CheckAc { .. } => ("dec-check-ac", "核对 AC"),
        DecisionAction::Review { .. } => ("dec-review", "评审流转…"),
        DecisionAction::Accept { .. } => ("dec-accept", "✓ 验收通过"),
        DecisionAction::Reject { .. } => ("dec-reject", "打回"),
        DecisionAction::DeriveFix => ("dec-fix", "手动派生修复卡"),
        DecisionAction::Interrupt | DecisionAction::InterruptDispatch => {
            ("dec-interrupt", "转中断")
        }
        DecisionAction::IgnoreDispatch => ("dec-ignore", "忽略"),
        DecisionAction::ToPendingDispatch => ("dec-to-pending", "转待处理"),
    }
}

#[must_use]
fn decision_action_tooltip(action: &DecisionAction) -> Option<&'static str> {
    match action {
        DecisionAction::IgnoreDispatch => Some("确认外部 Worker 正在执行，仅从待裁决移除此提示"),
        DecisionAction::ToPendingDispatch => Some("确认 Worker 未启动，将任务退回待处理并释放占用"),
        DecisionAction::InterruptDispatch => Some("中止本次尝试，将任务转为已中断"),
        _ => None,
    }
}

fn decision_action_button(
    page: &WeakEntity<OverviewPage>,
    item: &DecisionItem,
    action: &DecisionAction,
    inflight: &[DecisionActionKey],
    row_inflight: bool,
) -> AnyElement {
    let (stem, label) = decision_action_spec(action);
    let event = match action {
        DecisionAction::CheckAc { slug } => OverviewEvent::OpenSpec {
            slug: slug.clone(),
            view: SpecView::Evidence,
        },
        DecisionAction::Review { slug } | DecisionAction::Reject { slug } => {
            OverviewEvent::OpenTransitionDialog { slug: slug.clone() }
        }
        DecisionAction::Accept { slug } => OverviewEvent::AcceptDecision {
            key: item.key.clone(),
            slug: slug.clone(),
        },
        DecisionAction::DeriveFix => OverviewEvent::DeriveFix {
            key: item.key.clone(),
        },
        DecisionAction::Interrupt => OverviewEvent::InterruptDecision {
            key: item.key.clone(),
        },
        DecisionAction::IgnoreDispatch => OverviewEvent::IgnoreDispatchDecision {
            key: item.key.clone(),
        },
        DecisionAction::ToPendingDispatch => OverviewEvent::ToPendingDispatchDecision {
            key: item.key.clone(),
        },
        DecisionAction::InterruptDispatch => OverviewEvent::InterruptDispatchDecision {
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
    if let Some(tip) = decision_action_tooltip(action) {
        button = button.tooltip(tip);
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
        .when(!last, |row| row.border_b_1().border_color(theme.border))
        .child(body)
        .child(h_flex().flex_shrink_0().items_center().child(trailing));
    if let Some(on_click) = event.map(make_click).filter(|_| !body_click) {
        row = row
            .hover(|style| style.bg(head_surface()))
            .on_click(on_click);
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

fn schedule_card(cx: &App, page: &WeakEntity<OverviewPage>, state: &OverviewPage) -> AnyElement {
    if let Some(failure) = state.schedule_failure.as_ref() {
        return card(
            cx,
            "ov-schedule-card",
            card_title("执行队列"),
            false,
            [failure_row(cx, FailureFace::Schedule, failure, page)],
        );
    }
    if !state.loaded.schedule {
        return card(
            cx,
            "ov-schedule-card",
            card_title("执行队列"),
            false,
            [widgets::loading_skeleton("ov-schedule-skeleton", 2)],
        );
    }
    if state.schedule.open.is_empty() {
        return schedule_empty_card(cx, page, state);
    }

    let head = h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(
            h_flex()
                .items_center()
                .gap(px(8.))
                .child(card_title("执行队列"))
                .child(
                    div()
                        .id("ov-schedule-count")
                        .test_support()
                        .text_size(px(11.5))
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{} 条活跃", state.schedule.open.len())),
                ),
        )
        .child(
            Button::new("ov-schedule-create")
                .xsmall()
                .outline()
                .label("新建队列")
                .disabled(state.schedule_inflight)
                .on_click({
                    let page = page.clone();
                    move |_, window, cx| {
                        let _ = page.update(cx, |page, cx| {
                            page.open_create_schedule_dialog(window, cx);
                        });
                    }
                }),
        )
        .into_any_element();

    let chains = v_flex()
        .w_full()
        .p(px(10.))
        .gap(px(10.))
        .children(
            state
                .schedule
                .open
                .iter()
                .map(|chain| schedule_chain_card(cx, page, state, chain)),
        )
        .into_any_element();

    let mut body = vec![chains];
    if let Some(history) = schedule_history_section(cx, page, state) {
        body.push(history);
    }

    card(cx, "ov-schedule-card", head, false, body)
}

fn schedule_empty_card(
    cx: &App,
    page: &WeakEntity<OverviewPage>,
    state: &OverviewPage,
) -> AnyElement {
    let theme = cx.theme();
    v_flex()
        .id("ov-schedule-card")
        .test_support()
        .w_full()
        .flex_shrink_0()
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius_lg)
        .overflow_hidden()
        .child(
            h_flex()
                .id("ov-schedule-empty")
                .test_support()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .py(px(9.))
                .px(px(14.))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(8.))
                        .child(card_title("执行队列"))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(theme.muted_foreground)
                                .child("·"),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(theme.muted_foreground)
                                .test_text("未设置执行队列")
                                .child("未设置执行队列"),
                        ),
                )
                .child(
                    Button::new("ov-schedule-create")
                        .xsmall()
                        .outline()
                        .label("创建队列")
                        .disabled(state.schedule_inflight)
                        .on_click({
                            let page = page.clone();
                            move |_, window, cx| {
                                let _ = page.update(cx, |page, cx| {
                                    page.open_create_schedule_dialog(window, cx);
                                });
                            }
                        }),
                ),
        )
        .when_some(
            schedule_history_section(cx, page, state),
            gpui_kit::ParentElement::child,
        )
        .into_any_element()
}

fn schedule_history_section(
    cx: &App,
    page: &WeakEntity<OverviewPage>,
    state: &OverviewPage,
) -> Option<AnyElement> {
    if state.schedule.history.is_empty() {
        return None;
    }
    let theme = cx.theme();
    let expanded = state.schedule_history_expanded;
    let count = state.schedule.history.len();
    let chevron = if expanded {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    let label = format!("历史队列 ({count})");
    let toggle_page = page.clone();
    let toggle_row = h_flex()
        .id("ov-schedule-history-toggle")
        .test_support()
        .w_full()
        .items_center()
        .gap(px(6.))
        .py(px(7.))
        .px(px(14.))
        .text_size(px(11.5))
        .text_color(theme.muted_foreground)
        .cursor_pointer()
        .hover(|style| style.bg(head_surface()))
        .test_text(label.clone())
        .child(Icon::new(chevron).size_3())
        .child(label)
        .on_click(move |_, _, cx: &mut App| {
            toggle_page
                .update(cx, |page, cx| {
                    page.schedule_history_expanded = !page.schedule_history_expanded;
                    cx.notify();
                })
                .ok();
        });

    let total = state.schedule.history.len();
    let list = div()
        .w_full()
        .border_t_1()
        .border_color(theme.border)
        .child(scroll_cap(
            "ov-schedule-history-list",
            px(280.),
            state
                .schedule
                .history
                .iter()
                .enumerate()
                .map(|(ix, item)| schedule_history_row(cx, page, ix, item, ix + 1 == total)),
        ));

    Some(
        div()
            .w_full()
            .border_t_1()
            .border_color(theme.border)
            .child(
                Collapsible::new()
                    .open(expanded)
                    .child(toggle_row)
                    .content(list),
            )
            .into_any_element(),
    )
}

fn schedule_history_slug_pills(
    cx: &App,
    page: &WeakEntity<OverviewPage>,
    ix: usize,
    item: &ClosedScheduleSummary,
) -> Vec<AnyElement> {
    let theme = cx.theme();
    let done_set: HashSet<&str> = item.done.iter().map(String::as_str).collect();
    let mut slug_items = Vec::new();
    for (slug_ix, slug) in item.slugs.iter().enumerate() {
        if slug_ix > 0 {
            slug_items.push(
                div()
                    .text_color(theme.muted_foreground)
                    .child("→")
                    .into_any_element(),
            );
        }
        let is_done = done_set.contains(slug.as_str());
        let text = if is_done {
            format!("✓ {slug}")
        } else {
            slug.clone()
        };
        let variant = if is_done {
            PillVariant::Green
        } else {
            PillVariant::Gray
        };
        let click_page = page.clone();
        let event = OverviewEvent::OpenSpec {
            slug: slug.clone(),
            view: SpecView::AcLink,
        };
        slug_items.push(
            div()
                .id(SharedString::from(format!(
                    "ov-schedule-history-slug-{ix}-{slug_ix}"
                )))
                .test_support()
                .cursor_pointer()
                .hover(|style| style.opacity(0.8))
                .test_text(text.clone())
                .child(pill(cx, variant, text))
                .on_click(move |_, window, cx: &mut App| {
                    click_page
                        .update(cx, |page, cx| page.handle_event(&event, window, cx))
                        .ok();
                })
                .into_any_element(),
        );
    }
    slug_items
}

fn schedule_history_row(
    cx: &App,
    page: &WeakEntity<OverviewPage>,
    ix: usize,
    item: &ClosedScheduleSummary,
    last: bool,
) -> AnyElement {
    let theme = cx.theme();
    let close_label = StatusLabel::from(item.close_kind);
    let done_text = format!("{}/{} 已完成", item.done.len(), item.slugs.len());
    let stopped_text = time_label(&item.stopped_at);
    let visible_reason = item
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|reason| !reason.is_empty() && *reason != CHAIN_COMPLETED_REASON);
    let slug_items = schedule_history_slug_pills(cx, page, ix, item);

    v_flex()
        .id(SharedString::from(format!("ov-schedule-history-row-{ix}")))
        .test_support()
        .w_full()
        .gap(px(4.))
        .py(px(8.))
        .px(px(14.))
        .when(!last, |row| row.border_b_1().border_color(theme.border))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(8.))
                        .child(pill(cx, close_label.variant, close_label.label))
                        .child(
                            div()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(px(11.5))
                                .text_color(theme.muted_foreground)
                                .test_text(done_text.clone())
                                .child(done_text),
                        ),
                )
                .child(
                    div()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(px(11.5))
                        .text_color(theme.muted_foreground)
                        .test_text(stopped_text.clone())
                        .child(stopped_text),
                ),
        )
        .child(
            h_flex()
                .flex_wrap()
                .items_center()
                .gap(px(4.))
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.5))
                .children(slug_items),
        )
        .when_some(visible_reason, |row, reason| {
            let reason_text = format!("原因：{reason}");
            row.child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme.muted_foreground)
                    .test_text(reason_text.clone())
                    .child(reason_text),
            )
        })
        .into_any_element()
}

struct ScheduleRowMeta<'a> {
    chain_id: &'a str,
    index: usize,
    total: usize,
    pending_count: usize,
    is_first_pending: bool,
    is_last_pending: bool,
    inflight: bool,
}

#[derive(Clone)]
struct ScheduleDragPayload {
    chain_id: String,
    slug: String,
    title: String,
    index: usize,
}

fn schedule_chain_card(
    cx: &App,
    page: &WeakEntity<OverviewPage>,
    state: &OverviewPage,
    chain: &OpenScheduleView,
) -> AnyElement {
    let theme = cx.theme();
    let total = chain.nodes.len();
    let pending_slugs: Vec<&str> = chain
        .nodes
        .iter()
        .filter(|node| !node.done)
        .map(|node| node.slug.as_str())
        .collect();
    let pending_count = pending_slugs.len();
    let first_pending = pending_slugs.first().copied();
    let last_pending = pending_slugs.last().copied();
    let inflight = state.schedule_inflight;
    v_flex()
        .id(SharedString::from(format!(
            "ov-schedule-chain-{}",
            chain.chain_id
        )))
        .test_support()
        .w_full()
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius)
        .overflow_hidden()
        .child(schedule_chain_header(cx, page, state, chain))
        .children(chain.nodes.iter().enumerate().map(|(ix, node)| {
            let meta = ScheduleRowMeta {
                chain_id: &chain.chain_id,
                index: ix,
                total,
                pending_count,
                is_first_pending: first_pending == Some(node.slug.as_str()),
                is_last_pending: last_pending == Some(node.slug.as_str()),
                inflight,
            };
            schedule_node_row(cx, page, &meta, node)
        }))
        .into_any_element()
}

fn schedule_chain_header(
    cx: &App,
    page: &WeakEntity<OverviewPage>,
    state: &OverviewPage,
    chain: &OpenScheduleView,
) -> AnyElement {
    let theme = cx.theme();
    let done_count = chain.nodes.iter().filter(|node| node.done).count();
    let total_count = chain.nodes.len();
    let full_chain_id = chain.chain_id.clone();
    let copy_text = overview_data::format_schedule_copy_text(
        &state.project_key,
        state.project_name.as_deref(),
        chain,
    );

    let mut left = h_flex()
        .items_center()
        .gap(px(8.))
        .min_w_0()
        .flex_1()
        .child(
            div()
                .id(SharedString::from(format!(
                    "ov-schedule-id-{}",
                    chain.chain_id
                )))
                .test_support()
                .flex_shrink_0()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.5))
                .text_color(theme.muted_foreground)
                .tooltip(move |window, cx| {
                    Tooltip::new(SharedString::from(full_chain_id.clone())).build(window, cx)
                })
                .child(format!("#{}", short_id(&chain.chain_id))),
        )
        .child(schedule_worktree_badge(cx, chain));

    if chain.worktree_conflict {
        left = left.child(
            div()
                .id(SharedString::from(format!(
                    "ov-schedule-wt-conflict-{}",
                    chain.chain_id
                )))
                .test_support()
                .flex_shrink_0()
                .tooltip(|window, cx| {
                    Tooltip::new(SharedString::from(
                        "多条活跃队列当前投影在同一 Worktree，建议分置不同 Worktree；不阻断当前操作",
                    ))
                    .build(window, cx)
                })
                .child(pill(cx, PillVariant::Amber, "同 Worktree 并行")),
        );
    }

    left = left.child(
        div()
            .flex_shrink_0()
            .font_family(theme.mono_font_family.clone())
            .text_size(px(11.5))
            .text_color(theme.muted_foreground)
            .child(format!("{done_count}/{total_count} 已完成")),
    );

    let actions = schedule_chain_header_actions(page, state, chain, copy_text);

    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .py(px(7.))
        .px(px(12.))
        .bg(head_surface())
        .border_b_1()
        .border_color(theme.border)
        .child(left)
        .child(actions)
        .into_any_element()
}

fn schedule_chain_header_actions(
    page: &WeakEntity<OverviewPage>,
    state: &OverviewPage,
    chain: &OpenScheduleView,
    copy_text: String,
) -> AnyElement {
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.))
        .child(widgets::copy_button_with_tooltip(
            format!("ov-schedule-copy-{}", chain.chain_id),
            copy_text,
            "复制执行队列信息",
        ))
        .child(
            Button::new(SharedString::from(format!(
                "ov-schedule-append-{}",
                chain.chain_id
            )))
            .xsmall()
            .outline()
            .label("加入队列")
            .disabled(state.schedule_inflight)
            .on_click({
                let page = page.clone();
                let chain_id = chain.chain_id.clone();
                move |_, window, cx| {
                    let _ = page.update(cx, |page, cx| {
                        page.open_append_schedule_dialog(&chain_id, window, cx);
                    });
                }
            }),
        )
        .child(
            Button::new(SharedString::from(format!(
                "ov-schedule-stop-{}",
                chain.chain_id
            )))
            .xsmall()
            .outline()
            .label("停止队列")
            .disabled(state.schedule_inflight)
            .on_click({
                let page = page.clone();
                let chain_id = chain.chain_id.clone();
                move |_, window, cx| {
                    let _ = page.update(cx, |page, cx| {
                        page.open_stop_schedule_dialog(&chain_id, window, cx);
                    });
                }
            }),
        )
        .into_any_element()
}

fn worktree_basename(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or(path)
}

fn schedule_worktree_badge(cx: &App, chain: &OpenScheduleView) -> AnyElement {
    let theme = cx.theme();
    let badge_id = SharedString::from(format!("ov-schedule-wt-{}", chain.chain_id));
    if let Some(wt_path) = chain
        .worktree
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
    {
        let wt_name = worktree_basename(wt_path).to_owned();
        let full_path = wt_path.to_owned();
        h_flex()
            .id(badge_id)
            .test_support()
            .items_center()
            .gap(px(4.))
            .min_w_0()
            .tooltip(move |window, cx| {
                Tooltip::new(SharedString::from(full_path.clone())).build(window, cx)
            })
            .child(
                Icon::new(IconName::FolderOpen)
                    .xsmall()
                    .text_color(theme.muted_foreground),
            )
            .child(
                div()
                    .min_w_0()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(11.5))
                    .text_color(theme.foreground)
                    .test_text(wt_name.clone())
                    .child(wt_name),
            )
            .into_any_element()
    } else {
        div()
            .id(badge_id)
            .test_support()
            .min_w_0()
            .text_ellipsis()
            .whitespace_nowrap()
            .text_size(px(11.5))
            .text_color(theme.muted_foreground)
            .test_text("待执行 · 未绑定 Worktree")
            .child("待执行 · 未绑定 Worktree")
            .into_any_element()
    }
}

fn schedule_node_leading(cx: &App, done: bool) -> AnyElement {
    let theme = cx.theme();
    if done {
        div()
            .w(px(18.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(6.))
                    .h(px(6.))
                    .rounded_full()
                    .bg(dot_color(DOT_GREEN)),
            )
            .into_any_element()
    } else {
        div()
            .w(px(18.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(11.))
            .text_color(theme.muted_foreground)
            .child("⋮⋮")
            .into_any_element()
    }
}

fn schedule_node_row(
    cx: &App,
    page: &WeakEntity<OverviewPage>,
    meta: &ScheduleRowMeta<'_>,
    node: &ScheduleNodeView,
) -> AnyElement {
    let theme = cx.theme();
    let accent = soft_accent().text;
    let last = meta.index + 1 == meta.total;
    let state_label = schedule_node_state_label(node.done, node.is_head);
    let spec_status_text = node
        .spec_status
        .as_deref()
        .map_or(UNKNOWN_STATUS, |status| spec_status_label(status).label);
    let leading = schedule_node_leading(cx, node.done);

    let event = OverviewEvent::OpenSpec {
        slug: node.slug.clone(),
        view: SpecView::AcLink,
    };
    let click_page = page.clone();
    let body = v_flex()
        .id(SharedString::from(format!(
            "ov-schedule-row-{}-{}-body",
            meta.chain_id, node.slug
        )))
        .test_support()
        .flex_1()
        .min_w_0()
        .gap(px(3.))
        .cursor_pointer()
        .hover(|style| style.bg(head_surface()))
        .on_click(move |_, window, cx: &mut App| {
            click_page
                .update(cx, |page, cx| page.handle_event(&event, window, cx))
                .ok();
        })
        .child(
            h_flex()
                .min_w_0()
                .items_center()
                .gap(px(6.))
                .child(pill(cx, PillVariant::Gray, node.slug.clone()))
                .child(
                    div()
                        .min_w_0()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(12.5))
                        .when(!node.done, |d| {
                            d.font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.foreground)
                        })
                        .when(node.done, |d| d.text_color(theme.muted_foreground))
                        .child(node.title.clone()),
                )
                .child(pill(cx, state_label.variant, state_label.label)),
        )
        .child(meta_line(
            cx,
            format!(
                "{spec_status_text} · {}/{} 任务",
                node.task_done, node.task_total
            ),
        ));

    let row = h_flex()
        .id(SharedString::from(format!(
            "ov-schedule-row-{}-{}",
            meta.chain_id, node.slug
        )))
        .w_full()
        .items_center()
        .gap(px(12.))
        .py(px(9.))
        .px(px(12.))
        .when(!last, |row| row.border_b_1().border_color(theme.border))
        .child(leading)
        .child(
            div()
                .w(px(20.))
                .flex_shrink_0()
                .text_right()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.5))
                .text_color(theme.muted_foreground)
                .child(format!("{}.", meta.index + 1)),
        )
        .child(body);

    if node.done {
        return row.test_support().into_any_element();
    }

    let row = row.child(schedule_node_actions(page, meta, &node.slug));
    bind_schedule_node_drag(row, page, meta, node, accent)
        .test_support()
        .into_any_element()
}

fn bind_schedule_node_drag(
    el: gpui_kit::Stateful<gpui_kit::Div>,
    page: &WeakEntity<OverviewPage>,
    meta: &ScheduleRowMeta<'_>,
    node: &ScheduleNodeView,
    accent: gpui_kit::Hsla,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let drag_chain_id = meta.chain_id.to_owned();
    let drag_slug = node.slug.clone();
    let drag_title = node.title.clone();
    let over_chain_id = meta.chain_id.to_owned();
    let over_slug = node.slug.clone();
    let drop_chain_id = meta.chain_id.to_owned();
    let target_slug = node.slug.clone();
    let drop_page = page.clone();
    let index = meta.index;
    let inflight = meta.inflight;

    el.when(meta.pending_count > 1 && !inflight, |el| {
        el.cursor_grab().on_drag(
            ScheduleDragPayload {
                chain_id: drag_chain_id,
                slug: drag_slug,
                title: drag_title,
                index,
            },
            |payload, _, _, cx| {
                cx.new(|_| ScheduleDialogDragGhost {
                    slug: payload.slug.clone(),
                    title: payload.title.clone(),
                })
            },
        )
    })
    .drag_over::<ScheduleDragPayload>(move |style, payload, _, _| {
        if payload.chain_id != over_chain_id || payload.slug == over_slug || inflight {
            return style;
        }
        if payload.index < index {
            style.border_b_2().border_color(accent)
        } else {
            style.border_t_2().border_color(accent)
        }
    })
    .on_drop(move |payload: &ScheduleDragPayload, window, cx| {
        if payload.chain_id != drop_chain_id || payload.slug == target_slug || inflight {
            return;
        }
        let dragged = payload.slug.clone();
        let target = target_slug.clone();
        let chain_id = drop_chain_id.clone();
        drop_page
            .update(cx, |page, cx| {
                page.reorder_schedule_node_by_drop(&chain_id, &dragged, &target, window, cx);
            })
            .ok();
    })
}

fn schedule_node_actions(
    page: &WeakEntity<OverviewPage>,
    meta: &ScheduleRowMeta<'_>,
    slug: &str,
) -> AnyElement {
    let up_page = page.clone();
    let down_page = page.clone();
    let remove_page = page.clone();
    let up_chain = meta.chain_id.to_owned();
    let down_chain = meta.chain_id.to_owned();
    let remove_chain = meta.chain_id.to_owned();
    let up_slug = slug.to_owned();
    let down_slug = slug.to_owned();
    let remove_slug = slug.to_owned();
    let single_node = meta.total <= 1;

    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(4.))
        .child(
            Button::new(SharedString::from(format!(
                "ov-schedule-up-{}-{}",
                meta.chain_id, slug
            )))
            .xsmall()
            .ghost()
            .icon(IconName::ArrowUp)
            .tooltip("上移")
            .disabled(meta.inflight || meta.is_first_pending)
            .on_click(move |_, window, cx| {
                let chain_id = up_chain.clone();
                let slug = up_slug.clone();
                up_page
                    .update(cx, |page, cx| {
                        page.reorder_schedule_node_by_move(
                            &chain_id,
                            &slug,
                            ReorderDirection::Up,
                            window,
                            cx,
                        );
                    })
                    .ok();
            }),
        )
        .child(
            Button::new(SharedString::from(format!(
                "ov-schedule-down-{}-{}",
                meta.chain_id, slug
            )))
            .xsmall()
            .ghost()
            .icon(IconName::ArrowDown)
            .tooltip("下移")
            .disabled(meta.inflight || meta.is_last_pending)
            .on_click(move |_, window, cx| {
                let chain_id = down_chain.clone();
                let slug = down_slug.clone();
                down_page
                    .update(cx, |page, cx| {
                        page.reorder_schedule_node_by_move(
                            &chain_id,
                            &slug,
                            ReorderDirection::Down,
                            window,
                            cx,
                        );
                    })
                    .ok();
            }),
        )
        .child(
            Button::new(SharedString::from(format!(
                "ov-schedule-remove-{}-{}",
                meta.chain_id, slug
            )))
            .xsmall()
            .ghost()
            .label("移出")
            .disabled(meta.inflight || single_node)
            .tooltip(if single_node {
                "队列仅剩 1 项，请改用「停止队列」"
            } else {
                "从队列移出"
            })
            .on_click(move |_, window, cx| {
                let chain_id = remove_chain.clone();
                let slug = remove_slug.clone();
                remove_page
                    .update(cx, |page, cx| {
                        page.remove_schedule_node(&chain_id, &slug, window, cx);
                    })
                    .ok();
            }),
        )
        .into_any_element()
}

#[derive(Clone, PartialEq, Eq)]
enum ScheduleSpecDialogMode {
    Create { has_open_chains: bool },
    Append { chain_id: String },
}

#[derive(Clone)]
struct ScheduleDialogDragPayload {
    slug: String,
    title: String,
    index: usize,
}

struct ScheduleDialogDragGhost {
    slug: String,
    title: String,
}

impl Render for ScheduleDialogDragGhost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .items_center()
            .gap(px(6.))
            .px(px(10.))
            .py(px(6.))
            .bg(theme.popover)
            .border_1()
            .border_color(theme.ring)
            .rounded(theme.radius)
            .shadow_md()
            .opacity(0.92)
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(theme.muted_foreground)
                    .child("⋮⋮"),
            )
            .child(
                div()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.slug.clone()),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme.foreground)
                    .child(self.title.clone()),
            )
    }
}

struct ScheduleSpecDialogState {
    mode: ScheduleSpecDialogMode,
    loading: bool,
    load_failure: Option<LoadFailure>,
    candidates: Vec<SchedulableSpecRow>,
    selected_slugs: Vec<String>,
    search_input: Entity<InputState>,
    candidates_scroll: ScrollHandle,
    selected_scroll: ScrollHandle,
}

impl ScheduleSpecDialogState {
    fn new(mode: ScheduleSpecDialogMode, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索 slug 或标题…"));
        cx.subscribe(
            &search_input,
            |_, _, event: &InputEvent, cx: &mut Context<Self>| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        )
        .detach();
        Self {
            mode,
            loading: true,
            load_failure: None,
            candidates: Vec::new(),
            selected_slugs: Vec::new(),
            search_input,
            candidates_scroll: ScrollHandle::default(),
            selected_scroll: ScrollHandle::default(),
        }
    }

    fn toggle_candidate(&mut self, slug: &str, checked: bool, cx: &mut Context<Self>) {
        if checked {
            if !self.selected_slugs.iter().any(|item| item == slug) {
                self.selected_slugs.push(slug.to_owned());
            }
        } else {
            self.selected_slugs.retain(|item| item != slug);
        }
        cx.notify();
    }

    fn move_selected_by_offset(&mut self, index: usize, delta: isize, cx: &mut Context<Self>) {
        let Ok(target) = isize::try_from(index).map(|idx| idx + delta) else {
            return;
        };
        let Ok(target_idx) = usize::try_from(target) else {
            return;
        };
        if index >= self.selected_slugs.len() || target_idx >= self.selected_slugs.len() {
            return;
        }
        self.selected_slugs.swap(index, target_idx);
        cx.notify();
    }

    fn move_selected_by_drop(
        &mut self,
        dragged_slug: &str,
        target_slug: &str,
        cx: &mut Context<Self>,
    ) {
        if dragged_slug == target_slug {
            return;
        }
        let Some(from) = self
            .selected_slugs
            .iter()
            .position(|item| item == dragged_slug)
        else {
            return;
        };
        let Some(to) = self
            .selected_slugs
            .iter()
            .position(|item| item == target_slug)
        else {
            return;
        };
        let item = self.selected_slugs.remove(from);
        self.selected_slugs.insert(to, item);
        cx.notify();
    }

    fn remove_selected(&mut self, slug: &str, cx: &mut Context<Self>) {
        self.selected_slugs.retain(|item| item != slug);
        cx.notify();
    }

    fn filtered_candidates(&self, cx: &App) -> Vec<SchedulableSpecRow> {
        let query = self
            .search_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        if query.is_empty() {
            return self.candidates.clone();
        }
        self.candidates
            .iter()
            .filter(|row| {
                row.slug.to_ascii_lowercase().contains(&query)
                    || row.title.to_ascii_lowercase().contains(&query)
            })
            .cloned()
            .collect()
    }

    fn candidate_by_slug(&self, slug: &str) -> Option<&SchedulableSpecRow> {
        self.candidates.iter().find(|row| row.slug == slug)
    }
}

fn build_schedule_spec_dialog(
    dialog: Dialog,
    state: &Entity<ScheduleSpecDialogState>,
    page: &WeakEntity<OverviewPage>,
    open_flag: &Rc<Cell<bool>>,
    inflight: bool,
    cx: &mut App,
) -> Dialog {
    let snapshot = state.read(cx);
    let title = match &snapshot.mode {
        ScheduleSpecDialogMode::Create {
            has_open_chains: true,
        } => "新建执行队列".to_owned(),
        ScheduleSpecDialogMode::Create {
            has_open_chains: false,
        } => "创建执行队列".to_owned(),
        ScheduleSpecDialogMode::Append { chain_id } => {
            format!("加入执行队列 · #{}", short_id(chain_id))
        }
    };
    let flag = Rc::clone(open_flag);
    widgets::dialog::shell_dialog(dialog, cx)
        .w(px(640.))
        .title(title)
        .on_close(move |_, _, _| flag.set(false))
        .child(schedule_spec_dialog_body(state, inflight, cx))
        .footer(schedule_spec_dialog_footer(
            state, page, open_flag, inflight, cx,
        ))
}

fn schedule_spec_dialog_body(
    state: &Entity<ScheduleSpecDialogState>,
    inflight: bool,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let snapshot = state.read(cx);
    let dialog_id = match &snapshot.mode {
        ScheduleSpecDialogMode::Create { .. } => "ov-schedule-create-dialog",
        ScheduleSpecDialogMode::Append { .. } => "ov-schedule-append-dialog",
    };
    let root = v_flex().id(dialog_id).test_support().w_full().gap(px(10.));

    if snapshot.loading {
        return root
            .child(widgets::loading_skeleton("ov-schedule-dialog-skeleton", 3))
            .into_any_element();
    }
    if let Some(failure) = snapshot.load_failure.as_ref() {
        return root
            .child(widgets::failure_bar(
                cx,
                "ov-schedule-dialog-failure",
                failure.code,
                div().into_any_element(),
            ))
            .into_any_element();
    }
    if snapshot.candidates.is_empty() {
        let empty_text = match &snapshot.mode {
            ScheduleSpecDialogMode::Create { .. } => {
                "当前项目没有可编入队列的「实现中」或「已批准」规格（或均已在活跃队列中）"
            }
            ScheduleSpecDialogMode::Append { .. } => {
                "没有更多可加入的「实现中」或「已批准」规格（其余可能已在活跃队列中）"
            }
        };
        return root
            .child(
                div()
                    .id("ov-schedule-dialog-empty")
                    .test_support()
                    .w_full()
                    .py(px(28.))
                    .px(px(16.))
                    .text_center()
                    .text_size(px(12.5))
                    .text_color(theme.muted_foreground)
                    .child(empty_text),
            )
            .into_any_element();
    }

    root.child(
        h_flex()
            .w_full()
            .items_stretch()
            .border_1()
            .border_color(theme.border)
            .rounded(theme.radius)
            .overflow_hidden()
            .child(schedule_spec_dialog_left_pane(state, inflight, cx))
            .child(schedule_spec_dialog_right_pane(state, inflight, cx)),
    )
    .into_any_element()
}

fn schedule_spec_dialog_left_pane(
    state: &Entity<ScheduleSpecDialogState>,
    inflight: bool,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let snapshot = state.read(cx);
    let filtered = snapshot.filtered_candidates(cx);
    let heading = match &snapshot.mode {
        ScheduleSpecDialogMode::Create { .. } => format!("可选规格 ({})", filtered.len()),
        ScheduleSpecDialogMode::Append { .. } => format!("可加入规格 ({})", filtered.len()),
    };
    let selected: HashSet<&str> = snapshot.selected_slugs.iter().map(String::as_str).collect();
    let list_body = if filtered.is_empty() {
        div()
            .w_full()
            .py(px(24.))
            .text_center()
            .text_size(px(12.))
            .text_color(theme.muted_foreground)
            .child("无匹配规格")
            .into_any_element()
    } else {
        let rows: Vec<AnyElement> = filtered
            .iter()
            .enumerate()
            .map(|(ix, row)| {
                schedule_spec_dialog_candidate_row(
                    cx,
                    state,
                    row,
                    selected.contains(row.slug.as_str()),
                    inflight,
                    ix + 1 == filtered.len(),
                )
            })
            .collect();
        div()
            .w_full()
            .h(px(300.))
            .max_h(px(360.))
            .child(widgets::vertical_scroll_area(
                &snapshot.candidates_scroll,
                SharedString::from("ov-schedule-dialog-candidates"),
                move |el| el.child(v_flex().w_full().children(rows)),
            ))
            .into_any_element()
    };

    v_flex()
        .w(px(312.))
        .flex_shrink_0()
        .p(px(10.))
        .gap(px(8.))
        .child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(heading),
        )
        .child(
            Input::new(&snapshot.search_input)
                .id("ov-schedule-dialog-search")
                .small()
                .w_full(),
        )
        .child(list_body)
        .into_any_element()
}

fn schedule_spec_dialog_candidate_row(
    cx: &App,
    state: &Entity<ScheduleSpecDialogState>,
    row: &SchedulableSpecRow,
    checked: bool,
    inflight: bool,
    last: bool,
) -> AnyElement {
    let theme = cx.theme();
    let status_label = spec_status_label(&row.status);
    let slug = row.slug.clone();
    let state_for_check = state.clone();
    h_flex()
        .id(SharedString::from(format!(
            "ov-schedule-dialog-candidate-{}",
            row.slug
        )))
        .test_support()
        .w_full()
        .items_start()
        .gap(px(8.))
        .py(px(7.))
        .px(px(6.))
        .when(!last, |el| el.border_b_1().border_color(theme.border))
        .child(
            Checkbox::new(SharedString::from(format!(
                "ov-schedule-dialog-check-{}",
                row.slug
            )))
            .checked(checked)
            .disabled(inflight)
            .on_click(move |checked, _, cx| {
                let is_checked = *checked;
                let slug = slug.clone();
                state_for_check.update(cx, |state, cx| {
                    state.toggle_candidate(&slug, is_checked, cx);
                });
            }),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(3.))
                .child(
                    h_flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.foreground)
                                .child(row.slug.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_size(px(12.))
                                .text_color(theme.foreground)
                                .child(row.title.clone()),
                        ),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(6.))
                        .child(pill(cx, status_label.variant, status_label.label))
                        .child(
                            div()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(px(11.))
                                .text_color(theme.muted_foreground)
                                .child(format!("{}/{} 任务", row.task_done, row.task_total)),
                        ),
                ),
        )
        .into_any_element()
}

fn schedule_spec_dialog_right_pane(
    state: &Entity<ScheduleSpecDialogState>,
    inflight: bool,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let snapshot = state.read(cx);
    let count = snapshot.selected_slugs.len();
    let (heading, hint) = match &snapshot.mode {
        ScheduleSpecDialogMode::Create { .. } => (
            format!("已选顺序 ({count})"),
            "无需指定 Worktree，任务领取后自动显示归属",
        ),
        ScheduleSpecDialogMode::Append { .. } => (
            format!("待追加顺序 ({count})"),
            "确认后将按此顺序追加至当前队列末尾",
        ),
    };
    let list_body = if snapshot.selected_slugs.is_empty() {
        div()
            .w_full()
            .py(px(36.))
            .text_center()
            .text_size(px(12.))
            .text_color(theme.muted_foreground)
            .child("从左侧勾选规格以编排顺序")
            .into_any_element()
    } else {
        let rows: Vec<AnyElement> = snapshot
            .selected_slugs
            .iter()
            .enumerate()
            .map(|(ix, slug)| {
                let title = snapshot
                    .candidate_by_slug(slug)
                    .map_or_else(String::new, |row| row.title.clone());
                schedule_spec_dialog_selected_row(cx, state, ix, count, slug, &title, inflight)
            })
            .collect();
        div()
            .w_full()
            .h(px(300.))
            .max_h(px(360.))
            .child(widgets::vertical_scroll_area(
                &snapshot.selected_scroll,
                SharedString::from("ov-schedule-dialog-selected"),
                move |el| el.child(v_flex().w_full().children(rows)),
            ))
            .into_any_element()
    };

    v_flex()
        .flex_1()
        .min_w_0()
        .border_l_1()
        .border_color(theme.border)
        .p(px(10.))
        .gap(px(8.))
        .child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(heading),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(theme.muted_foreground)
                .child(hint),
        )
        .child(list_body)
        .into_any_element()
}

fn schedule_spec_dialog_selected_row(
    cx: &App,
    state: &Entity<ScheduleSpecDialogState>,
    index: usize,
    total: usize,
    slug: &str,
    title: &str,
    inflight: bool,
) -> AnyElement {
    let theme = cx.theme();
    let accent = soft_accent().text;
    let draggable = !inflight && total > 1;
    let drag_slug = slug.to_owned();
    let drag_title = title.to_owned();
    let drop_target_slug = slug.to_owned();
    let drop_state = state.clone();
    let up_state = state.clone();
    let down_state = state.clone();
    let remove_state = state.clone();
    let remove_slug = slug.to_owned();

    let mut row = h_flex()
        .id(SharedString::from(format!(
            "ov-schedule-dialog-selected-{slug}"
        )))
        .w_full()
        .items_center()
        .gap(px(6.))
        .py(px(6.))
        .px(px(6.))
        .when(index + 1 < total, |el| {
            el.border_b_1().border_color(theme.border)
        });
    if draggable {
        row = bind_selected_row_drag(
            row,
            drop_state,
            drag_slug,
            drag_title,
            drop_target_slug,
            index,
            accent,
        );
    }
    row.test_support()
        .child(
            div()
                .text_size(px(11.))
                .text_color(theme.muted_foreground)
                .child("⋮⋮"),
        )
        .child(
            div()
                .w(px(18.))
                .flex_shrink_0()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.))
                .text_color(theme.muted_foreground)
                .child(format!("{}.", index + 1)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(slug.to_owned()),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(11.))
                        .text_color(theme.muted_foreground)
                        .child(title.to_owned()),
                ),
        )
        .child(schedule_spec_dialog_selected_actions(
            up_state,
            down_state,
            remove_state,
            index,
            total,
            slug,
            remove_slug,
            inflight,
        ))
        .into_any_element()
}

fn bind_selected_row_drag(
    el: gpui_kit::Stateful<gpui_kit::Div>,
    drop_state: Entity<ScheduleSpecDialogState>,
    drag_slug: String,
    drag_title: String,
    drop_target_slug: String,
    index: usize,
    accent: gpui_kit::Hsla,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let over_slug = drag_slug.clone();
    el.cursor_grab()
        .on_drag(
            ScheduleDialogDragPayload {
                slug: drag_slug,
                title: drag_title,
                index,
            },
            |payload, _, _, cx| {
                cx.new(|_| ScheduleDialogDragGhost {
                    slug: payload.slug.clone(),
                    title: payload.title.clone(),
                })
            },
        )
        .drag_over::<ScheduleDialogDragPayload>(move |style, payload, _, _| {
            if payload.slug == over_slug {
                return style;
            }
            if payload.index < index {
                style.border_b_2().border_color(accent)
            } else {
                style.border_t_2().border_color(accent)
            }
        })
        .on_drop(move |payload: &ScheduleDialogDragPayload, _, cx| {
            let dragged = payload.slug.clone();
            let target = drop_target_slug.clone();
            drop_state.update(cx, |state, cx| {
                state.move_selected_by_drop(&dragged, &target, cx);
            });
        })
}

#[expect(
    clippy::too_many_arguments,
    reason = "行内上移/下移/移除按钮需绑定各自回调句柄与行序号"
)]
fn schedule_spec_dialog_selected_actions(
    up_state: Entity<ScheduleSpecDialogState>,
    down_state: Entity<ScheduleSpecDialogState>,
    remove_state: Entity<ScheduleSpecDialogState>,
    index: usize,
    total: usize,
    slug: &str,
    remove_slug: String,
    inflight: bool,
) -> AnyElement {
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(2.))
        .child(
            Button::new(SharedString::from(format!("ov-schedule-dialog-up-{slug}")))
                .xsmall()
                .ghost()
                .icon(IconName::ArrowUp)
                .disabled(inflight || index == 0)
                .on_click(move |_, _, cx| {
                    up_state.update(cx, |state, cx| {
                        state.move_selected_by_offset(index, -1, cx);
                    });
                }),
        )
        .child(
            Button::new(SharedString::from(format!(
                "ov-schedule-dialog-down-{slug}"
            )))
            .xsmall()
            .ghost()
            .icon(IconName::ArrowDown)
            .disabled(inflight || index + 1 >= total)
            .on_click(move |_, _, cx| {
                down_state.update(cx, |state, cx| {
                    state.move_selected_by_offset(index, 1, cx);
                });
            }),
        )
        .child(
            Button::new(SharedString::from(format!(
                "ov-schedule-dialog-remove-{slug}"
            )))
            .xsmall()
            .ghost()
            .label("移除")
            .disabled(inflight)
            .on_click(move |_, _, cx| {
                let slug = remove_slug.clone();
                remove_state.update(cx, |state, cx| {
                    state.remove_selected(&slug, cx);
                });
            }),
        )
        .into_any_element()
}

fn schedule_spec_dialog_footer(
    state: &Entity<ScheduleSpecDialogState>,
    page: &WeakEntity<OverviewPage>,
    open_flag: &Rc<Cell<bool>>,
    inflight: bool,
    cx: &App,
) -> DialogFooter {
    let snapshot = state.read(cx);
    let (cancel_id, confirm_id, confirm_label) = match &snapshot.mode {
        ScheduleSpecDialogMode::Create { .. } => (
            "ov-schedule-create-cancel",
            "ov-schedule-create-confirm",
            "创建队列",
        ),
        ScheduleSpecDialogMode::Append { .. } => (
            "ov-schedule-append-cancel",
            "ov-schedule-append-confirm",
            "加入队列",
        ),
    };
    let can_confirm = !inflight
        && !snapshot.loading
        && snapshot.load_failure.is_none()
        && !snapshot.selected_slugs.is_empty();
    let state_for_ok = state.clone();
    let page_for_ok = page.clone();
    let cancel_flag = Rc::clone(open_flag);
    let confirm_flag = Rc::clone(open_flag);

    DialogFooter::new()
        .gap_2()
        .child(
            Button::new(cancel_id)
                .small()
                .label("取消")
                .disabled(inflight)
                .on_click(move |_, window, cx| {
                    cancel_flag.set(false);
                    window.close_dialog(cx);
                }),
        )
        .child(
            Button::new(confirm_id)
                .primary()
                .small()
                .label(confirm_label)
                .disabled(!can_confirm)
                .on_click(move |_, window, cx| {
                    let (mode, slugs) = {
                        let snapshot = state_for_ok.read(cx);
                        (snapshot.mode.clone(), snapshot.selected_slugs.clone())
                    };
                    if slugs.is_empty() {
                        return;
                    }
                    let _ = page_for_ok.update(cx, |page, cx| {
                        page.submit_schedule_spec_dialog(mode, slugs, window, cx);
                    });
                    confirm_flag.set(false);
                    window.close_dialog(cx);
                }),
        )
}

struct ScheduleStopDialogState {
    chain: OpenScheduleView,
    reason_input: Entity<InputState>,
}

impl ScheduleStopDialogState {
    fn new(chain: OpenScheduleView, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let reason_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("请填写停止原因，如：调整优先级、临时插单…")
        });
        cx.subscribe(
            &reason_input,
            |_, _, event: &InputEvent, cx: &mut Context<Self>| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        )
        .detach();
        Self {
            chain,
            reason_input,
        }
    }
}

fn schedule_stop_summary_line(chain: &OpenScheduleView) -> String {
    let done_count = chain.nodes.iter().filter(|n| n.done).count();
    let total_count = chain.nodes.len();
    let mut parts = Vec::new();
    if let Some(head) = chain
        .head
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("当前执行：{head}"));
    }
    parts.push(format!("已完成 {done_count}/{total_count}"));
    if let Some(wt) = chain
        .worktree
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("Worktree：{}", worktree_basename(wt)));
    }
    parts.join(" · ")
}

fn build_schedule_stop_dialog(
    dialog: Dialog,
    state: &Entity<ScheduleStopDialogState>,
    page: &WeakEntity<OverviewPage>,
    open_flag: &Rc<Cell<bool>>,
    inflight: bool,
    cx: &mut App,
) -> Dialog {
    let flag = Rc::clone(open_flag);
    let page_on_close = page.clone();
    widgets::dialog::shell_dialog(dialog, cx)
        .w(px(480.))
        .title("停止执行队列")
        .on_close(move |_, _, cx| {
            flag.set(false);
            let _ = page_on_close.update(cx, |page, _| {
                page.schedule_stop_dialog_state = None;
            });
        })
        .child(schedule_stop_dialog_body(state, cx))
        .footer(schedule_stop_dialog_footer(
            state, page, open_flag, inflight, cx,
        ))
}

fn schedule_stop_dialog_body(state: &Entity<ScheduleStopDialogState>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let snapshot = state.read(cx);
    let warning_text = format!(
        "停止后，仅关闭当前执行队列（#{}）并归入历史记录，本队列内规格的顺序门禁同步解除；不影响同项目其他并行活跃队列。",
        short_id(&snapshot.chain.chain_id)
    );
    let summary_text = schedule_stop_summary_line(&snapshot.chain);

    v_flex()
        .id("ov-schedule-stop-dialog")
        .test_support()
        .w_full()
        .gap_3()
        .child(widgets::warning_alert(
            "ov-schedule-stop-warning",
            warning_text,
        ))
        .child(
            div()
                .id("ov-schedule-stop-summary")
                .test_support()
                .test_text(summary_text.clone())
                .text_size(px(12.))
                .text_color(theme.muted_foreground)
                .child(summary_text),
        )
        .child(
            v_flex()
                .w_full()
                .gap(px(6.))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(4.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.foreground)
                                .child("停止原因"),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(dot_color(DOT_RED))
                                .child("*"),
                        ),
                )
                .child(
                    Input::new(&snapshot.reason_input)
                        .id("ov-schedule-stop-reason")
                        .small()
                        .w_full(),
                ),
        )
        .into_any_element()
}

fn schedule_stop_dialog_footer(
    state: &Entity<ScheduleStopDialogState>,
    page: &WeakEntity<OverviewPage>,
    open_flag: &Rc<Cell<bool>>,
    inflight: bool,
    cx: &App,
) -> DialogFooter {
    let reason = state.read(cx).reason_input.read(cx).value().to_string();
    let can_confirm = !inflight && !reason.trim().is_empty();
    let state_for_ok = state.clone();
    let page_for_cancel = page.clone();
    let page_for_ok = page.clone();
    let cancel_flag = Rc::clone(open_flag);
    let confirm_flag = Rc::clone(open_flag);

    DialogFooter::new()
        .gap_2()
        .child(
            Button::new("ov-schedule-stop-cancel")
                .small()
                .label("取消")
                .disabled(inflight)
                .on_click(move |_, window, cx| {
                    cancel_flag.set(false);
                    let _ = page_for_cancel.update(cx, |page, _| {
                        page.schedule_stop_dialog_state = None;
                    });
                    window.close_dialog(cx);
                }),
        )
        .child(
            Button::new("ov-schedule-stop-confirm")
                .danger()
                .small()
                .label("确认停止")
                .disabled(!can_confirm)
                .on_click(move |_, window, cx| {
                    let (chain_id, reason) = {
                        let snapshot = state_for_ok.read(cx);
                        (
                            snapshot.chain.chain_id.clone(),
                            snapshot.reason_input.read(cx).value().to_string(),
                        )
                    };
                    if reason.trim().is_empty() {
                        return;
                    }
                    confirm_flag.set(false);
                    let _ = page_for_ok.update(cx, |page, cx| {
                        page.schedule_stop_dialog_state = None;
                        page.stop_schedule_chain(&chain_id, &reason, window, cx);
                    });
                    window.close_dialog(cx);
                }),
        )
}

/// 规格进度卡：卡头「规格进度」(筛选时 · 里程碑名) + 「N 份」；
/// 行 = slug + 标题 / 出身 · 任务 · 欠账 / 迷你进度条 + AC + 状态 pill（可点弹流转）。
fn spec_card(cx: &App, page: &WeakEntity<OverviewPage>, state: &OverviewPage) -> AnyElement {
    let milestone_name = state.spec_milestone_filter.as_ref().map(|filter| {
        state
            .spec_cards
            .first()
            .and_then(|card| card.milestone_title.clone())
            .unwrap_or_else(|| filter.clone())
    });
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
        vec![widgets::empty_next(
            cx,
            "ov-spec-empty",
            "该项目还没有规格",
            None,
        )]
    } else {
        spec_rows(cx, page, state)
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

fn is_completed(card: &SpecCard) -> bool {
    spec_status_of(&card.status) == Some(SpecStatus::Completed)
}

/// 未完成规格逐行展示；已完成规格折成一行计数，点击展开 / 收起。
fn spec_rows(cx: &App, page: &WeakEntity<OverviewPage>, state: &OverviewPage) -> Vec<AnyElement> {
    let (completed, open): (Vec<&SpecCard>, Vec<&SpecCard>) =
        state.spec_cards.iter().partition(|card| is_completed(card));
    let expanded = state.completed_specs_expanded;
    let shown_completed = if expanded { completed.len() } else { 0 };
    let total_rows = open.len() + shown_completed;
    let mut rows: Vec<AnyElement> = open
        .iter()
        .enumerate()
        .map(|(ix, card)| spec_row(cx, page, card, ix + 1 == total_rows))
        .collect();
    if completed.is_empty() {
        return rows;
    }
    rows.push(completed_toggle_row(cx, page, completed.len(), expanded));
    if expanded {
        let last_ix = completed.len() - 1;
        rows.extend(
            completed
                .iter()
                .enumerate()
                .map(|(ix, card)| spec_row(cx, page, card, ix == last_ix)),
        );
    }
    rows
}

fn completed_toggle_row(
    cx: &App,
    page: &WeakEntity<OverviewPage>,
    count: usize,
    expanded: bool,
) -> AnyElement {
    let page = page.clone();
    let chevron = if expanded {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    let label = format!("已完成 {count} 份");
    h_flex()
        .id("ov-spec-completed-toggle")
        .test_support()
        .w_full()
        .items_center()
        .gap(px(6.))
        .py(px(7.))
        .px(px(14.))
        .border_b_1()
        .border_color(cx.theme().border)
        .text_size(px(11.5))
        .text_color(cx.theme().muted_foreground)
        .cursor_pointer()
        .hover(|style| style.bg(head_surface()))
        .test_text(label.clone())
        .child(Icon::new(chevron).size_3())
        .child(label)
        .on_click(move |_, _, cx: &mut App| {
            page.update(cx, |page, cx| {
                page.completed_specs_expanded = !page.completed_specs_expanded;
                cx.notify();
            })
            .ok();
        })
        .into_any_element()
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
    } else {
        trailing = trailing.child(pill(cx, PillVariant::Gray, "未知状态"));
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

/// 待修复 Bug 卡：open 前 3 条 + 「全部 (N) ›」→ Bug 台账；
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
        // 空态：现状句 + 去 Bug 台账看全部记录。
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
            .map(|(ix, bug)| bug_row(cx, page, state, ix, bug, ix + 1 == state.bug_rows.len()))
            .collect()
    };
    card(cx, "ov-bug-card", head.into_any_element(), false, rows)
}

fn bug_predecessor_view<'a>(
    state: &'a OverviewPage,
    previous: Option<&'a str>,
) -> Option<widgets::BugPredecessorView<'a>> {
    let pred_id = previous.filter(|id| !id.is_empty())?;
    if let Some(known) = state.bug_predecessors.get(pred_id) {
        Some(widgets::BugPredecessorView {
            id: pred_id,
            status: Some(known.status.as_str()),
            branch: known.branch.as_deref(),
            summary: Some(known.summary.as_str()),
        })
    } else if let Some(known) = state.bug_rows.iter().find(|row| row.id == pred_id) {
        Some(widgets::BugPredecessorView {
            id: pred_id,
            status: Some(known.status.as_str()),
            branch: known.branch.as_deref(),
            summary: Some(known.summary.as_str()),
        })
    } else {
        Some(widgets::BugPredecessorView {
            id: pred_id,
            status: None,
            branch: None,
            summary: None,
        })
    }
}

fn bug_row(
    cx: &App,
    page: &WeakEntity<OverviewPage>,
    state: &OverviewPage,
    ix: usize,
    bug: &BugTopRow,
    last: bool,
) -> AnyElement {
    let predecessor = bug_predecessor_view(state, bug.previous.as_deref());

    let bug_id_click = bug.id.clone();
    let page_click = page.clone();
    let on_click = Box::new(move |window: &mut Window, cx: &mut App| {
        let event = OverviewEvent::OpenBug {
            bug_id: bug_id_click.clone(),
        };
        let _ = page_click.update(cx, |page, cx| page.handle_event(&event, window, cx));
    });

    let on_predecessor_click = bug
        .previous
        .as_deref()
        .filter(|id| !id.is_empty())
        .map(|pred_id| {
            let pred_id = pred_id.to_owned();
            let page_pred = page.clone();
            Box::new(move |window: &mut Window, cx: &mut App| {
                page_pred
                    .update(cx, |page, cx| {
                        page.handle_event(
                            &OverviewEvent::OpenBug {
                                bug_id: pred_id.clone(),
                            },
                            window,
                            cx,
                        );
                    })
                    .ok();
            }) as Box<dyn Fn(&mut Window, &mut App) + 'static>
        });

    let on_commit_click = bug
        .commit_hash
        .as_deref()
        .filter(|h| !h.is_empty())
        .map(|hash| {
            let hash = hash.to_owned();
            let page_commit = page.clone();
            Box::new(move |window: &mut Window, cx: &mut App| {
                page_commit
                    .update(cx, |page, cx| {
                        page.request_commit_detail(&hash, window, cx);
                    })
                    .ok();
            }) as Box<dyn Fn(&mut Window, &mut App) + 'static>
        });

    let error_type_id = if ix == 0 {
        SharedString::from("ov-bug-error-type")
    } else {
        SharedString::from(format!("ov-bug-error-type-{ix}"))
    };

    let on_status_click = (bug.status == "open").then(|| {
        let bug_id = bug.id.clone();
        let summary = bug.summary.clone();
        let page_status = page.clone();
        Box::new(move |window: &mut Window, cx: &mut App| {
            crate::common::dialog_stack::clear_in(cx);
            page_status
                .update(cx, |page: &mut OverviewPage, cx| {
                    page.open_bug_transition_dialog(
                        &bug_id,
                        &summary,
                        forge_project::BugStatus::Open,
                        window,
                        cx,
                    );
                })
                .ok();
        }) as Box<dyn Fn(&mut Window, &mut App) + 'static>
    });

    widgets::bug_row(
        cx,
        widgets::BugRowView {
            row_id: SharedString::from(format!("ov-bug-row-{}", bug.id)),
            project_key: &state.project_key,
            id: &bug.id,
            summary: &bug.summary,
            status: &bug.status,
            error_type: bug.error_type.as_deref(),
            error_type_id: Some(error_type_id),
            status_id: Some(SharedString::from(format!("ov-bug-status-{}", bug.id))),
            branch: bug.branch.as_deref(),
            commit_hash: bug.commit_hash.as_deref(),
            commit_pill_id: SharedString::from(format!("ov-bug-commit-{}", bug.id)),
            created_at: &bug.created_at,
            reporter: &bug.reporter,
            predecessor,
            copy_text: Some(bug.copy_text.clone()),
            last,
            on_click: Some(on_click),
            on_predecessor_click,
            on_commit_click,
            on_status_click,
        },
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
    if widgets::is_image_artifact(rel) {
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
    let right = children
        .iter()
        .map(|bounds| bounds.right().as_f32())
        .reduce(f32::max);
    let left = children
        .iter()
        .map(|bounds| bounds.left().as_f32())
        .reduce(f32::min);
    right.zip(left).map_or(0., |(right, left)| right - left)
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
        &project_key,
        task_label,
        task_link,
        predecessor_link,
        Some(commit_open_link(page)),
    );
    let status_action = (detail.card.row.bug_status == forge_project::BugStatus::Open).then(|| {
        let page_status = page.clone();
        let bug_id = detail.card.row.id.clone();
        let summary = detail.card.row.summary.clone();
        Rc::new(move |window: &mut Window, cx: &mut App| {
            if window.has_active_dialog(cx) {
                window.close_dialog(cx);
            }
            let reopen_page = page_status.clone();
            crate::common::dialog_stack::push_frame(cx, move |window, cx| {
                let reopen_page = reopen_page.clone();
                window.open_dialog(cx, move |_, window, cx| {
                    bug_dialog(&reopen_page, window, cx)
                });
            });
            let _ = page_status.update(cx, |page: &mut OverviewPage, cx| {
                page.open_bug_transition_dialog(
                    &bug_id,
                    &summary,
                    forge_project::BugStatus::Open,
                    window,
                    cx,
                );
            });
        }) as Rc<dyn Fn(&mut Window, &mut App) + 'static>
    });
    crate::common::dialogs::detail_dialog_with_status_action(
        &data,
        status_action.as_ref(),
        window,
        cx,
    )
    .on_close(|_, _, cx| crate::common::dialog_stack::clear_if_not_popping(cx))
}

/// 「提交哈希」pill 跳缝：上抛打开提交详情请求并开提交详情弹窗。
fn commit_open_link(page: &WeakEntity<OverviewPage>) -> DetailLinkAction {
    let page = page.clone();
    Rc::new(move |window: &mut Window, cx: &mut App| {
        if window.has_active_dialog(cx) {
            window.close_dialog(cx);
        }
        let reopen_page = page.clone();
        crate::common::dialog_stack::push_frame(cx, move |window, cx| {
            let reopen_page = reopen_page.clone();
            window.open_dialog(cx, move |_, window, cx| {
                bug_dialog(&reopen_page, window, cx)
            });
        });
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

        let header = overview_project_header(
            cx,
            self.project_name.as_deref().unwrap_or(&self.project_key),
            self.config.as_ref().map(|cfg| cfg.project_root.as_path()),
        );
        let border = theme.border;
        let canvas = v_flex()
            .id("overview-canvas")
            // 画布自填行高并内部纵向滚动：行父容器 items_center，
            // 不 self_stretch 时画布按内容高居中，超高内容会同时溢出顶栏与状态栏。
            .self_stretch()
            // 程序化锚点滚动需自有 ScrollHandle（gpui-kit Scrollable 不外借句柄），
            // 滚动区经 vertical_scroll_area 装配。
            .test_support()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(theme.background)
            .child(widgets::vertical_scroll_area(
                &self.canvas_scroll,
                SharedString::from("overview-canvas-scroll"),
                |scroller| {
                    scroller
                        .flex_col()
                        .gap_3()
                        .py(px(14.))
                        .px(px(16.))
                        .bg(theme.background)
                        .child(header)
                        .child(strip)
                        .when(
                            !self.decisions.is_empty()
                                || self.decisions_failure.is_some()
                                || !self.loaded.decisions,
                            |scroller| {
                                scroller.child(decisions_card(
                                    cx,
                                    &page,
                                    &self.decisions,
                                    self.decisions_failure.as_ref(),
                                    self.loaded,
                                    self.decision_inflight.slots(),
                                ))
                            },
                        )
                        .child(schedule_card(cx, &page, self))
                        .child(spec_card(cx, &page, self))
                        .child(bug_card(cx, &page, self))
                },
            ));

        let wt_page_create = page.clone();
        let wt_page_remove = page.clone();
        let wt_actions = config::WorktreeActions {
            on_create: Some(Rc::new(move |window, cx| {
                let _ = wt_page_create.update(cx, |page, cx| {
                    page.open_create_worktree_dialog(window, cx);
                });
            })),
            on_remove: Some(Rc::new(move |wt, window, cx| {
                let _ = wt_page_remove.update(cx, |page, cx| {
                    page.request_remove_worktree(wt, window, cx);
                });
            })),
        };
        let inspector_content = config::project_config_panel_with_actions(
            cx,
            self.project_name.as_deref().unwrap_or(&self.project_key),
            self.config.as_ref(),
            &wt_actions,
        );
        let inspector_width = self
            .studio
            .clone()
            .and_then(|studio| studio.upgrade())
            .map_or(INSPECTOR_WIDTH, |studio| studio.read(cx).inspector_width());
        let inspector_studio = self.studio.clone();
        // 右栏外层不滚动（拖宽手柄贴左缘，不随内容滚动），
        // 内层滚动容器承接既有滚动语义。
        let inspector_scroll = div().id("ov-inspector-scroll").h_full().flex_col().child(
            widgets::vertical_scroll_area(
                &self.inspector_scroll,
                SharedString::from("ov-inspector-scroll-area"),
                |scroller| scroller.child(inspector_content),
            ),
        );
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

        let inspector_visible = !self
            .studio
            .clone()
            .and_then(|studio| studio.upgrade())
            .is_some_and(|studio| studio.read(cx).right_drawer_collapsed());
        h_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(theme.background)
            .on_children_prepainted(measure_main_width(&page, &self.main_width))
            .when_some(rail_element, gpui_kit::ParentElement::child)
            .child(canvas)
            .when(!narrow && inspector_visible, |row| row.child(inspector))
    }
}

fn overview_project_header(cx: &App, title: &str, project_root: Option<&Path>) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let foreground = theme.foreground;
    let mut row = h_flex()
        .id("ov-project-header")
        .test_support()
        .w_full()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_ellipsis()
                .whitespace_nowrap()
                .child(title.to_owned()),
        );
    if let Some(root) = project_root {
        let root_buf = root.to_path_buf();
        let display = root.display().to_string();
        let tooltip = display.clone();
        row = row.child(
            h_flex()
                .id("ov-project-root")
                .test_support()
                .items_center()
                .gap(px(5.))
                .min_w_0()
                .cursor_pointer()
                .text_color(muted)
                .hover(move |s| s.text_color(foreground))
                .tooltip(move |window, cx| {
                    Tooltip::new(SharedString::from(format!("打开目录：{tooltip}")))
                        .build(window, cx)
                })
                .on_click(move |_, window, cx: &mut App| {
                    let opener = cx
                        .try_global::<crate::common::opener::FolderOpenerHandle>()
                        .map(|handle| Arc::clone(&handle.0));
                    if let Some(opener) = opener {
                        opener(&root_buf, window, cx);
                    }
                })
                .child(Icon::new(IconName::FolderOpen).xsmall())
                .child(
                    div()
                        .min_w_0()
                        .font_family(mono)
                        .text_size(px(12.))
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(display),
                ),
        );
    }
    row.into_any_element()
}

impl EventEmitter<NavEvent> for OverviewPage {}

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
    let schedule_write: Option<SharedScheduleWrite> =
        Some(Arc::clone(&faces) as Arc<dyn ScheduleWrite>);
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
        let task = cx.background_spawn(async move {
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
            (first_roadmap, tree_cache, kpi_loaded)
        });
        cx.spawn(async move |_, cx| {
            let (first_roadmap, tree_cache, kpi_loaded) = task.await;
            overview_weak
                .update(cx, |page, cx| {
                    page.kpi = overview_data::settle_result(&mut page.kpi_failure, kpi_loaded);
                    page.first_roadmap = first_roadmap;
                    page.tree = tree_cache;
                    cx.notify();
                })
                .ok();
        })
        .detach();
        let mut page = OverviewPage {
            _escape_filter: crate::shell::EscapeExits::register_filter(
                cx,
                |page: &OverviewPage, _| page.spec_milestone_filter.is_some(),
                |page, _, cx| page.set_milestone_filter(None, cx),
            ),
            rail,
            studio,
            project_key,
            project_name: seed.project_name.clone(),
            reader,
            read_source,
            decisions_source,
            decision_write,
            decision_inflight: DecisionInflight::default(),
            schedule_write,
            schedule: ProjectScheduleView::default(),
            schedule_failure: None,
            schedule_history_expanded: false,
            schedule_inflight: false,
            decisions: Vec::new(),
            decisions_failure: None,
            loaded: BlockLoaded::default(),
            kpi: None,
            kpi_failure: None,
            first_roadmap: None,
            tree: None,
            spec_milestone_filter: None,
            completed_specs_expanded: false,
            spec_cards: Vec::new(),
            spec_total: 0,
            spec_pager: PagerState::new(0),
            specs_failure: None,
            bug_rows: Vec::new(),
            bug_total: 0,
            bug_predecessors: std::collections::HashMap::new(),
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
            create_wt_dialog_open: Rc::new(Cell::new(false)),
            schedule_spec_dialog_open: Rc::new(Cell::new(false)),
            schedule_stop_dialog_open: Rc::new(Cell::new(false)),
            schedule_stop_dialog_state: None,
            canvas_scroll: ScrollHandle::default(),
            inspector_scroll: ScrollHandle::default(),
            main_width: Rc::new(Cell::new(None)),
        };
        page.reload_decisions(cx);
        page.reload_schedule(cx);
        page.reload_active(cx);
        page.reload_specs(cx);
        page.reload_bugs(cx);
        page.reload_config(cx);
        page
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    use super::{
        ActiveTab, BlockLoaded, CommitDialogHost, DecisionActionKey, DecisionInflight,
        DecisionWriteJob, DecisionWriteOutcome, LoadFailure, OpenScheduleView, OverviewBlock,
        OverviewEvent, OverviewPage, PagerState, ProjectScheduleView, SchedulableSpecRow,
        ScheduleWrite, ScrollHandle, SharedDecisionWrite, SharedReader, SharedScheduleWrite,
        SpecCard, WriteFailure, action_inflight_key, action_plan, block_index,
        decision_action_tooltip, event_nav_target, failure_toast, is_completed, new_detail_cache,
        px, union_width,
    };
    use crate::pages::project::overview_data::{DecisionItem, KernelOverview};
    use crate::pages::project::tree_source::nav_target;
    use crate::pages::{NavEvent, NavTarget, SpecView};
    use forge_spec::machines::SpecStatus;
    use gpui_kit::AppContext as _;
    use gpui_kit::{Bounds, point, size};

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
        assert_eq!(
            event_nav_target(&OverviewEvent::OpenOpenBugsLedger),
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
            OverviewEvent::ScrollTo(OverviewBlock::Decisions),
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
        use super::{
            DecisionAction, action_plan, decision_action_spec, phase_label, spec_slug_from_refs,
        };
        use crate::pages::project::overview_data::DecisionItem;

        let item = |phase: &str, refs: &[&str]| DecisionItem {
            key: "dec-1".to_owned(),
            phase: phase.to_owned(),
            title: "裁决标题".to_owned(),
            reason: None,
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
            "受阻行：手动派生修复卡 / 转中断"
        );
        assert_eq!(
            action_plan(&item("branch_check", &[])),
            vec![DecisionAction::Interrupt],
            "回滚失败行：仅转中断"
        );
        assert_eq!(
            action_plan(&item("escalation", &[])),
            vec![DecisionAction::Interrupt],
            "等待回答行：转中断"
        );
        assert_eq!(
            action_plan(&item("dispatch", &[])),
            vec![
                DecisionAction::IgnoreDispatch,
                DecisionAction::ToPendingDispatch,
                DecisionAction::InterruptDispatch,
            ],
            "输入未送达行：提供忽略 / 转待处理 / 转中断"
        );
        assert_eq!(
            decision_action_tooltip(&DecisionAction::IgnoreDispatch),
            Some("确认外部 Worker 正在执行，仅从待裁决移除此提示")
        );
        assert_eq!(
            decision_action_tooltip(&DecisionAction::ToPendingDispatch),
            Some("确认 Worker 未启动，将任务退回待处理并释放占用")
        );
        assert_eq!(
            decision_action_tooltip(&DecisionAction::InterruptDispatch),
            Some("中止本次尝试，将任务转为已中断")
        );
        assert_eq!(
            decision_action_spec(&DecisionAction::DeriveFix),
            ("dec-fix", "手动派生修复卡")
        );
        assert_eq!(
            decision_action_spec(&DecisionAction::Interrupt),
            ("dec-interrupt", "转中断")
        );
        assert_eq!(phase_label("acceptance"), "待验收");
        assert_eq!(phase_label("blocked"), "受阻 · 待处置");
        assert_eq!(phase_label("branch_check"), "回滚失败 · 待处置");
        assert_eq!(
            spec_slug_from_refs(&[".forge/specs/a-b/spec.md".to_owned()]),
            Some("a-b".to_owned())
        );
    }

    #[test]
    fn union_width_excludes_leading_offset() {
        let bounds = |x: f32, w: f32| Bounds::new(point(px(x), px(0.)), size(px(w), px(10.)));
        assert!((union_width(&[bounds(48., 200.), bounds(248., 900.)]) - 1100.).abs() < 0.01);
        assert!(union_width(&[]).abs() < 0.01);
    }

    #[test]
    fn completed_spec_is_recognised_by_status_key() {
        let card = |status: &str| SpecCard {
            slug: "s".into(),
            title: "t".into(),
            status: status.into(),
            roadmap_slug: None,
            milestone_title: None,
            tasks_done: 0,
            tasks_total: 0,
            debt_count: 0,
            ac_met: 0,
            ac_total: 0,
        };
        assert!(is_completed(&card("completed")));
        assert!(!is_completed(&card("in_progress")));
        assert!(!is_completed(&card("bogus")));
    }

    #[test]
    fn scroll_anchor_index_is_below_kpi_strip() {
        assert_eq!(block_index(OverviewBlock::Decisions), 2);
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
        decisions: Arc<Mutex<Vec<DecisionItem>>>,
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

        fn derive_fix_card(
            &self,
            project_key: &str,
            task_id: &str,
            _: &str,
        ) -> Result<String, WriteFailure> {
            self.calls
                .lock()
                .expect("calls 锁")
                .push(format!("derive_fix {project_key}:{task_id}"));
            self.decisions
                .lock()
                .expect("decisions 锁")
                .retain(|row| row.key != task_id);
            Ok("3.7".to_owned())
        }

        fn interrupt_task(
            &self,
            project_key: &str,
            task_id: &str,
            _: &str,
        ) -> Result<(), WriteFailure> {
            self.calls
                .lock()
                .expect("calls 锁")
                .push(format!("interrupt {project_key}:{task_id}"));
            self.decisions
                .lock()
                .expect("decisions 锁")
                .retain(|row| row.key != task_id);
            Ok(())
        }

        fn ignore_undelivered(
            &self,
            project_key: &str,
            attempt_id: &str,
        ) -> Result<(), WriteFailure> {
            self.calls
                .lock()
                .expect("calls 锁")
                .push(format!("ignore_undelivered {project_key}:{attempt_id}"));
            self.decisions
                .lock()
                .expect("decisions 锁")
                .retain(|row| row.key != attempt_id);
            Ok(())
        }

        fn requeue_undelivered(
            &self,
            project_key: &str,
            attempt_id: &str,
        ) -> Result<(), WriteFailure> {
            self.calls
                .lock()
                .expect("calls 锁")
                .push(format!("requeue_undelivered {project_key}:{attempt_id}"));
            self.decisions
                .lock()
                .expect("decisions 锁")
                .retain(|row| row.key != attempt_id);
            Ok(())
        }

        fn interrupt_undelivered(
            &self,
            project_key: &str,
            attempt_id: &str,
        ) -> Result<(), WriteFailure> {
            self.calls
                .lock()
                .expect("calls 锁")
                .push(format!("interrupt_undelivered {project_key}:{attempt_id}"));
            self.decisions
                .lock()
                .expect("decisions 锁")
                .retain(|row| row.key != attempt_id);
            Ok(())
        }

        fn transition_spec(
            &self,
            project_key: &str,
            slug: &str,
            to: SpecStatus,
            _: &str,
        ) -> Result<(), WriteFailure> {
            self.calls
                .lock()
                .expect("calls 锁")
                .push(format!("transition_spec {project_key}:{slug}->{to:?}"));
            Ok(())
        }

        fn transition_task(
            &self,
            _: &str,
            _: &str,
            _: forge_task::machines::TaskStatus,
            _: &str,
        ) -> Result<(), WriteFailure> {
            Ok(())
        }

        fn resolve_bug(
            &self,
            _: &str,
            _: &str,
            _: crate::studio_read::BugTransitionOutcome,
        ) -> Result<(), WriteFailure> {
            Ok(())
        }
    }

    struct MutableDecisions(Arc<Mutex<Vec<DecisionItem>>>);

    impl crate::pages::project::overview_data::DecisionSource for MutableDecisions {
        fn decisions(&self, _: &str) -> Result<Vec<DecisionItem>, LoadFailure> {
            Ok(self.0.lock().expect("decisions 锁").clone())
        }
    }

    fn test_overview_page(
        write: SharedDecisionWrite,
        decisions_source: Arc<dyn crate::pages::project::overview_data::DecisionSource>,
        cx: &mut gpui_kit::Context<OverviewPage>,
    ) -> OverviewPage {
        let reader: SharedReader = Arc::new(forge_dispatch::studio_read::SqliteStudioReader::new(
            "test-unused.db",
        ));
        OverviewPage {
            _escape_filter: crate::shell::EscapeExits::register_filter(
                cx,
                |page: &OverviewPage, _| page.spec_milestone_filter.is_some(),
                |page, _, cx| page.set_milestone_filter(None, cx),
            ),
            rail: None,
            studio: None,
            project_key: "proj".to_owned(),
            project_name: None,
            reader: Arc::clone(&reader),
            read_source: Arc::new(KernelOverview::new(Arc::clone(&reader))),
            decisions_source,
            decision_write: Some(write),
            decision_inflight: DecisionInflight::default(),
            schedule_write: None,
            schedule: ProjectScheduleView::default(),
            schedule_failure: None,
            schedule_history_expanded: false,
            schedule_inflight: false,
            kpi: None,
            kpi_failure: None,
            decisions: Vec::new(),
            decisions_failure: None,
            loaded: BlockLoaded::default(),
            first_roadmap: None,
            tree: None,
            spec_milestone_filter: None,
            completed_specs_expanded: false,
            spec_cards: Vec::new(),
            spec_total: 0,
            spec_pager: PagerState::new(0),
            specs_failure: None,
            bug_rows: Vec::new(),
            bug_total: 0,
            bug_predecessors: std::collections::HashMap::new(),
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
            create_wt_dialog_open: Rc::new(Cell::new(false)),
            schedule_spec_dialog_open: Rc::new(Cell::new(false)),
            schedule_stop_dialog_open: Rc::new(Cell::new(false)),
            schedule_stop_dialog_state: None,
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
            reason: None,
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
        let decisions = Arc::new(Mutex::new(Vec::new()));
        let ok = FakeDecisionWrite {
            fail_accept: false,
            calls: Arc::clone(&calls),
            decisions: Arc::clone(&decisions),
        };
        let outcome = DecisionWriteJob::Accept {
            slug: "spec-a".to_owned(),
            title: "标题".to_owned(),
        }
        .run(&ok, "proj");
        assert!(
            matches!(
                outcome,
                DecisionWriteOutcome::Done {
                    toast,
                    reload_specs: true,
                    spec_slug: Some(_),
                } if toast == "已验收通过 标题"
            ),
            "成功只走 toast 文案，不产生报告行"
        );
        let failing = FakeDecisionWrite {
            fail_accept: true,
            calls,
            decisions,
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
        let decisions = Arc::new(Mutex::new(Vec::new()));
        let write: SharedDecisionWrite = Arc::new(FakeDecisionWrite {
            fail_accept: true,
            calls: Arc::clone(&calls),
            decisions: Arc::clone(&decisions),
        });
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut entity = None;
        let window = cx.add_window(|window, cx| {
            let page =
                cx.new(|cx| test_overview_page(write, Arc::new(MutableDecisions(decisions)), cx));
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

    #[gpui_kit::test]
    fn blocked_and_rollback_rows_render_expected_buttons_and_remove_after_action(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{ElementId, SharedString};

        let calls = Arc::new(Mutex::new(Vec::new()));
        let decisions = Arc::new(Mutex::new(vec![
            decision_item_for("task-blocked", "blocked"),
            decision_item_for("task-rollback", "branch_check"),
        ]));
        let write: SharedDecisionWrite = Arc::new(FakeDecisionWrite {
            fail_accept: false,
            calls: Arc::clone(&calls),
            decisions: Arc::clone(&decisions),
        });
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut entity = None;
        let window = cx.add_window(|window, cx| {
            let page = cx.new(|cx| {
                test_overview_page(
                    write,
                    Arc::new(MutableDecisions(Arc::clone(&decisions))),
                    cx,
                )
            });
            entity = Some(page.clone());
            gpui_kit::component::Root::new(page, window, cx)
        });
        let page = entity.expect("页面实体应在开窗时构造");
        cx.update_window(window.into(), |_, _, cx| {
            page.update(cx, OverviewPage::reload_decisions);
        })
        .expect("触发待裁决装载失败");
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let fix_id = ElementId::from(SharedString::from("dec-fix-task-blocked"));
            let blocked_interrupt_id =
                ElementId::from(SharedString::from("dec-interrupt-task-blocked"));
            let rollback_fix_id = ElementId::from(SharedString::from("dec-fix-task-rollback"));
            let rollback_interrupt_id =
                ElementId::from(SharedString::from("dec-interrupt-task-rollback"));
            let _ = window
                .try_find(fix_id.clone())
                .expect("受阻行应渲染手动派生修复卡按钮");
            let _ = window
                .try_find(blocked_interrupt_id)
                .expect("受阻行应渲染转中断按钮");
            assert!(
                window.try_find(rollback_fix_id).is_none(),
                "回滚失败行不得渲染派生修复卡按钮"
            );
            let _ = window
                .try_find(rollback_interrupt_id)
                .expect("回滚失败行应渲染转中断按钮");
            window.click(fix_id, cx);
        })
        .expect("首帧断言与点击失败");
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .try_find(ElementId::from(SharedString::from(
                        "ov-dec-row-task-blocked"
                    )))
                    .is_none(),
                "点击手动派生修复卡成功后应刷新移除受阻行"
            );
            window.click(
                ElementId::from(SharedString::from("dec-interrupt-task-rollback")),
                cx,
            );
        })
        .expect("点击回滚失败行转中断失败");
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .try_find(ElementId::from(SharedString::from(
                        "ov-dec-row-task-rollback"
                    )))
                    .is_none(),
                "点击转中断成功后应刷新移除回滚失败行"
            );
        })
        .expect("终态断言失败");

        page.update(cx, |page, _| {
            assert_eq!(page.decisions(), &[]);
        });
        assert_eq!(
            *calls.lock().expect("calls 锁"),
            vec![
                "derive_fix proj:task-blocked".to_owned(),
                "interrupt proj:task-rollback".to_owned(),
            ]
        );
        let _ = window;
    }

    #[test]
    fn worktree_name_delegate_synthesizes_custom_item_for_non_exact_query() {
        use super::{
            IndexPath, SearchableListDelegate as _, WorktreeNameDelegate, WorktreeOptionItem,
        };

        let mut delegate =
            WorktreeNameDelegate::new(&["agy-install".to_owned(), "main".to_owned()]);

        delegate.apply_filter("abc");
        assert_eq!(delegate.items_count(0), 1);
        assert_eq!(
            delegate.item(IndexPath::default().row(0)),
            Some(&WorktreeOptionItem::custom("abc".to_owned()))
        );

        delegate.apply_filter("agy-install");
        assert_eq!(delegate.items_count(0), 1);
        assert_eq!(
            delegate.item(IndexPath::default().row(0)),
            Some(&WorktreeOptionItem::candidate("agy-install".to_owned()))
        );

        delegate.apply_filter("agy");
        assert_eq!(delegate.items_count(0), 2);
        assert_eq!(
            delegate.item(IndexPath::default().row(0)),
            Some(&WorktreeOptionItem::candidate("agy-install".to_owned()))
        );
        assert_eq!(
            delegate.item(IndexPath::default().row(1)),
            Some(&WorktreeOptionItem::custom("agy".to_owned()))
        );
    }

    #[gpui_kit::test]
    fn spec_transition_dialog_confirm_executes_write_inside_window_click(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::ElementId;
        use gpui_kit::test::TestWindowExt as _;

        let calls = Arc::new(Mutex::new(Vec::new()));
        let decisions = Arc::new(Mutex::new(Vec::new()));
        let write: SharedDecisionWrite = Arc::new(FakeDecisionWrite {
            fail_accept: false,
            calls: Arc::clone(&calls),
            decisions: Arc::clone(&decisions),
        });
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut entity = None;
        let window = cx.add_window(|window, cx| {
            let page =
                cx.new(|cx| test_overview_page(write, Arc::new(MutableDecisions(decisions)), cx));
            entity = Some(page.clone());
            gpui_kit::component::Root::new(page, window, cx)
        });
        let page = entity.expect("页面实体应在开窗时构造");
        cx.update_window(window.into(), |_, window, cx| {
            page.update(cx, |page, cx| {
                page.open_spec_transition_dialog("spec-a", SpecStatus::InProgress, window, cx);
            });
            window.render_frame(cx);
            window.click(ElementId::from("tr-edge-0"), cx);
            window.render_frame(cx);
            window.click(ElementId::from("tr-confirm"), cx);
            window.render_frame(cx);
        })
        .expect("弹窗流转点击");
        cx.run_until_parked();
        assert_eq!(
            *calls.lock().expect("calls 锁"),
            vec!["transition_spec proj:spec-a->AwaitingAcceptance".to_owned()],
            "弹窗内点击确认切换必须经 page.update 触发后台写径，不得因 update_in 重入窗口而静默丢弃"
        );
    }

    struct FakeScheduleReadSource {
        schedule: Arc<Mutex<Result<ProjectScheduleView, LoadFailure>>>,
    }

    impl crate::pages::project::overview_data::OverviewReadSource for FakeScheduleReadSource {
        fn kpi(
            &self,
            _: &str,
        ) -> Result<crate::pages::project::overview_data::KpiCounts, LoadFailure> {
            Ok(crate::pages::project::overview_data::KpiCounts {
                pending_decisions: 0,
                awaiting_acceptance_specs: 0,
                active_specs: 0,
                ac_met: 0,
                ac_total: 0,
                open_bugs: 0,
                running_workers: 0,
                max_slots: 0,
            })
        }

        fn workers(
            &self,
            _: &str,
        ) -> Result<Vec<forge_dispatch::studio_read::WorkerCard>, LoadFailure> {
            Ok(Vec::new())
        }

        fn attempt_page(
            &self,
            _: &str,
            _: u64,
        ) -> Result<forge_dispatch::studio_read::AttemptPage, LoadFailure> {
            Ok(forge_dispatch::studio_read::AttemptPage {
                rows: Vec::new(),
                total: 0,
            })
        }

        fn spec_page(
            &self,
            _: &str,
            _: Option<&str>,
            _: u64,
        ) -> Result<forge_dispatch::studio_read::SpecCardPage, LoadFailure> {
            Ok(forge_dispatch::studio_read::SpecCardPage {
                rows: Vec::new(),
                total: 0,
            })
        }

        fn worker_detail(
            &self,
            _: &str,
        ) -> Result<crate::pages::project::overview_data::WorkerDetailView, LoadFailure> {
            Err(LoadFailure {
                code: "ERR_NOT_FOUND",
                detail: "unused".to_owned(),
            })
        }

        fn schedule(&self, _: &str) -> Result<ProjectScheduleView, LoadFailure> {
            self.schedule.lock().expect("schedule 锁").clone()
        }
    }

    fn test_overview_page_with_read_source(
        read_source: Arc<dyn crate::pages::project::overview_data::OverviewReadSource>,
        cx: &mut gpui_kit::Context<OverviewPage>,
    ) -> OverviewPage {
        let decisions = Arc::new(Mutex::new(Vec::new()));
        let write: SharedDecisionWrite = Arc::new(FakeDecisionWrite {
            fail_accept: false,
            calls: Arc::new(Mutex::new(Vec::new())),
            decisions: Arc::clone(&decisions),
        });
        let mut page = test_overview_page(write, Arc::new(MutableDecisions(decisions)), cx);
        page.read_source = read_source;
        page
    }

    fn sample_schedule_node(
        slug: &str,
        title: &str,
        spec_status: Option<&str>,
        task_done: u64,
        task_total: u64,
        done: bool,
        is_head: bool,
    ) -> forge_dispatch::studio_read::ScheduleNodeView {
        forge_dispatch::studio_read::ScheduleNodeView {
            slug: slug.to_owned(),
            title: title.to_owned(),
            spec_status: spec_status.map(str::to_owned),
            task_done,
            task_total,
            done,
            is_head,
        }
    }

    #[gpui_kit::test]
    fn schedule_card_renders_compact_empty_state_when_no_open_chains(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{ElementId, SharedString};

        let read_source = Arc::new(FakeScheduleReadSource {
            schedule: Arc::new(Mutex::new(Ok(ProjectScheduleView::default()))),
        });
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut entity = None;
        let window = cx.add_window(|window, cx| {
            let page = cx.new(|cx| {
                let mut page = test_overview_page_with_read_source(read_source, cx);
                page.reload_schedule(cx);
                page
            });
            entity = Some(page.clone());
            gpui_kit::component::Root::new(page, window, cx)
        });
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from(SharedString::from("ov-schedule-card")))
                .expect("执行队列区块应渲染");
            let _ = window
                .try_find(ElementId::from(SharedString::from("ov-schedule-empty")))
                .expect("0 活跃队列应渲染紧凑单行空态");
            assert!(
                gpui_kit::base::test_support::texts(window)
                    .into_iter()
                    .any(|t| t.text().contains("未设置执行队列")),
                "空态应包含「未设置执行队列」文案"
            );
            let _ = window
                .try_find(ElementId::from(SharedString::from("ov-schedule-create")))
                .expect("空态应提供「创建队列」按钮");
            assert!(
                window
                    .try_find(ElementId::from(SharedString::from("ov-schedule-count")))
                    .is_none(),
                "空态不应渲染活跃队列计数头"
            );
        })
        .expect("空态断言失败");

        let _ = entity;
    }

    fn sample_parallel_schedule_view() -> ProjectScheduleView {
        ProjectScheduleView {
            open: vec![
                OpenScheduleView {
                    chain_id: "chain-alpha-111111".to_owned(),
                    created_at: "2026-12-30T01:00:00Z".to_owned(),
                    head: Some("spec-b".to_owned()),
                    worktree: Some("/repo/wt-auth".to_owned()),
                    worktree_conflict: true,
                    nodes: vec![
                        sample_schedule_node(
                            "spec-a",
                            "基础读面补齐",
                            Some("completed"),
                            4,
                            4,
                            true,
                            false,
                        ),
                        sample_schedule_node(
                            "spec-b",
                            "队列可视化管理",
                            Some("in_progress"),
                            2,
                            5,
                            false,
                            true,
                        ),
                        sample_schedule_node(
                            "spec-c",
                            "端到端走查收敛",
                            Some("approved"),
                            0,
                            3,
                            false,
                            false,
                        ),
                    ],
                },
                OpenScheduleView {
                    chain_id: "chain-beta-222222".to_owned(),
                    created_at: "2026-12-30T01:10:00Z".to_owned(),
                    head: Some("spec-d".to_owned()),
                    worktree: Some("/repo/wt-auth".to_owned()),
                    worktree_conflict: true,
                    nodes: vec![sample_schedule_node(
                        "spec-d",
                        "工作区设置收敛",
                        Some("in_progress"),
                        1,
                        4,
                        false,
                        true,
                    )],
                },
                OpenScheduleView {
                    chain_id: "chain-gamma-333333".to_owned(),
                    created_at: "2026-12-30T01:20:00Z".to_owned(),
                    head: Some("spec-e".to_owned()),
                    worktree: None,
                    worktree_conflict: false,
                    nodes: vec![sample_schedule_node(
                        "spec-e",
                        "快捷键增强",
                        Some("approved"),
                        0,
                        2,
                        false,
                        true,
                    )],
                },
            ],
            history: Vec::new(),
        }
    }

    fn assert_parallel_schedule_elements(window: &mut gpui_kit::Window) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{ElementId, SharedString};

        let _ = window
            .try_find(ElementId::from(SharedString::from("ov-schedule-count")))
            .expect("多条活跃队列应显示活跃计数");
        let _ = window
            .try_find(ElementId::from(SharedString::from("ov-schedule-create")))
            .expect("多条活跃队列应提供「新建队列」按钮");
        for chain_id in [
            "chain-alpha-111111",
            "chain-beta-222222",
            "chain-gamma-333333",
        ] {
            let _ = window
                .try_find(ElementId::from(SharedString::from(format!(
                    "ov-schedule-chain-{chain_id}"
                ))))
                .expect("应渲染队列子卡");
        }
        let _ = window
            .try_find(ElementId::from(SharedString::from(
                "ov-schedule-wt-chain-alpha-111111",
            )))
            .expect("alpha 应显示 Worktree 归属");
        let rendered_texts: Vec<String> = gpui_kit::base::test_support::texts(window)
            .into_iter()
            .map(|t| t.text().to_owned())
            .collect();
        assert!(
            rendered_texts.iter().any(|text| text == "wt-auth"),
            "应显示 Worktree 末级目录名 wt-auth"
        );
        let _ = window
            .try_find(ElementId::from(SharedString::from(
                "ov-schedule-wt-conflict-chain-alpha-111111",
            )))
            .expect("同 Worktree 并行时 alpha 应显示琥珀冲突胶囊");
        let _ = window
            .try_find(ElementId::from(SharedString::from(
                "ov-schedule-wt-conflict-chain-beta-222222",
            )))
            .expect("同 Worktree 并行时 beta 应显示琥珀冲突胶囊");
        let _ = window
            .try_find(ElementId::from(SharedString::from(
                "ov-schedule-wt-chain-gamma-333333",
            )))
            .expect("gamma 应显示未绑定提示");
        assert!(
            rendered_texts
                .iter()
                .any(|text| text == "待执行 · 未绑定 Worktree"),
            "未绑定队列应显示「待执行 · 未绑定 Worktree」"
        );
        assert!(
            window
                .try_find(ElementId::from(SharedString::from(
                    "ov-schedule-wt-conflict-chain-gamma-333333"
                )))
                .is_none(),
            "未绑定 Worktree 不应显示冲突胶囊"
        );
        let _ = window
            .try_find(ElementId::from(SharedString::from(
                "ov-schedule-append-chain-alpha-111111",
            )))
            .expect("同 Worktree 冲突不应阻断加入队列按钮");
        let _ = window
            .try_find(ElementId::from(SharedString::from(
                "ov-schedule-stop-chain-alpha-111111",
            )))
            .expect("同 Worktree 冲突不应阻断停止队列按钮");
        for (chain_id, slug) in [
            ("chain-alpha-111111", "spec-a"),
            ("chain-alpha-111111", "spec-b"),
            ("chain-alpha-111111", "spec-c"),
            ("chain-beta-222222", "spec-d"),
            ("chain-gamma-333333", "spec-e"),
        ] {
            let _ = window
                .try_find(ElementId::from(SharedString::from(format!(
                    "ov-schedule-row-{chain_id}-{slug}"
                ))))
                .expect("应渲染节点行");
        }
    }

    #[gpui_kit::test]
    fn schedule_card_renders_parallel_chains_worktree_conflict_and_open_spec(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{ElementId, SharedString};

        let read_source = Arc::new(FakeScheduleReadSource {
            schedule: Arc::new(Mutex::new(Ok(sample_parallel_schedule_view()))),
        });
        let nav_events = Arc::new(Mutex::new(Vec::new()));
        let nav_capture = Arc::clone(&nav_events);

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let window = cx.add_window(|window, cx| {
            let page = cx.new(|cx| {
                let mut page = test_overview_page_with_read_source(read_source, cx);
                page.reload_schedule(cx);
                page
            });
            cx.subscribe(&page, move |_, _, event: &NavEvent, _| {
                nav_capture.lock().expect("nav 锁").push(event.clone());
            })
            .detach();
            gpui_kit::component::Root::new(page, window, cx)
        });
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_parallel_schedule_elements(window);
            window.click(
                ElementId::from(SharedString::from(
                    "ov-schedule-row-chain-alpha-111111-spec-b-body",
                )),
                cx,
            );
        })
        .expect("多并行队列与 Worktree 断言失败");

        assert_eq!(
            *nav_events.lock().expect("nav 锁"),
            vec![NavEvent {
                target: NavTarget::SpecDetail {
                    slug: "spec-b".to_owned(),
                    view: SpecView::AcLink,
                },
                selection: None,
            }]
        );
    }

    #[gpui_kit::test]
    fn schedule_card_renders_skeleton_and_error_with_retry_recovery(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{ElementId, SharedString};

        let schedule_slot = Arc::new(Mutex::new(Err(LoadFailure {
            code: "ERR_READ",
            detail: "schedule read failed".to_owned(),
        })));
        let read_source = Arc::new(FakeScheduleReadSource {
            schedule: Arc::clone(&schedule_slot),
        });
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut entity = None;
        let window = cx.add_window(|window, cx| {
            let page = cx.new(|cx| test_overview_page_with_read_source(read_source, cx));
            entity = Some(page.clone());
            gpui_kit::component::Root::new(page, window, cx)
        });
        let page = entity.expect("页面实体应在开窗时构造");

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from(SharedString::from("ov-schedule-skeleton")))
                .expect("未完成首装载时应渲染骨架屏");
            page.update(cx, OverviewPage::reload_schedule);
        })
        .expect("骨架态断言失败");
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from(SharedString::from("ov-failure-schedule")))
                .expect("读失败应渲染错误条");
            assert!(
                window
                    .try_find(ElementId::from(SharedString::from("ov-schedule-empty")))
                    .is_none(),
                "读失败不应误报为空态"
            );
            let _ = window
                .try_find(ElementId::from(SharedString::from("ov-spec-card")))
                .expect("执行队列失败不应阻塞概览页其余区块渲染");
            *schedule_slot.lock().expect("schedule 锁") = Ok(ProjectScheduleView::default());
            window.click(ElementId::from(SharedString::from("ov-retry-schedule")), cx);
        })
        .expect("错误态与重试点击失败");
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .try_find(ElementId::from(SharedString::from("ov-failure-schedule")))
                    .is_none(),
                "重试成功后错误条应消失"
            );
            let _ = window
                .try_find(ElementId::from(SharedString::from("ov-schedule-empty")))
                .expect("重试成功后应恢复为空态");
        })
        .expect("重试恢复断言失败");
    }

    #[gpui_kit::test]
    fn schedule_card_copy_button_writes_structured_markdown_to_clipboard(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{ElementId, SharedString};

        let sample = sample_parallel_schedule_view();
        let expected_alpha = crate::pages::project::overview_data::format_schedule_copy_text(
            "proj",
            None,
            &sample.open[0],
        );
        let expected_beta = crate::pages::project::overview_data::format_schedule_copy_text(
            "proj",
            None,
            &sample.open[1],
        );
        let read_source = Arc::new(FakeScheduleReadSource {
            schedule: Arc::new(Mutex::new(Ok(sample))),
        });

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let window = cx.add_window(|window, cx| {
            let page = cx.new(|cx| {
                let mut page = test_overview_page_with_read_source(read_source, cx);
                page.reload_schedule(cx);
                page
            });
            gpui_kit::component::Root::new(page, window, cx)
        });
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(
                ElementId::from(SharedString::from("ov-schedule-copy-chain-alpha-111111")),
                cx,
            );
        })
        .expect("点击队列 alpha 复制按钮失败");
        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()),
            Some(expected_alpha)
        );

        cx.update_window(window.into(), |_, window, cx| {
            window.click(
                ElementId::from(SharedString::from("ov-schedule-copy-chain-beta-222222")),
                cx,
            );
        })
        .expect("点击队列 beta 复制按钮失败");
        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()),
            Some(expected_beta)
        );
    }

    fn sample_schedule_history() -> Vec<forge_dispatch::studio_read::ClosedScheduleSummary> {
        vec![
            forge_dispatch::studio_read::ClosedScheduleSummary {
                chain_id: "hist-stopped-111111".to_owned(),
                slugs: vec!["spec-x".to_owned(), "spec-y".to_owned()],
                done: vec!["spec-x".to_owned()],
                created_at: "2026-12-29T08:00:00Z".to_owned(),
                stopped_at: "2026-12-29T10:30:00Z".to_owned(),
                reason: Some("调整优先级".to_owned()),
                close_kind: forge_dispatch::studio_read::ScheduleCloseKind::ManualStopped,
            },
            forge_dispatch::studio_read::ClosedScheduleSummary {
                chain_id: "hist-done-222222".to_owned(),
                slugs: vec!["spec-a".to_owned(), "spec-b".to_owned()],
                done: vec!["spec-a".to_owned(), "spec-b".to_owned()],
                created_at: "2026-12-28T09:00:00Z".to_owned(),
                stopped_at: "2026-12-28T12:00:00Z".to_owned(),
                reason: Some(forge_dispatch::schedule::CHAIN_COMPLETED_REASON.to_owned()),
                close_kind: forge_dispatch::studio_read::ScheduleCloseKind::AutoCompleted,
            },
        ]
    }

    fn assert_history_entries_rendered(window: &mut gpui_kit::Window) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{ElementId, SharedString};

        let _ = window
            .try_find(ElementId::from(SharedString::from(
                "ov-schedule-history-list",
            )))
            .expect("点击展开后应渲染历史列表");
        let _ = window
            .try_find(ElementId::from(SharedString::from(
                "ov-schedule-history-row-0",
            )))
            .expect("首条历史记录应在场");
        let _ = window
            .try_find(ElementId::from(SharedString::from(
                "ov-schedule-history-row-1",
            )))
            .expect("第二条历史记录应在场");

        let expanded_texts: Vec<String> = gpui_kit::base::test_support::texts(window)
            .into_iter()
            .map(|t| t.text().to_owned())
            .collect();
        assert!(expanded_texts.iter().any(|text| text == "1/2 已完成"));
        assert!(expanded_texts.iter().any(|text| text == "✓ spec-x"));
        assert!(expanded_texts.iter().any(|text| text == "spec-y"));
        assert!(expanded_texts.iter().any(|text| text == "原因：调整优先级"));
        assert!(expanded_texts.iter().any(|text| text == "2/2 已完成"));
        assert!(expanded_texts.iter().any(|text| text == "✓ spec-a"));
        assert!(expanded_texts.iter().any(|text| text == "✓ spec-b"));
        assert!(
            !expanded_texts
                .iter()
                .any(|text| text.contains(forge_dispatch::schedule::CHAIN_COMPLETED_REASON)),
            "内部自动完成常量不应暴露给用户"
        );
    }

    #[gpui_kit::test]
    fn schedule_card_history_collapsible_toggles_and_renders_entries_in_open_and_empty_states(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{ElementId, SharedString};

        let schedule_slot = Arc::new(Mutex::new(Ok(ProjectScheduleView {
            open: Vec::new(),
            history: sample_schedule_history(),
        })));
        let read_source = Arc::new(FakeScheduleReadSource {
            schedule: Arc::clone(&schedule_slot),
        });

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut entity = None;
        let window = cx.add_window(|window, cx| {
            let page = cx.new(|cx| {
                let mut page = test_overview_page_with_read_source(read_source, cx);
                page.reload_schedule(cx);
                page
            });
            entity = Some(page.clone());
            gpui_kit::component::Root::new(page, window, cx)
        });
        let page = entity.expect("页面实体应在开窗时构造");
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from(SharedString::from("ov-schedule-empty")))
                .expect("无活跃队列时应渲染紧凑空态");
            let _ = window
                .try_find(ElementId::from(SharedString::from(
                    "ov-schedule-history-toggle",
                )))
                .expect("紧凑空态存在历史队列时应渲染折叠触发行");
            let collapsed_texts: Vec<String> = gpui_kit::base::test_support::texts(window)
                .into_iter()
                .map(|t| t.text().to_owned())
                .collect();
            assert!(
                collapsed_texts.iter().any(|text| text == "历史队列 (2)"),
                "应渲染历史队列计数标题"
            );
            assert!(
                window
                    .try_find(ElementId::from(SharedString::from(
                        "ov-schedule-history-list",
                    )))
                    .is_none(),
                "历史队列折叠区应默认收起"
            );
            window.click(
                ElementId::from(SharedString::from("ov-schedule-history-toggle")),
                cx,
            );
        })
        .expect("紧凑空态历史折叠区默认态断言失败");

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                page.read_with(cx, |p, _| p.schedule_history_expanded),
                "点击折叠触发行后应更新展开状态"
            );
            assert_history_entries_rendered(window);
            let _ = window
                .try_find(ElementId::from(SharedString::from(
                    "ov-schedule-history-slug-0-0",
                )))
                .expect("历史队列 spec slug pill 应渲染");

            let mut with_open_and_history = sample_parallel_schedule_view();
            with_open_and_history.history = sample_schedule_history();
            *schedule_slot.lock().expect("schedule 锁") = Ok(with_open_and_history);
            page.update(cx, OverviewPage::reload_schedule);
        })
        .expect("历史展开内容断言失败");
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from(SharedString::from("ov-schedule-count")))
                .expect("生效态应渲染活跃队列计数");
            let _ = window
                .try_find(ElementId::from(SharedString::from(
                    "ov-schedule-history-toggle",
                )))
                .expect("生效态底部同样应挂接历史折叠区");
            let _ = window
                .try_find(ElementId::from(SharedString::from(
                    "ov-schedule-history-list",
                )))
                .expect("已展开状态下切换至生效态仍应展示历史列表");
        })
        .expect("生效态挂接历史折叠区断言失败");
    }

    struct FakeScheduleDialogReadSource {
        schedule: Arc<Mutex<Result<ProjectScheduleView, LoadFailure>>>,
        schedulable: Arc<Mutex<Result<Vec<SchedulableSpecRow>, LoadFailure>>>,
    }

    impl crate::pages::project::overview_data::OverviewReadSource for FakeScheduleDialogReadSource {
        fn kpi(
            &self,
            _: &str,
        ) -> Result<crate::pages::project::overview_data::KpiCounts, LoadFailure> {
            Ok(crate::pages::project::overview_data::KpiCounts {
                pending_decisions: 0,
                awaiting_acceptance_specs: 0,
                active_specs: 0,
                ac_met: 0,
                ac_total: 0,
                open_bugs: 0,
                running_workers: 0,
                max_slots: 0,
            })
        }

        fn workers(
            &self,
            _: &str,
        ) -> Result<Vec<forge_dispatch::studio_read::WorkerCard>, LoadFailure> {
            Ok(Vec::new())
        }

        fn attempt_page(
            &self,
            _: &str,
            _: u64,
        ) -> Result<forge_dispatch::studio_read::AttemptPage, LoadFailure> {
            Ok(forge_dispatch::studio_read::AttemptPage {
                rows: Vec::new(),
                total: 0,
            })
        }

        fn spec_page(
            &self,
            _: &str,
            _: Option<&str>,
            _: u64,
        ) -> Result<forge_dispatch::studio_read::SpecCardPage, LoadFailure> {
            Ok(forge_dispatch::studio_read::SpecCardPage {
                rows: Vec::new(),
                total: 0,
            })
        }

        fn worker_detail(
            &self,
            _: &str,
        ) -> Result<crate::pages::project::overview_data::WorkerDetailView, LoadFailure> {
            Err(LoadFailure {
                code: "ERR_NOT_FOUND",
                detail: "unused".to_owned(),
            })
        }

        fn schedule(&self, _: &str) -> Result<ProjectScheduleView, LoadFailure> {
            self.schedule.lock().expect("schedule 锁").clone()
        }

        fn schedulable_specs(&self, _: &str) -> Result<Vec<SchedulableSpecRow>, LoadFailure> {
            self.schedulable.lock().expect("schedulable 锁").clone()
        }
    }

    struct FakeScheduleWrite {
        calls: Arc<Mutex<Vec<String>>>,
        fail: Option<WriteFailure>,
        schedule: Arc<Mutex<Result<ProjectScheduleView, LoadFailure>>>,
    }

    impl ScheduleWrite for FakeScheduleWrite {
        fn create_chain(&self, project_key: &str, slugs: &[String]) -> Result<(), WriteFailure> {
            self.calls
                .lock()
                .expect("calls 锁")
                .push(format!("create:{project_key}:{}", slugs.join(",")));
            if let Some(err) = &self.fail {
                return Err(err.clone());
            }
            let mut guard = self.schedule.lock().expect("schedule 锁");
            if let Ok(view) = guard.as_mut() {
                let nodes = slugs
                    .iter()
                    .enumerate()
                    .map(|(ix, slug)| {
                        sample_schedule_node(slug, slug, Some("in_progress"), 0, 2, false, ix == 0)
                    })
                    .collect();
                view.open.push(OpenScheduleView {
                    chain_id: "created-chain-1".to_owned(),
                    created_at: "2026-12-30T00:00:00Z".to_owned(),
                    head: slugs.first().cloned(),
                    worktree: None,
                    worktree_conflict: false,
                    nodes,
                });
            }
            Ok(())
        }

        fn update_chain(
            &self,
            project_key: &str,
            chain_id: &str,
            append: &[String],
            remove: &[String],
        ) -> Result<(), WriteFailure> {
            self.calls.lock().expect("calls 锁").push(format!(
                "update:{project_key}:{chain_id}:+{}:-{}",
                append.join(","),
                remove.join(",")
            ));
            if let Some(err) = &self.fail {
                return Err(err.clone());
            }
            let mut guard = self.schedule.lock().expect("schedule 锁");
            if let Ok(view) = guard.as_mut() {
                apply_fake_chain_update(view, chain_id, append, remove);
            }
            Ok(())
        }

        fn reorder_chain(
            &self,
            project_key: &str,
            chain_id: &str,
            slugs: &[String],
        ) -> Result<(), WriteFailure> {
            self.calls.lock().expect("calls 锁").push(format!(
                "reorder:{project_key}:{chain_id}:{}",
                slugs.join(",")
            ));
            if let Some(err) = &self.fail {
                return Err(err.clone());
            }
            let mut guard = self.schedule.lock().expect("schedule 锁");
            if let Ok(view) = guard.as_mut() {
                apply_fake_chain_reorder(view, chain_id, slugs);
            }
            Ok(())
        }

        fn stop_chain(
            &self,
            project_key: &str,
            chain_id: &str,
            reason: &str,
        ) -> Result<(), WriteFailure> {
            self.calls
                .lock()
                .expect("calls 锁")
                .push(format!("stop:{project_key}:{chain_id}:{reason}"));
            if let Some(err) = &self.fail {
                return Err(err.clone());
            }
            let mut guard = self.schedule.lock().expect("schedule 锁");
            if let Ok(view) = guard.as_mut()
                && let Some(pos) = view.open.iter().position(|c| c.chain_id == chain_id)
            {
                let closed = view.open.remove(pos);
                let slugs = closed.nodes.iter().map(|n| n.slug.clone()).collect();
                let done = closed
                    .nodes
                    .iter()
                    .filter(|n| n.done)
                    .map(|n| n.slug.clone())
                    .collect();
                view.history.insert(
                    0,
                    super::ClosedScheduleSummary {
                        chain_id: closed.chain_id,
                        slugs,
                        done,
                        created_at: closed.created_at,
                        stopped_at: "2026-12-30T02:00:00Z".to_owned(),
                        reason: Some(reason.to_owned()),
                        close_kind: forge_dispatch::studio_read::ScheduleCloseKind::ManualStopped,
                    },
                );
            }
            Ok(())
        }
    }

    fn apply_fake_chain_update(
        view: &mut ProjectScheduleView,
        chain_id: &str,
        append: &[String],
        remove: &[String],
    ) {
        let Some(pos) = view.open.iter().position(|c| c.chain_id == chain_id) else {
            return;
        };
        let chain = &mut view.open[pos];
        for slug in append {
            chain.nodes.push(sample_schedule_node(
                slug,
                slug,
                Some("approved"),
                0,
                1,
                false,
                false,
            ));
        }
        if remove.is_empty() {
            return;
        }
        chain.nodes.retain(|n| !remove.iter().any(|r| r == &n.slug));
        let first_pending = chain.nodes.iter().find(|n| !n.done).map(|n| n.slug.clone());
        for node in &mut chain.nodes {
            node.is_head = first_pending.as_deref() == Some(node.slug.as_str());
        }
        chain.head = first_pending.clone();
        if first_pending.is_some() {
            return;
        }
        let closed = view.open.remove(pos);
        let slugs = closed.nodes.iter().map(|n| n.slug.clone()).collect();
        let done = closed
            .nodes
            .iter()
            .filter(|n| n.done)
            .map(|n| n.slug.clone())
            .collect();
        view.history.insert(
            0,
            super::ClosedScheduleSummary {
                chain_id: closed.chain_id,
                slugs,
                done,
                created_at: closed.created_at,
                stopped_at: "2026-12-30T01:00:00Z".to_owned(),
                reason: Some(super::CHAIN_COMPLETED_REASON.to_owned()),
                close_kind: forge_dispatch::studio_read::ScheduleCloseKind::AutoCompleted,
            },
        );
    }

    fn apply_fake_chain_reorder(view: &mut ProjectScheduleView, chain_id: &str, slugs: &[String]) {
        let Some(chain) = view.open.iter_mut().find(|c| c.chain_id == chain_id) else {
            return;
        };
        let mut reordered: Vec<_> = slugs
            .iter()
            .filter_map(|slug| chain.nodes.iter().find(|n| &n.slug == slug).cloned())
            .collect();
        let first_pending = reordered.iter().find(|n| !n.done).map(|n| n.slug.clone());
        for node in &mut reordered {
            node.is_head = first_pending.as_deref() == Some(node.slug.as_str());
        }
        chain.head = first_pending;
        chain.nodes = reordered;
    }

    fn sample_schedulable_row(
        slug: &str,
        title: &str,
        status: &str,
        task_done: u64,
        task_total: u64,
    ) -> SchedulableSpecRow {
        SchedulableSpecRow {
            slug: slug.to_owned(),
            title: title.to_owned(),
            status: status.to_owned(),
            task_done,
            task_total,
        }
    }

    struct ScheduleDialogTestHarness {
        window: gpui_kit::WindowHandle<gpui_kit::component::Root>,
        page: gpui_kit::Entity<OverviewPage>,
        calls: Arc<Mutex<Vec<String>>>,
    }

    fn setup_schedule_dialog_test_window(
        cx: &mut gpui_kit::TestAppContext,
        initial: ProjectScheduleView,
        candidates: Vec<SchedulableSpecRow>,
        fail: Option<WriteFailure>,
    ) -> ScheduleDialogTestHarness {
        let schedule_slot = Arc::new(Mutex::new(Ok(initial)));
        let schedulable_slot = Arc::new(Mutex::new(Ok(candidates)));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let read_source = Arc::new(FakeScheduleDialogReadSource {
            schedule: Arc::clone(&schedule_slot),
            schedulable: schedulable_slot,
        });
        let writer: SharedScheduleWrite = Arc::new(FakeScheduleWrite {
            calls: Arc::clone(&calls),
            fail,
            schedule: schedule_slot,
        });

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut entity = None;
        let window = cx.add_window(|window, cx| {
            let page = cx.new(|cx| {
                let mut page = test_overview_page_with_read_source(read_source, cx);
                page.schedule_write = Some(writer);
                page.reload_schedule(cx);
                page
            });
            entity = Some(page.clone());
            gpui_kit::component::Root::new(page, window, cx)
        });
        let page = entity.expect("页面实体应在开窗时构造");
        cx.run_until_parked();
        ScheduleDialogTestHarness {
            window,
            page,
            calls,
        }
    }

    fn assert_create_dialog_candidates(window: &mut gpui_kit::Window) {
        use gpui_kit::ElementId;
        use gpui_kit::test::TestWindowExt as _;

        let _ = window
            .try_find(ElementId::from("ov-schedule-create-dialog"))
            .expect("创建队列对话框应在场");
        let _ = window
            .try_find(ElementId::from(
                "ov-schedule-dialog-candidate-spec-progress",
            ))
            .expect("in_progress 候选应在场");
        let _ = window
            .try_find(ElementId::from(
                "ov-schedule-dialog-candidate-spec-approved",
            ))
            .expect("approved 候选应在场");
        let _ = window
            .try_find(ElementId::from(
                "ov-schedule-dialog-candidate-done-in-other",
            ))
            .expect("其他活跃队列已完成项应允许编入新队列");
        assert!(
            window
                .try_find(ElementId::from(
                    "ov-schedule-dialog-candidate-active-in-other"
                ))
                .is_none(),
            "其他活跃队列未完成项应被剔除"
        );
        assert!(
            window
                .try_find(ElementId::from(
                    "ov-schedule-dialog-candidate-spec-completed"
                ))
                .is_none(),
            "已完成规格应被剔除"
        );
        let progress_y = window
            .try_find(ElementId::from(
                "ov-schedule-dialog-candidate-spec-progress",
            ))
            .expect("spec-progress bounds")
            .bounds()
            .origin
            .y;
        let approved_y = window
            .try_find(ElementId::from(
                "ov-schedule-dialog-candidate-spec-approved",
            ))
            .expect("spec-approved bounds")
            .bounds()
            .origin
            .y;
        assert!(progress_y < approved_y, "in_progress 应排在 approved 之前");
    }

    fn sample_schedule_chain(
        chain_id: &str,
        head: Option<&str>,
        nodes: Vec<forge_dispatch::studio_read::ScheduleNodeView>,
    ) -> OpenScheduleView {
        OpenScheduleView {
            chain_id: chain_id.to_owned(),
            created_at: "2026-12-30T00:00:00Z".to_owned(),
            head: head.map(str::to_owned),
            worktree: None,
            worktree_conflict: false,
            nodes,
        }
    }

    #[expect(clippy::too_many_lines, reason = "端到端交互测试流程完整校验")]
    #[gpui_kit::test]
    fn create_schedule_dialog_filters_sorts_reorders_and_creates_chain(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{ElementId, SharedString};

        let initial = ProjectScheduleView {
            open: vec![sample_schedule_chain(
                "existing-chain-1",
                Some("active-in-other"),
                vec![
                    sample_schedule_node(
                        "done-in-other",
                        "其他链已完成",
                        Some("in_progress"),
                        2,
                        2,
                        true,
                        false,
                    ),
                    sample_schedule_node(
                        "active-in-other",
                        "其他链未完成",
                        Some("in_progress"),
                        1,
                        3,
                        false,
                        true,
                    ),
                ],
            )],
            history: Vec::new(),
        };
        let candidates = vec![
            sample_schedulable_row("spec-approved", "已批准规格", "approved", 0, 2),
            sample_schedulable_row("active-in-other", "其他链未完成", "in_progress", 1, 3),
            sample_schedulable_row("done-in-other", "其他链已完成", "in_progress", 2, 2),
            sample_schedulable_row("spec-progress", "实现中规格", "in_progress", 1, 4),
            sample_schedulable_row("spec-completed", "已完成规格", "completed", 3, 3),
        ];
        let ScheduleDialogTestHarness {
            window,
            page,
            calls,
        } = setup_schedule_dialog_test_window(cx, initial, candidates, None);

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(ElementId::from("ov-schedule-create"), cx);
            window.render_frame(cx);
        })
        .expect("点击新建队列按钮");
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_create_dialog_candidates(window);

            window.click(ElementId::from("ov-schedule-create-confirm"), cx);
            window.render_frame(cx);
            assert!(
                calls.lock().expect("calls 锁").is_empty(),
                "未选时应禁用确认"
            );

            window.click(
                ElementId::from("ov-schedule-dialog-check-spec-approved"),
                cx,
            );
            window.click(
                ElementId::from("ov-schedule-dialog-check-spec-progress"),
                cx,
            );
            window.render_frame(cx);

            window.click(ElementId::from("ov-schedule-dialog-up-spec-progress"), cx);
            window.render_frame(cx);

            let first_y = window
                .try_find(ElementId::from("ov-schedule-dialog-selected-spec-progress"))
                .expect("selected progress bounds")
                .bounds()
                .origin
                .y;
            let second_y = window
                .try_find(ElementId::from("ov-schedule-dialog-selected-spec-approved"))
                .expect("selected approved bounds")
                .bounds()
                .origin
                .y;
            assert!(first_y < second_y, "上移后 spec-progress 应位于首位");

            window.click(ElementId::from("ov-schedule-create-confirm"), cx);
            window.render_frame(cx);
        })
        .expect("创建队列勾选排序并提交");
        cx.run_until_parked();

        assert_eq!(
            *calls.lock().expect("calls 锁"),
            vec!["create:proj:spec-progress,spec-approved".to_owned()]
        );
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(page.read_with(cx, |p, _| p.schedule().open.len()), 2);
            let _ = window
                .try_find(ElementId::from(SharedString::from(
                    "ov-schedule-chain-created-chain-1",
                )))
                .expect("提交后应刷新并渲染新创建的队列子卡");

            window.click(ElementId::from("ov-schedule-create"), cx);
            window.render_frame(cx);
        })
        .expect("刷新并再次开窗验证草稿清空");
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .try_find(ElementId::from("ov-schedule-dialog-selected-spec-progress"))
                    .is_none(),
                "再次打开创建弹窗时已选草稿态应已清空"
            );
            window.click(ElementId::from("ov-schedule-create-cancel"), cx);
        })
        .expect("关闭创建弹窗");
    }

    fn assert_append_dialog_candidates(window: &mut gpui_kit::Window) {
        use gpui_kit::ElementId;
        use gpui_kit::test::TestWindowExt as _;

        let _ = window
            .try_find(ElementId::from("ov-schedule-append-dialog"))
            .expect("加入队列对话框应在场");
        assert!(
            window
                .try_find(ElementId::from("ov-schedule-dialog-candidate-done-c1"))
                .is_none(),
            "目标队列已有已完成项也应排除"
        );
        assert!(
            window
                .try_find(ElementId::from("ov-schedule-dialog-candidate-pending-c1"))
                .is_none(),
            "目标队列已有未完成项应排除"
        );
        assert!(
            window
                .try_find(ElementId::from("ov-schedule-dialog-candidate-pending-c2"))
                .is_none(),
            "其他活跃队列未完成项应排除"
        );
        let _ = window
            .try_find(ElementId::from("ov-schedule-dialog-candidate-done-c2"))
            .expect("其他活跃队列已完成项应可选");
        let _ = window
            .try_find(ElementId::from(
                "ov-schedule-dialog-candidate-free-approved",
            ))
            .expect("空闲已批准规格应可选");
    }

    #[expect(clippy::too_many_lines, reason = "端到端交互测试流程完整校验")]
    #[gpui_kit::test]
    fn append_schedule_dialog_excludes_target_and_other_pending_and_appends(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{ElementId, SharedString};

        let initial = ProjectScheduleView {
            open: vec![
                sample_schedule_chain(
                    "c1",
                    Some("pending-c1"),
                    vec![
                        sample_schedule_node(
                            "done-c1",
                            "目标已完成",
                            Some("in_progress"),
                            1,
                            1,
                            true,
                            false,
                        ),
                        sample_schedule_node(
                            "pending-c1",
                            "目标未完成",
                            Some("in_progress"),
                            0,
                            2,
                            false,
                            true,
                        ),
                    ],
                ),
                sample_schedule_chain(
                    "c2",
                    Some("pending-c2"),
                    vec![
                        sample_schedule_node(
                            "done-c2",
                            "他链已完成",
                            Some("in_progress"),
                            1,
                            1,
                            true,
                            false,
                        ),
                        sample_schedule_node(
                            "pending-c2",
                            "他链未完成",
                            Some("in_progress"),
                            0,
                            2,
                            false,
                            true,
                        ),
                    ],
                ),
            ],
            history: Vec::new(),
        };
        let candidates = vec![
            sample_schedulable_row("done-c1", "目标已完成", "in_progress", 1, 1),
            sample_schedulable_row("pending-c1", "目标未完成", "in_progress", 0, 2),
            sample_schedulable_row("done-c2", "他链已完成", "in_progress", 1, 1),
            sample_schedulable_row("pending-c2", "他链未完成", "in_progress", 0, 2),
            sample_schedulable_row("free-approved", "空闲已批准", "approved", 0, 2),
        ];
        let ScheduleDialogTestHarness {
            window,
            page,
            calls,
        } = setup_schedule_dialog_test_window(cx, initial, candidates, None);

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(
                ElementId::from(SharedString::from("ov-schedule-append-c1")),
                cx,
            );
            window.render_frame(cx);
        })
        .expect("点击加入队列按钮");
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_append_dialog_candidates(window);

            window.click(ElementId::from("ov-schedule-dialog-check-done-c2"), cx);
            window.click(
                ElementId::from("ov-schedule-dialog-check-free-approved"),
                cx,
            );
            window.render_frame(cx);
            window.click(ElementId::from("ov-schedule-dialog-down-done-c2"), cx);
            window.render_frame(cx);
            window.click(ElementId::from("ov-schedule-append-confirm"), cx);
            window.render_frame(cx);
        })
        .expect("加入队列勾选调序并提交");
        cx.run_until_parked();

        assert_eq!(
            *calls.lock().expect("calls 锁"),
            vec!["update:proj:c1:+free-approved,done-c2:-".to_owned()]
        );
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let c1_len = page.read_with(cx, |p, _| p.schedule().open[0].nodes.len());
            assert_eq!(c1_len, 4, "提交后目标队列应刷新并追加 2 项");
        })
        .expect("加入队列后刷新断言");
    }

    #[gpui_kit::test]
    fn schedule_spec_dialog_shows_empty_state_and_distinguishes_read_failure(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::ElementId;
        use gpui_kit::test::TestWindowExt as _;

        let schedule_slot = Arc::new(Mutex::new(Ok(ProjectScheduleView::default())));
        let schedulable_slot = Arc::new(Mutex::new(Err(LoadFailure {
            code: "ERR_STUDIO_READ_INTERNAL",
            detail: "db error".to_owned(),
        })));
        let read_source = Arc::new(FakeScheduleDialogReadSource {
            schedule: Arc::clone(&schedule_slot),
            schedulable: Arc::clone(&schedulable_slot),
        });

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let window = cx.add_window(|window, cx| {
            let page = cx.new(|cx| {
                let mut page = test_overview_page_with_read_source(read_source, cx);
                page.reload_schedule(cx);
                page
            });
            gpui_kit::component::Root::new(page, window, cx)
        });
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(ElementId::from("ov-schedule-create"), cx);
            window.render_frame(cx);
        })
        .expect("打开创建队列弹窗");
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from("ov-schedule-dialog-failure"))
                .expect("读失败应展示错误条");
            assert!(
                window
                    .try_find(ElementId::from("ov-schedule-dialog-empty"))
                    .is_none(),
                "读失败不应落空态"
            );
            window.click(ElementId::from("ov-schedule-create-cancel"), cx);
            window.render_frame(cx);
        })
        .expect("读失败态断言");

        *schedulable_slot.lock().expect("schedulable 锁") = Ok(Vec::new());
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(ElementId::from("ov-schedule-create"), cx);
            window.render_frame(cx);
        })
        .expect("再次打开创建队列弹窗");
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from("ov-schedule-dialog-empty"))
                .expect("无候选规格应展示空态提示");
        })
        .expect("空态断言");
    }

    #[gpui_kit::test]
    fn schedule_spec_dialog_write_failure_keeps_schedule_unchanged(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::ElementId;
        use gpui_kit::test::TestWindowExt as _;

        let schedule_slot = Arc::new(Mutex::new(Ok(ProjectScheduleView::default())));
        let schedulable_slot = Arc::new(Mutex::new(Ok(vec![sample_schedulable_row(
            "spec-a",
            "规格 A",
            "in_progress",
            1,
            2,
        )])));
        let calls = Arc::new(Mutex::new(Vec::new()));
        let read_source = Arc::new(FakeScheduleDialogReadSource {
            schedule: Arc::clone(&schedule_slot),
            schedulable: Arc::clone(&schedulable_slot),
        });
        let writer: SharedScheduleWrite = Arc::new(FakeScheduleWrite {
            calls: Arc::clone(&calls),
            fail: Some(WriteFailure {
                code: "ERR_SCHEDULE_SLUG_CONFLICT".to_owned(),
                detail: "conflict".to_owned(),
            }),
            schedule: Arc::clone(&schedule_slot),
        });

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut entity = None;
        let window = cx.add_window(|window, cx| {
            let page = cx.new(|cx| {
                let mut page = test_overview_page_with_read_source(read_source, cx);
                page.schedule_write = Some(writer);
                page.reload_schedule(cx);
                page
            });
            entity = Some(page.clone());
            gpui_kit::component::Root::new(page, window, cx)
        });
        let page = entity.expect("页面实体应在开窗时构造");
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(ElementId::from("ov-schedule-create"), cx);
            window.render_frame(cx);
        })
        .expect("打开创建弹窗");
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(ElementId::from("ov-schedule-dialog-check-spec-a"), cx);
            window.render_frame(cx);
            window.click(ElementId::from("ov-schedule-create-confirm"), cx);
            window.render_frame(cx);
        })
        .expect("触发写入失败");
        cx.run_until_parked();

        assert_eq!(
            *calls.lock().expect("calls 锁"),
            vec!["create:proj:spec-a".to_owned()]
        );
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                !page.read_with(cx, |p, _| p.schedule_inflight),
                "写失败后应释放防重入锁"
            );
            assert!(
                page.read_with(cx, |p, _| p.schedule().open.is_empty()),
                "写失败应保持原队列不变"
            );
        })
        .expect("写失败态断言");
    }

    #[gpui_kit::test]
    fn schedule_spec_dialog_search_remove_and_drop_reorder_work(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::ElementId;
        use gpui_kit::component::WindowExt as _;
        use gpui_kit::test::TestWindowExt as _;

        let ScheduleDialogTestHarness { window, page, .. } = setup_schedule_dialog_test_window(
            cx,
            ProjectScheduleView::default(),
            vec![
                sample_schedulable_row("spec-alpha", "Alpha Spec", "in_progress", 1, 2),
                sample_schedulable_row("spec-beta", "Beta Spec", "approved", 0, 1),
                sample_schedulable_row("spec-gamma", "Gamma Spec", "approved", 0, 3),
            ],
            None,
        );

        let dialog_state = cx
            .update_window(window.into(), |_, window, cx| {
                let state = cx.new(|cx| {
                    let mut s = super::ScheduleSpecDialogState::new(
                        super::ScheduleSpecDialogMode::Create {
                            has_open_chains: false,
                        },
                        window,
                        cx,
                    );
                    s.loading = false;
                    s.candidates = vec![
                        sample_schedulable_row("spec-alpha", "Alpha Spec", "in_progress", 1, 2),
                        sample_schedulable_row("spec-beta", "Beta Spec", "approved", 0, 1),
                        sample_schedulable_row("spec-gamma", "Gamma Spec", "approved", 0, 3),
                    ];
                    s
                });
                state.update(cx, |s, cx| {
                    s.search_input
                        .update(cx, |input, cx| input.set_value("beta", window, cx));
                    assert_eq!(s.filtered_candidates(cx).len(), 1);
                    assert_eq!(s.filtered_candidates(cx)[0].slug, "spec-beta");

                    s.search_input
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    s.toggle_candidate("spec-alpha", true, cx);
                    s.toggle_candidate("spec-beta", true, cx);
                    s.toggle_candidate("spec-gamma", true, cx);
                    s.move_selected_by_drop("spec-gamma", "spec-alpha", cx);
                    assert_eq!(
                        s.selected_slugs,
                        vec![
                            "spec-gamma".to_owned(),
                            "spec-alpha".to_owned(),
                            "spec-beta".to_owned()
                        ]
                    );
                    s.remove_selected("spec-beta", cx);
                    assert_eq!(
                        s.selected_slugs,
                        vec!["spec-gamma".to_owned(), "spec-alpha".to_owned()]
                    );
                });
                let flag = Rc::new(Cell::new(true));
                let page_weak = page.downgrade();
                let state_for_dialog = state.clone();
                window.open_dialog(cx, move |dialog, _, cx| {
                    super::build_schedule_spec_dialog(
                        dialog,
                        &state_for_dialog,
                        &page_weak,
                        &flag,
                        false,
                        cx,
                    )
                });
                window.render_frame(cx);
                let _ = window
                    .try_find(ElementId::from("ov-schedule-dialog-remove-spec-gamma"))
                    .expect("移除按钮应在场");
                window.click(ElementId::from("ov-schedule-dialog-remove-spec-gamma"), cx);
                window.render_frame(cx);
                state
            })
            .expect("搜索、拖拽与移除断言");

        assert_eq!(
            dialog_state.read_with(cx, |s, _| s.selected_slugs.clone()),
            vec!["spec-alpha".to_owned()]
        );
    }

    fn sample_dual_schedule_view() -> ProjectScheduleView {
        ProjectScheduleView {
            open: vec![
                sample_schedule_chain(
                    "c1",
                    Some("wt-a"),
                    vec![
                        sample_schedule_node(
                            "done-a",
                            "Done A",
                            Some("completed"),
                            2,
                            2,
                            true,
                            false,
                        ),
                        sample_schedule_node(
                            "cur-b",
                            "Current B",
                            Some("in_progress"),
                            1,
                            3,
                            false,
                            true,
                        ),
                        sample_schedule_node(
                            "next-c",
                            "Next C",
                            Some("approved"),
                            0,
                            2,
                            false,
                            false,
                        ),
                    ],
                ),
                sample_schedule_chain(
                    "c2",
                    Some("wt-b"),
                    vec![
                        sample_schedule_node(
                            "c2-head",
                            "C2 Head",
                            Some("in_progress"),
                            0,
                            1,
                            false,
                            true,
                        ),
                        sample_schedule_node(
                            "c2-next",
                            "C2 Next",
                            Some("approved"),
                            0,
                            1,
                            false,
                            false,
                        ),
                    ],
                ),
            ],
            history: vec![],
        }
    }

    #[gpui_kit::test]
    fn schedule_row_move_buttons_and_drop_reorder_respect_chain_isolation_and_done_rows(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::ElementId;
        use gpui_kit::test::TestWindowExt as _;

        let ScheduleDialogTestHarness {
            window,
            page,
            calls,
        } = setup_schedule_dialog_test_window(cx, sample_dual_schedule_view(), vec![], None);

        let _ = cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .try_find(ElementId::from("ov-schedule-up-c1-done-a"))
                    .is_none()
            );
            assert!(
                window
                    .try_find(ElementId::from("ov-schedule-down-c1-done-a"))
                    .is_none()
            );
            assert!(
                window
                    .try_find(ElementId::from("ov-schedule-remove-c1-done-a"))
                    .is_none()
            );

            window.click(ElementId::from("ov-schedule-up-c1-cur-b"), cx);
            window.click(ElementId::from("ov-schedule-down-c1-next-c"), cx);
            assert!(calls.lock().expect("calls 锁").is_empty());

            window.click(ElementId::from("ov-schedule-down-c1-cur-b"), cx);
        });
        cx.run_until_parked();

        assert_eq!(
            calls.lock().expect("calls 锁").clone(),
            vec!["reorder:proj:c1:done-a,next-c,cur-b".to_owned()]
        );
        let c1_after_move: Vec<(String, bool, bool)> = page.read_with(cx, |p, _| {
            p.schedule().open[0]
                .nodes
                .iter()
                .map(|n| (n.slug.clone(), n.done, n.is_head))
                .collect()
        });
        assert_eq!(
            c1_after_move,
            vec![
                ("done-a".to_owned(), true, false),
                ("next-c".to_owned(), false, true),
                ("cur-b".to_owned(), false, false),
            ]
        );

        let _ = cx.update_window(window.into(), |_, window, cx| {
            page.update(cx, |p, cx| {
                p.reorder_schedule_node_by_drop("c1", "cur-b", "done-a", window, cx);
                p.reorder_schedule_node_by_drop("c1", "cur-b", "c2-head", window, cx);
            });
        });
        cx.run_until_parked();
        assert_eq!(calls.lock().expect("calls 锁").len(), 1);

        let _ = cx.update_window(window.into(), |_, window, cx| {
            page.update(cx, |p, cx| {
                p.reorder_schedule_node_by_drop("c1", "cur-b", "next-c", window, cx);
            });
        });
        cx.run_until_parked();

        assert_eq!(
            calls.lock().expect("calls 锁").last().cloned(),
            Some("reorder:proj:c1:done-a,cur-b,next-c".to_owned())
        );
        let c2_slugs: Vec<String> = page.read_with(cx, |p, _| {
            p.schedule().open[1]
                .nodes
                .iter()
                .map(|n| n.slug.clone())
                .collect()
        });
        assert_eq!(c2_slugs, vec!["c2-head".to_owned(), "c2-next".to_owned()]);
    }

    #[gpui_kit::test]
    fn schedule_row_remove_refreshes_and_auto_closes_last_pending_without_affecting_other_chains(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::ElementId;
        use gpui_kit::test::TestWindowExt as _;

        let ScheduleDialogTestHarness {
            window,
            page,
            calls,
        } = setup_schedule_dialog_test_window(cx, sample_dual_schedule_view(), vec![], None);

        let _ = cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(ElementId::from("ov-schedule-remove-c1-next-c"), cx);
        });
        cx.run_until_parked();

        assert_eq!(
            calls.lock().expect("calls 锁").clone(),
            vec!["update:proj:c1:+:-next-c".to_owned()]
        );
        assert_eq!(
            page.read_with(cx, |p, _| p.schedule().open[0].nodes.len()),
            2
        );

        let _ = cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(ElementId::from("ov-schedule-remove-c1-cur-b"), cx);
        });
        cx.run_until_parked();

        assert_eq!(
            calls.lock().expect("calls 锁").last().cloned(),
            Some("update:proj:c1:+:-cur-b".to_owned())
        );
        let (open_ids, history_ids): (Vec<String>, Vec<String>) = page.read_with(cx, |p, _| {
            (
                p.schedule()
                    .open
                    .iter()
                    .map(|c| c.chain_id.clone())
                    .collect(),
                p.schedule()
                    .history
                    .iter()
                    .map(|h| h.chain_id.clone())
                    .collect(),
            )
        });
        assert_eq!(open_ids, vec!["c2".to_owned()]);
        assert_eq!(history_ids, vec!["c1".to_owned()]);
    }

    #[gpui_kit::test]
    fn schedule_row_remove_disabled_when_single_node_remains(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::ElementId;
        use gpui_kit::test::TestWindowExt as _;

        let initial = ProjectScheduleView {
            open: vec![sample_schedule_chain(
                "c1",
                None,
                vec![sample_schedule_node(
                    "only-a",
                    "Only A",
                    Some("in_progress"),
                    1,
                    3,
                    false,
                    true,
                )],
            )],
            history: vec![],
        };
        let ScheduleDialogTestHarness { window, calls, .. } =
            setup_schedule_dialog_test_window(cx, initial, vec![], None);

        let _ = cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from("ov-schedule-remove-c1-only-a"))
                .expect("仅剩 1 项时移出按钮仍在场");
            window.click(ElementId::from("ov-schedule-remove-c1-only-a"), cx);
            window.click(ElementId::from("ov-schedule-up-c1-only-a"), cx);
            window.click(ElementId::from("ov-schedule-down-c1-only-a"), cx);
        });
        cx.run_until_parked();

        assert!(calls.lock().expect("calls 锁").is_empty());
    }

    #[gpui_kit::test]
    fn schedule_row_write_failure_shows_error_and_preserves_state(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::ElementId;
        use gpui_kit::test::TestWindowExt as _;

        let initial = ProjectScheduleView {
            open: vec![sample_schedule_chain(
                "c1",
                None,
                vec![
                    sample_schedule_node(
                        "cur-b",
                        "Current B",
                        Some("in_progress"),
                        1,
                        3,
                        false,
                        true,
                    ),
                    sample_schedule_node("next-c", "Next C", Some("approved"), 0, 2, false, false),
                ],
            )],
            history: vec![],
        };
        let ScheduleDialogTestHarness {
            window,
            page,
            calls,
        } = setup_schedule_dialog_test_window(
            cx,
            initial,
            vec![],
            Some(WriteFailure {
                code: "ERR_SCHEDULE_REORDER_MISMATCH".to_owned(),
                detail: "模拟写失败".to_owned(),
            }),
        );

        let _ = cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(ElementId::from("ov-schedule-down-c1-cur-b"), cx);
        });
        cx.run_until_parked();

        assert_eq!(
            calls.lock().expect("calls 锁").clone(),
            vec!["reorder:proj:c1:next-c,cur-b".to_owned()]
        );
        let slugs: Vec<String> = page.read_with(cx, |p, _| {
            assert!(!p.schedule_inflight);
            p.schedule().open[0]
                .nodes
                .iter()
                .map(|n| n.slug.clone())
                .collect()
        });
        assert_eq!(slugs, vec!["cur-b".to_owned(), "next-c".to_owned()]);
    }

    fn set_stop_dialog_reason_and_confirm(
        page: &gpui_kit::Entity<OverviewPage>,
        reason: &str,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::App,
    ) {
        use gpui_kit::ElementId;
        use gpui_kit::test::TestWindowExt as _;

        let dialog_state = page
            .read_with(cx, |p, _| p.schedule_stop_dialog_state.clone())
            .expect("停止队列弹窗状态应存在");
        dialog_state.update(cx, |s, cx| {
            s.reason_input
                .update(cx, |input, cx| input.set_value(reason, window, cx));
        });
        window.render_frame(cx);
        window.click(ElementId::from("ov-schedule-stop-confirm"), cx);
    }

    #[gpui_kit::test]
    fn schedule_stop_dialog_requires_reason_closes_only_target_chain_and_resets_to_empty(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::ElementId;
        use gpui_kit::test::TestWindowExt as _;

        let ScheduleDialogTestHarness {
            window,
            page,
            calls,
        } = setup_schedule_dialog_test_window(cx, sample_dual_schedule_view(), vec![], None);

        let _ = cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(ElementId::from("ov-schedule-stop-c1"), cx);
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from("ov-schedule-stop-dialog"))
                .expect("停止队列确认框应打开");
            let _ = window
                .try_find(ElementId::from("ov-schedule-stop-warning"))
                .expect("停止队列警告条应展示");
            let _ = window
                .try_find(ElementId::from("ov-schedule-stop-summary"))
                .expect("目标队列摘要应展示");
            window.click(ElementId::from("ov-schedule-stop-confirm"), cx);
        });
        cx.run_until_parked();
        assert!(calls.lock().expect("calls 锁").is_empty());

        let _ = cx.update_window(window.into(), |_, window, cx| {
            set_stop_dialog_reason_and_confirm(&page, "   \t ", window, cx);
        });
        cx.run_until_parked();
        assert!(calls.lock().expect("calls 锁").is_empty());

        let _ = cx.update_window(window.into(), |_, window, cx| {
            set_stop_dialog_reason_and_confirm(&page, "调整优先级", window, cx);
        });
        cx.run_until_parked();

        assert_eq!(
            calls.lock().expect("calls 锁").clone(),
            vec!["stop:proj:c1:调整优先级".to_owned()]
        );
        let (open_ids, history_len, history_reason) = page.read_with(cx, |p, _| {
            (
                p.schedule()
                    .open
                    .iter()
                    .map(|c| c.chain_id.clone())
                    .collect::<Vec<_>>(),
                p.schedule().history.len(),
                p.schedule().history.first().and_then(|h| h.reason.clone()),
            )
        });
        assert_eq!(open_ids, vec!["c2".to_owned()]);
        assert_eq!(history_len, 1);
        assert_eq!(history_reason.as_deref(), Some("调整优先级"));

        let _ = cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .try_find(ElementId::from("ov-schedule-chain-c1"))
                    .is_none()
            );
            let _ = window
                .try_find(ElementId::from("ov-schedule-chain-c2"))
                .expect("另一条并行队列应继续保留");
            let _ = window
                .try_find(ElementId::from("ov-schedule-history-toggle"))
                .expect("停链归入历史后应展示历史折叠区");

            window.click(ElementId::from("ov-schedule-stop-c2"), cx);
            window.render_frame(cx);
            set_stop_dialog_reason_and_confirm(&page, "全部暂停", window, cx);
        });
        cx.run_until_parked();

        let _ = cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from("ov-schedule-empty"))
                .expect("无剩余活跃队列时应回到紧凑空态");
            let _ = window
                .try_find(ElementId::from("ov-schedule-history-toggle"))
                .expect("空态下仍应挂接历史折叠区");
        });
        let (open_len, history_len) = page.read_with(cx, |p, _| {
            (p.schedule().open.len(), p.schedule().history.len())
        });
        assert_eq!(open_len, 0);
        assert_eq!(history_len, 2);
    }

    #[gpui_kit::test]
    fn schedule_all_five_write_failures_push_non_autohide_notifications_and_preserve_state(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::component::WindowExt as _;

        let initial = sample_dual_schedule_view();
        let ScheduleDialogTestHarness { window, page, .. } = setup_schedule_dialog_test_window(
            cx,
            initial.clone(),
            vec![],
            Some(WriteFailure {
                code: "ERR_SCHEDULE_WRITE".to_owned(),
                detail: "模拟写失败".to_owned(),
            }),
        );

        let before_open_ids: Vec<String> =
            initial.open.iter().map(|c| c.chain_id.clone()).collect();
        let before_c1_slugs: Vec<String> = initial.open[0]
            .nodes
            .iter()
            .map(|n| n.slug.clone())
            .collect();

        let ops: [fn(
            &mut OverviewPage,
            &mut gpui_kit::Window,
            &mut gpui_kit::Context<OverviewPage>,
        ); 5] = [
            |p, w, cx| {
                p.submit_schedule_spec_dialog(
                    super::ScheduleSpecDialogMode::Create {
                        has_open_chains: true,
                    },
                    vec!["spec-x".to_owned()],
                    w,
                    cx,
                );
            },
            |p, w, cx| {
                p.submit_schedule_spec_dialog(
                    super::ScheduleSpecDialogMode::Append {
                        chain_id: "c1".to_owned(),
                    },
                    vec!["spec-y".to_owned()],
                    w,
                    cx,
                );
            },
            |p, w, cx| {
                p.reorder_schedule_node_by_move(
                    "c1",
                    "cur-b",
                    super::ReorderDirection::Down,
                    w,
                    cx,
                );
            },
            |p, w, cx| {
                p.remove_schedule_node("c1", "next-c", w, cx);
            },
            |p, w, cx| {
                p.stop_schedule_chain("c1", "测试停止", w, cx);
            },
        ];

        for op in ops {
            let _ = cx.update_window(window.into(), |_, window, cx| {
                window.clear_notifications(cx);
                page.update(cx, |p, cx| {
                    op(p, window, cx);
                });
            });
            cx.run_until_parked();
            cx.background_executor
                .advance_clock(std::time::Duration::from_secs(10));
            cx.run_until_parked();

            let notif_count = cx
                .update_window(window.into(), |_, window, cx| {
                    window.notifications(cx).len()
                })
                .expect("读取通知数");
            assert_eq!(
                notif_count, 1,
                "写失败通知必须为非自动隐藏（等待 10s 后仍存在）"
            );

            let (inflight, open_ids, c1_slugs, history_len) = page.read_with(cx, |p, _| {
                (
                    p.schedule_inflight,
                    p.schedule()
                        .open
                        .iter()
                        .map(|c| c.chain_id.clone())
                        .collect::<Vec<_>>(),
                    p.schedule().open[0]
                        .nodes
                        .iter()
                        .map(|n| n.slug.clone())
                        .collect::<Vec<_>>(),
                    p.schedule().history.len(),
                )
            });
            assert!(!inflight, "写失败后必须释放 schedule_inflight");
            assert_eq!(open_ids, before_open_ids);
            assert_eq!(c1_slugs, before_c1_slugs);
            assert_eq!(history_len, 0);
        }
    }
}
