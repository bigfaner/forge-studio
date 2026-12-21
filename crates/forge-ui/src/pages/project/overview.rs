//! 概览页 L5（ui-usage §1 / architecture §3–§4）：三栏装配（224 / 1fr / 310）、
//! 中画布区块顺序与显示条件、KPI 五格、响应式 <1120；`OverviewEvent` 一次定全，
//! 后续区块卡只发不增。读面装配全部经 `overview_data`，本文件不直接调内核。

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use forge_spec::machines::SpecStatus;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, ClickEvent, Context, ElementId, Entity, EventEmitter,
    FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    WeakEntity, Window, div, px,
};

use crate::Studio;
use crate::common::dialogs::{
    DocFile, DocSequenceState, TransitionCheck, TransitionDialogData, TransitionDialogState,
    TransitionEdge, TransitionEdgeVerdict, doc_sequence_dialog, transition_dialog,
};
use crate::common::widgets::{
    KpiCell, KpiClick, KpiTone, PillVariant, kpi_strip, kpi_strip_skeleton, pill,
};
use crate::common::wire::{
    RowClickHandler, TREE_RAIL_WIDTH, TreeRailModel, TreeRailState, TreeRowKey,
};
use crate::pages::project::overview_data::{
    self, DecisionItem, DecisionSource, KpiCounts, LoadFailure,
};
use crate::pages::project::tree_source::{load_tree_rail, tree_rail_model_of};
use crate::pages::{NavEvent, NavTarget, PageSeed, SpecView};
use crate::shell_counts::ShellStatus;
use crate::studio_read::{SharedReader, StudioReaderHandle, stderr_diag_sink};
use crate::theme::{DOT_AMBER, dot_color, head_surface, soft_amber};

/// 窄屏断点（ui-usage §2）：主区宽低于该值收右栏、左树与 KPI 布局。
const NARROW_BREAKPOINT: f32 = 1120.;
const RAIL_NARROW_WIDTH: f32 = 200.;
const INSPECTOR_WIDTH: f32 = 310.;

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

/// 待裁决动作写缝（动作 → 内核写径；UI 不拼 SQL）。
/// 生产实现：studio_read 组合根；测试注入替身。
pub trait DecisionWrite: Send + Sync {
    /// 验收通过：awaiting_acceptance → completed（人专边）。
    fn accept_spec(&self, project_key: &str, slug: &str) -> Result<(), WriteFailure>;
    /// 打回：awaiting_acceptance → in_progress（须填说明，经流转弹窗确认）。
    fn reject_spec(&self, project_key: &str, slug: &str, note: &str) -> Result<(), WriteFailure>;
    /// 批准派生修复卡：为受阻任务派生 fix-chain 修复卡，返回新卡 local_id。
    fn derive_fix_card(
        &self,
        project_key: &str,
        task_id: &str,
        title: &str,
    ) -> Result<String, WriteFailure>;
    /// 转中断：任务人工面 → interrupted。
    fn interrupt_task(&self, project_key: &str, task_id: &str) -> Result<(), WriteFailure>;
}

pub type SharedDecisionWrite = Arc<dyn DecisionWrite>;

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

pub struct OverviewPage {
    rail: Entity<TreeRailState>,
    project_key: String,
    /// 读模型经构造注入（studio-read-faces 4.6）：由壳组合根传入 SharedReader。
    reader: SharedReader,
    /// 待裁决读缝（组合根构造，全局句柄一次登记）。
    decisions_source: Arc<dyn DecisionSource>,
    /// 待裁决写缝（组合根构造）：动作按钮的内核写径出口。
    decision_write: Option<SharedDecisionWrite>,
    /// KPI 读面缓存；None 渲染 Skeleton。
    kpi: Option<KpiCounts>,
    /// 待裁决行缓存（api-usage §2.2 一次聚合）。
    decisions: Vec<DecisionItem>,
    decisions_failure: Option<LoadFailure>,
    first_roadmap: Option<String>,
    /// 规格进度里程碑筛选游标（KPI 格 2 的筛选态来源）。
    spec_milestone_filter: Option<String>,
    /// 画布滚动句柄：KPI 格 1 / 5 的程序化锚点滚动（scroll_to_item）。
    canvas_scroll: ScrollHandle,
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

/// 行键 → 导航目标：树内只上抛，不直接挂页。
#[must_use]
pub fn nav_target(key: &TreeRowKey) -> Option<NavTarget> {
    match key {
        TreeRowKey::Overview => Some(NavTarget::Overview),
        TreeRowKey::Ledger => Some(NavTarget::Ledger),
        TreeRowKey::Roadmap(slug) => Some(NavTarget::Roadmap { slug: slug.clone() }),
        TreeRowKey::Milestone { roadmap, id } => Some(NavTarget::Milestone {
            roadmap: roadmap.clone(),
            id: id.clone(),
        }),
        TreeRowKey::Spec { slug, .. } => Some(NavTarget::SpecDetail {
            slug: slug.clone(),
            view: SpecView::AcLink,
        }),
    }
}

impl OverviewPage {
    /// 左树读面装配：门面 `project_tree` 一次调用。
    pub fn reload_tree(&mut self, cx: &mut Context<Self>) {
        let rail = self.rail.downgrade();
        let reader = Arc::clone(&self.reader);
        let project_key = self.project_key.clone();
        cx.spawn(async move |_, cx| {
            let model = load_tree_rail(&reader, &project_key, stderr_diag_sink());
            rail.update(cx, |rail, cx| rail.set_model(model, cx)).ok();
        })
        .detach();
    }

    /// KPI 读面装配：`overview_summary` 一次调用 + 复用挂载期树结果派生首条
    /// Roadmap（api-usage §8：project_tree 每次挂载恰 1 次，不重复调用）。
    pub fn reload_overview(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let reader = Arc::clone(&self.reader);
        let project_key = self.project_key.clone();
        cx.spawn(async move |_, cx| {
            let kpi = overview_data::load_kpi(&reader, &project_key).ok();
            let tree = reader
                .project_tree(&forge_dispatch::studio_read::ProjectTreeInput {
                    project_key: project_key.clone(),
                })
                .ok();
            let first_roadmap = tree.as_ref().and_then(overview_data::first_roadmap_of);
            page.update(cx, |page, cx| {
                page.kpi = kpi;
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

    /// 规格进度里程碑筛选游标读数（走查与规格进度卡共用）。
    #[must_use]
    pub fn milestone_filter(&self) -> Option<&str> {
        self.spec_milestone_filter.as_deref()
    }

    /// 规格进度里程碑筛选游标写入口（规格进度卡落地后由卡头筛选器驱动）。
    pub fn set_milestone_filter(&mut self, filter: Option<String>, cx: &mut Context<Self>) {
        if self.spec_milestone_filter != filter {
            self.spec_milestone_filter = filter;
            cx.notify();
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
                match loaded {
                    Ok(rows) => {
                        page.decisions = rows;
                        page.decisions_failure = None;
                    }
                    Err(failure) => {
                        page.decisions_failure = Some(failure);
                        page.decisions.clear();
                    }
                }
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

    fn decision_row(&self, key: &str) -> Option<&DecisionItem> {
        self.decisions.iter().find(|row| row.key == key)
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
                Self::open_decision_docs(key, title, paths, window, cx);
            }
            OverviewEvent::OpenTransitionDialog { slug } => {
                self.open_reject_dialog(slug, window, cx);
            }
            OverviewEvent::AcceptDecision { key, slug } => {
                let Some(write) = self.decision_write.clone() else {
                    return;
                };
                let title = self
                    .decision_row(key)
                    .map_or_else(|| slug.clone(), |row| row.title.clone());
                match write.accept_spec(&self.project_key, slug) {
                    Ok(()) => {
                        window.push_notification(
                            Notification::success(format!("已验收通过 {title}")),
                            cx,
                        );
                        self.after_decision_write(cx);
                    }
                    Err(failure) => window.push_notification(
                        Notification::error(format!("验收通过失败：{failure}")),
                        cx,
                    ),
                }
            }
            OverviewEvent::DeriveFix { key } => {
                let Some(write) = self.decision_write.clone() else {
                    return;
                };
                let Some(row) = self.decision_row(key) else {
                    return;
                };
                let (title, task_id) = (row.title.clone(), row.key.clone());
                match write.derive_fix_card(&self.project_key, &task_id, &title) {
                    Ok(local_id) => {
                        window.push_notification(
                            Notification::success(format!("已派生修复卡 {local_id}")),
                            cx,
                        );
                        self.after_decision_write(cx);
                    }
                    Err(failure) => window.push_notification(
                        Notification::error(format!("派生修复卡失败：{failure}")),
                        cx,
                    ),
                }
            }
            OverviewEvent::InterruptDecision { key } => {
                let Some(write) = self.decision_write.clone() else {
                    return;
                };
                let Some(row) = self.decision_row(key) else {
                    return;
                };
                let (title, task_id) = (row.title.clone(), row.key.clone());
                match write.interrupt_task(&self.project_key, &task_id) {
                    Ok(()) => {
                        window.push_notification(
                            Notification::success(format!("已转中断 {title}")),
                            cx,
                        );
                        self.after_decision_write(cx);
                    }
                    Err(failure) => window.push_notification(
                        Notification::error(format!("转中断失败：{failure}")),
                        cx,
                    ),
                }
            }
            // 各区块卡落地前的预留宿主：事件词汇先行定全，宿主卡逐张接线。
            OverviewEvent::OpenBug { .. }
            | OverviewEvent::SelectWorker { .. }
            | OverviewEvent::CloseWorker
            | OverviewEvent::TransitionRequested { .. }
            | OverviewEvent::OpenSpec { .. }
            | OverviewEvent::OpenRoadmap { .. }
            | OverviewEvent::OpenLedger => {}
        }
    }

    /// 参考文件 chip → 文档序列弹窗：序列 = 该裁决项全部参考文件，
    /// 元信息「裁决项 {key} · 标题」（原型 openDocSequenceDialog owner 元信息）。
    fn open_decision_docs(
        key: &str,
        title: &str,
        paths: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let root = crate::studio_read::decision_doc_root();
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

    /// 打回 → 状态流转弹窗（awaiting_acceptance → in_progress，须填说明边）；
    /// 确认回调直落内核写径（transition_write_guard 同口径）。
    fn open_reject_dialog(&self, slug: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(write) = self.decision_write.clone() else {
            return;
        };
        let project_key = self.project_key.clone();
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
                match write.reject_spec(&project_key, &slug, note) {
                    Ok(()) => {
                        window
                            .push_notification(Notification::success(format!("已打回 {slug}")), cx);
                        page.update(cx, OverviewPage::after_decision_write).ok();
                    }
                    Err(failure) => window
                        .push_notification(Notification::error(format!("打回失败：{failure}")), cx),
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
fn decisions_card(cx: &App, page: &WeakEntity<OverviewPage>, items: &[DecisionItem]) -> AnyElement {
    let count = u64::try_from(items.len()).unwrap_or(u64::MAX);
    let rows: Vec<AnyElement> = items
        .iter()
        .enumerate()
        .map(|(ix, item)| decision_row(cx, page, item, ix + 1 == items.len()))
        .collect();
    card(cx, "ov-dec-card", amber_dot_head(count), true, rows)
}

fn decision_row(
    cx: &App,
    page: &WeakEntity<OverviewPage>,
    item: &DecisionItem,
    last: bool,
) -> AnyElement {
    let theme = cx.theme();
    let weak = page.clone();
    let row_id = SharedString::from(format!("ov-dec-row-{}", item.key));
    let title = SharedString::from(item.title.clone());
    let key = item.key.clone();
    let refs = item.refs.clone();
    let title_text = item.title.clone();
    let plan = action_plan(item);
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
                .children(
                    plan.iter()
                        .map(|action| decision_action_button(page, item, action)),
                ),
        )
        .into_any_element()
}

fn decision_action_button(
    page: &WeakEntity<OverviewPage>,
    item: &DecisionItem,
    action: &DecisionAction,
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
    let mut button = Button::new(button_id).compact();
    match action {
        DecisionAction::Accept { .. } => button = button.success(),
        DecisionAction::Reject { .. } => button = button.danger(),
        DecisionAction::DeriveFix => button = button.warning(),
        _ => button = button.outline(),
    }
    button
        .label(label)
        .on_click(move |_, window, cx: &mut App| {
            page.update(cx, |page, cx| page.handle_event(&event, window, cx))
                .ok();
        })
        .into_any_element()
}

/// 参考文件 → 文档弹窗条目：路径相对项目根（forge 根下 project/），
/// 元信息「裁决项 {key} · 标题」经 related 芯片随行。
fn doc_file_of(root: &Path, rel: &str, related: &SharedString) -> DocFile {
    let path = root.join(rel);
    let markdown =
        std::fs::read_to_string(&path).unwrap_or_else(|_| format!("（文档未找到：{rel}）"));
    let name = path.file_name().map_or_else(
        || rel.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let size = std::fs::metadata(&path)
        .map_or_else(|_| "—".to_owned(), |meta| format!("{} B", meta.len()));
    DocFile {
        name: SharedString::from(name),
        path,
        markdown: SharedString::from(markdown),
        kind: SharedString::from(if is_image_path(rel) {
            "图片"
        } else {
            "文档"
        }),
        updated: SharedString::from("—"),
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

impl Render for OverviewPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let page = cx.entity().downgrade();

        let narrow = self
            .main_width
            .get()
            .is_some_and(|width| width < NARROW_BREAKPOINT);
        self.rail.update(cx, |rail, cx| {
            rail.set_rail_width(
                if narrow {
                    RAIL_NARROW_WIDTH
                } else {
                    TREE_RAIL_WIDTH
                },
                cx,
            );
        });

        let strip = if self.kpi.is_some() {
            let cells = self.kpi_cells(&page);
            kpi_strip(cx, &cells, if narrow { 3 } else { 5 })
        } else {
            kpi_strip_skeleton(if narrow { 3 } else { 5 })
        };

        let border = theme.border;
        let canvas = v_flex()
            .id("overview-canvas")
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
            .when(!self.decisions.is_empty(), |canvas| {
                canvas.child(decisions_card(cx, &page, &self.decisions))
            })
            .child(card(cx, "ov-active-card", card_title("进行中"), false, []))
            .child(card(cx, "ov-spec-card", card_title("规格进度"), false, []))
            .child(card(cx, "ov-bug-card", card_title("待修复 Bug"), false, []));

        let inspector = div()
            .id("ov-inspector")
            .test_support()
            .w(px(INSPECTOR_WIDTH))
            .flex_shrink_0()
            .h_full()
            .bg(theme.popover)
            .border_l_1()
            .border_color(border);

        h_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(theme.background)
            .on_children_prepainted(measure_main_width(&page, &self.main_width))
            .child(self.rail.clone())
            .child(canvas)
            .when(!narrow, |row| row.child(inspector))
    }
}

impl EventEmitter<NavEvent> for OverviewPage {}

impl EventEmitter<ShellStatus> for OverviewPage {}

pub fn build(_: &mut Window, cx: &mut Context<Studio>, seed: &PageSeed) -> Entity<OverviewPage> {
    let project_key = seed.project_key.clone().unwrap_or_default();
    let reader = Arc::clone(&cx.global::<StudioReaderHandle>().0);
    let faces = crate::studio_read::decision_faces(cx);
    let decisions_source: Arc<dyn DecisionSource> = Arc::clone(&faces) as Arc<dyn DecisionSource>;
    let decision_write: Option<SharedDecisionWrite> =
        Some(Arc::clone(&faces) as Arc<dyn DecisionWrite>);
    cx.new(|cx| {
        let page_weak = cx.entity().downgrade();
        let on_row_click: RowClickHandler = Rc::new(move |key, _, cx| {
            let Some(target) = nav_target(key) else {
                return;
            };
            page_weak
                .update(
                    cx,
                    |_: &mut OverviewPage, cx: &mut Context<OverviewPage>| {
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
        let overview_weak = cx.entity().downgrade();
        let load_key = project_key.clone();
        let load_reader = Arc::clone(&reader);
        // 挂载装配一次：project_tree ×1（左树 + 首条 Roadmap 同源）+ overview_summary ×1。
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
            let model = tree
                .as_ref()
                .map_or_else(TreeRailModel::default, tree_rail_model_of);
            rail_weak
                .update(cx, |rail, cx| rail.set_model(model, cx))
                .ok();
            let kpi = overview_data::load_kpi(&load_reader, &load_key).ok();
            let first_roadmap = tree.as_ref().and_then(overview_data::first_roadmap_of);
            overview_weak
                .update(cx, |page, cx| {
                    page.kpi = kpi;
                    page.first_roadmap = first_roadmap;
                    page.reload_decisions(cx);
                    cx.notify();
                })
                .ok();
        })
        .detach();
        OverviewPage {
            rail,
            project_key,
            reader,
            decisions_source,
            decision_write,
            decisions: Vec::new(),
            decisions_failure: None,
            kpi: None,
            first_roadmap: None,
            spec_milestone_filter: None,
            canvas_scroll: ScrollHandle::default(),
            main_width: Rc::new(Cell::new(None)),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{
        OverviewBlock, OverviewEvent, block_index, decisions_shown, event_nav_target, nav_target,
    };
    use crate::pages::{NavTarget, SpecView};
    use forge_dispatch::studio_read::OverviewSummary;
    use forge_spec::machines::SpecStatus;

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
}
