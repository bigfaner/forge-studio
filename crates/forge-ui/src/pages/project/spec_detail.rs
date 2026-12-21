//! 规格详情页 L5（ui-usage §3 / architecture §3–§4）：三栏 224 / 1fr / 310 装配、
//! 页头（标题 + 出处行 + 待验收「打回」/「✓ 验收通过」）、KPI 五格筛选、卡头标题
//! 随视图切换 + Segmented 四视图。读面装配经 `detail_data`，写径经组合根
//! `StudioDecisionFaces` 的 TransitionDialog（预选对应边，不直写库）；
//! 四视图容器由 2.2–2.5 填充，投影缓存的消费收口在 2.9。

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use forge_spec::machines::{SPEC_MACHINE, SpecStatus};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::label::Label;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, ElementId, Entity, EventEmitter,
    FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, WeakEntity, Window, div, px,
};

use forge_dispatch::studio_read::{SpecDetailCard, TaskCard};

use crate::Studio;
use crate::common::dialogs::{
    TransitionDialogData, TransitionDialogState, TransitionEdge, TransitionEdgeVerdict,
    transition_dialog,
};
use crate::common::highlight::{Kinship, NodeId};
use crate::common::widgets::{
    KpiCell, KpiClick, KpiTone, PillVariant, kpi_strip, kpi_strip_skeleton, pill,
};
use crate::common::wire::{
    NodeClickHandler, RowClickHandler, TreeRailModel, TreeRailState, WireCanvasState,
};
use crate::pages::project::detail_data::{
    AcLinkWire, DagWire, DetailLoadFailure, KpiKind, ac_link_wire, dag_task_wire, filtered_tasks,
    load_spec_detail, origin_line, swimlane_columns,
};
use crate::pages::project::overview::{DecisionWrite, SharedDecisionWrite, WriteFailure};
use crate::pages::project::tree_source::{load_tree_rail, nav_target};
use crate::pages::{NavEvent, NavTarget, PageSeed, SpecView};
use crate::shell_counts::ShellStatus;
use crate::studio_read::{SharedReader, StudioReaderHandle, decision_faces, stderr_diag_sink};
use crate::theme::head_surface;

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
    /// 按 (view, kpi_filter) 记忆的过滤投影（architecture §3；2.9 收口消费）。
    projection: Option<(Option<KpiKind>, Vec<TaskCard>)>,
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
    /// 泳道四列投影：KPI 过滤后的任务集算一次并缓存（ui-usage §3.4）。
    swimlane: Option<[Vec<TaskCard>; 4]>,
    /// 任务详情弹窗目标（弹窗由 2.8 实现，本任务只写 state）。
    task_dialog_target: Option<String>,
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
                page.reproject();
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
            .map_or(&[], |(_, tasks)| tasks.as_slice())
    }

    /// 视图切换：清悬浮锚点（连线 / DAG 共用）。
    pub fn set_view(&mut self, view: SpecView, cx: &mut Context<Self>) {
        if self.view == view {
            return;
        }
        self.view = view;
        self.hover_anchor = None;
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
        self.reproject();
        cx.notify();
    }

    /// 过滤投影重算：只在游标变化时重算（同值短路，不重读库）。
    fn reproject(&mut self) {
        self.projection = self
            .spec
            .as_ref()
            .map(|card| (self.kpi_filter, filtered_tasks(self.kpi_filter, card)));
        self.swimlane = self
            .projection
            .as_ref()
            .map(|(_, tasks)| swimlane_columns(tasks));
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

    /// 泳道四列投影（随 KPI 过滤投影同缓存）。
    #[must_use]
    pub fn swimlane(&self) -> Option<&[Vec<TaskCard>; 4]> {
        self.swimlane.as_ref()
    }

    /// 任务详情弹窗目标（弹窗由 2.8 实现，本任务只写 state）。
    #[must_use]
    pub fn task_dialog_target(&self) -> Option<&str> {
        self.task_dialog_target.as_deref()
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
fn swimlane_body(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    lanes: Option<&[Vec<TaskCard>; 4]>,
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
            .children(lane.iter().map(|task| swim_card(task, &page, theme)))
    });
    h_flex()
        .id("sd-view-swimlane")
        .test_support()
        .w_full()
        .items_start()
        .gap(px(8.))
        .py(px(12.))
        .px(px(14.))
        .children(columns)
        .into_any_element()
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

impl Render for SpecDetailPage {
    #[expect(
        clippy::too_many_lines,
        reason = "三栏装配（左树 / 中画布 / 右栏）一处成图，拆分会散落同一布局"
    )]
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                        (SpecView::Swimlane, _, _) => {
                            swimlane_body(cx, &page, self.swimlane.as_ref())
                        }
                        (view, _, _) => view_body(cx, view),
                    }),
            );

        let inspector = div()
            .id("sd-inspector")
            .test_support()
            .w(px(INSPECTOR_WIDTH))
            .flex_shrink_0()
            .h_full()
            .bg(theme.popover)
            .border_l_1()
            .border_color(theme.border);

        h_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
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
            projection: None,
            hover_anchor: None,
            wire: None,
            wire_task_ids: HashMap::new(),
            dag_wire: None,
            dag_task_ids: HashMap::new(),
            swimlane: None,
            task_dialog_target: None,
        };
        if slug.is_some() {
            page.reload(cx);
        }
        page
    })
}
