//! Roadmap 透视页 L5（ui-usage §1）：两栏 224 / 1fr、页头 Segmented 切换 +
//! 标题 + 状态 pill（流转弹窗）+ 四项计数、画布四列节点卡（caret 折叠下属区）
//! 与逐列列窗口（NODE_BATCH / 展开更多）。读面装配经 `xray_data`，本文件不直接
//! 调内核读函数；连线层与悬浮高亮在本文件接线（取色 / 宽度 / highlight 复用
//! shell-common），节点摘要弹窗由后续任务接线。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use crate::Studio;
use crate::common::dialogs::{
    TransitionDialogData, TransitionDialogState, TransitionEdge, TransitionEdgeVerdict,
    transition_dialog,
};
use crate::common::highlight::{
    Edge, EdgeClass, EdgeKey, HighlightOut, NodeClass, NodeId, highlight,
};
use crate::common::widgets::{PillVariant, history_card, pill};
use crate::common::wire::{
    NODE_BATCH, RowClickHandler, TreeRailModel, TreeRailState, TreeRowKey, edge_style,
    expanded_limit, node_card_colors, node_window,
};
use crate::pages::project::milestone::history_entries;
use crate::pages::project::overview_data::LoadFailure;
use crate::pages::project::tree_source::load_tree_rail;
use crate::pages::project::xray_data::{
    self, XrayColumn, XrayGraph, milestone_card, module_ac_row, product_ac_row, roadmap_card,
    spec_ac_row, spec_card, task_card,
};
use crate::pages::{NavEvent, NavTarget, PageSeed};
use crate::shell_counts::ShellStatus;
use crate::studio_read::{
    SharedReader, StudioDecisionFaces, StudioReaderHandle, decision_faces, stderr_diag_sink,
};
use crate::theme::{
    DIM_NODE_OPACITY, DIM_ROW_OPACITY, DOT_AMBER, DOT_GREEN, border_strong, dot_color, hl,
};
use forge_spec::machines::{ObjectiveStatus, ROADMAP_MACHINE};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::theme::Theme;
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, ElementId, Entity, EventEmitter, FontWeight,
    Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Path, PathBuilder, Pixels,
    Point, Render, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, WeakEntity, Window, canvas, div, point, px, rgb,
};

/// 列头名（ui-usage §1 `.xr-col-h`）。
const COLUMN_LABELS: [&str; 4] = ["Roadmap", "Milestone", "Spec", "Task"];

/// 卡头状态显示规格：状态串 + 词色映射函数。
type StatusSpec<'a> = Option<(&'a str, fn(&str) -> PillVariant)>;

/// AC 行：标识 / 文案 / 达标态（任务引用行文案为空、达标态 None、无状态点）。
/// `node` 为 Some 时该行是连线节点（悬浮种子 = 行锚）；None 为任务引用行，
/// 悬浮落到所属任务卡。
struct AcRow {
    id: String,
    text: String,
    met: Option<bool>,
    node: Option<NodeId>,
}

/// 连线锚点实测几何（prepaint 回填、paint 期消费），窗口坐标。
type AnchorMap = HashMap<NodeId, Bounds<Pixels>>;

/// 每帧高亮上下文：`common::highlight` 输出 + 锚点实测几何。
struct HlFrame {
    out: HighlightOut,
    anchors: Rc<RefCell<AnchorMap>>,
}

/// 边分类（highlight 输出缺项按 Idle 兜底）。
fn edge_classes(edges: &[Edge], out: &HighlightOut) -> Vec<EdgeClass> {
    edges
        .iter()
        .map(|edge| {
            out.edge_class
                .get(&EdgeKey {
                    from: edge.from,
                    to: edge.to,
                })
                .copied()
                .unwrap_or(EdgeClass::Idle)
        })
        .collect()
}

/// 连线几何（ui-usage §1 `M x1 y1 C cx y1, cx y2, x2 y2`，cx = 中点）。
fn wire_path(start: Point<Pixels>, end: Point<Pixels>, width: f32) -> Option<Path> {
    let mut builder = PathBuilder::stroke(px(width));
    builder.move_to(start);
    let mid_x = px(f32::midpoint(start.x.as_f32(), end.x.as_f32()));
    builder.cubic_bezier_to(end, point(mid_x, start.y), point(mid_x, end.y));
    builder.build().ok()
}

/// 边端点：出边右缘中点 → 入边左缘中点（ui-usage §1 只跨卡）。
#[must_use]
fn edge_endpoints(from: &Bounds<Pixels>, to: &Bounds<Pixels>) -> (Point<Pixels>, Point<Pixels>) {
    (
        point(
            from.origin.x + from.size.width,
            from.origin.y + from.size.height * 0.5,
        ),
        point(to.origin.x, to.origin.y + to.size.height * 0.5),
    )
}

/// 列容器子项实测回填：child[0] 为列头，其后按装配序为节点卡。
fn capture_cards(
    card_anchors: Vec<NodeId>,
    anchors: &Rc<RefCell<AnchorMap>>,
) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
    let anchors = Rc::clone(anchors);
    move |children: Vec<Bounds<Pixels>>, _, _| {
        let mut map = anchors.borrow_mut();
        for (anchor, bounds) in card_anchors.iter().zip(children.iter().skip(1)) {
            map.insert(*anchor, *bounds);
        }
    }
}

/// 卡容器子项实测回填：child[0] 为卡头，其后按装配序为 AC 行。
fn capture_rows(
    row_anchors: Vec<NodeId>,
    anchors: &Rc<RefCell<AnchorMap>>,
) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
    let anchors = Rc::clone(anchors);
    move |children: Vec<Bounds<Pixels>>, _, _| {
        let mut map = anchors.borrow_mut();
        for (anchor, bounds) in row_anchors.iter().zip(children.iter().skip(1)) {
            map.insert(*anchor, *bounds);
        }
    }
}

/// 行离场判定：指针仍在所属卡内时不抢清（卡片 hover 接管种子）。
fn pointer_in_card(window: &Window, anchors: &RefCell<AnchorMap>, card: NodeId) -> bool {
    anchors
        .borrow()
        .get(&card)
        .is_some_and(|bounds| bounds.contains(&window.mouse_position()))
}

/// 连线层（ui-usage §1 `drawBipartiteWires`）：画在网格下层，两端锚缺失或零尺寸
/// 的边不画；取色 / 宽度出自 shell-common `edge_style`（四态色值只在 theme.rs）。
fn wire_layer(edges: &[Edge], classes: &[EdgeClass], frame: &HlFrame) -> AnyElement {
    let anchors = Rc::clone(&frame.anchors);
    let edges = edges.to_vec();
    let classes = classes.to_vec();
    canvas(
        move |_, _, _| {},
        move |_, (), window, _| {
            // Path 坐标即窗口坐标（paint_path 不做元素偏移变换），锚点实测
            // bounds 已是窗口坐标，直接落笔。
            let map = anchors.borrow();
            for (edge, class) in edges.iter().zip(&classes) {
                let Some((from, to)) = map.get(&edge.from).zip(map.get(&edge.to)) else {
                    continue;
                };
                let drawable = [from, to]
                    .iter()
                    .all(|b| b.size.width > px(0.) && b.size.height > px(0.));
                if !drawable {
                    continue;
                }
                let (start, end) = edge_endpoints(from, to);
                let (color, width) = edge_style(*class);
                let paint: Hsla = rgb(color).into();
                if let Some(path) = wire_path(start, end, width) {
                    window.paint_path(path, paint);
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// Segmented tab 点击 → 按序号切换激活路线图（候选与左树同序）。
fn select_roadmap_at(page: &WeakEntity<RoadmapXrayPage>, ix: usize, cx: &mut App) {
    page.update(cx, |page, cx| {
        if let Some(slug) = page.roadmaps.get(ix).cloned() {
            page.set_active_roadmap(slug, cx);
        }
    })
    .ok();
}

/// caret 点击 → 折叠 / 展开该卡下属区。
fn toggle_caret_at(page: &WeakEntity<RoadmapXrayPage>, anchor: NodeId, cx: &mut App) {
    page.update(cx, |page, cx| page.toggle_caret(anchor, cx))
        .ok();
}

/// 透视页状态：激活路线图、读面图、悬浮锚点、caret 折叠集合与逐列窗口上限。
#[derive(Debug, Default)]
pub struct XrayState {
    pub active_roadmap: String,
    pub graph: Option<XrayGraph>,
    pub hover_anchor: Option<NodeId>,
    pub collapsed: HashSet<NodeId>,
    /// 逐列窗口上限（XrayColumn::code 序），读面换图时整体复位。
    pub limits: [usize; 4],
}

impl XrayState {
    fn limit_of(&self, column: XrayColumn) -> usize {
        self.limits[usize::try_from(column.code()).unwrap_or(0)]
    }

    fn set_limit(&mut self, column: XrayColumn, limit: usize) {
        self.limits[usize::try_from(column.code()).unwrap_or(0)] = limit;
    }
}

pub struct RoadmapXrayPage {
    rail: Entity<TreeRailState>,
    reader: SharedReader,
    faces: Arc<StudioDecisionFaces>,
    project_key: String,
    /// Segmented 候选（项目树 Roadmap slug 序）。
    roadmaps: Vec<String>,
    state: XrayState,
    failure: Option<LoadFailure>,
    canvas_scroll: ScrollHandle,
}

impl std::fmt::Debug for RoadmapXrayPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoadmapXrayPage")
            .field("project_key", &self.project_key)
            .field("state", &self.state)
            .field("failure", &self.failure)
            .finish_non_exhaustive()
    }
}

/// 列节点总数：Roadmap 列恒一张卡，其余取读面行数。
#[must_use]
fn column_total(graph: &XrayGraph, column: XrayColumn) -> usize {
    match column {
        XrayColumn::Roadmap => 1,
        XrayColumn::Milestone => graph.data.milestones.len(),
        XrayColumn::Spec => graph.data.specs.len(),
        XrayColumn::Task => graph.data.tasks.len(),
    }
}

#[must_use]
fn objective_status_of(status: &str) -> Option<ObjectiveStatus> {
    match status {
        "pending" => Some(ObjectiveStatus::Pending),
        "in_progress" => Some(ObjectiveStatus::InProgress),
        "awaiting_acceptance" => Some(ObjectiveStatus::AwaitingAcceptance),
        "completed" => Some(ObjectiveStatus::Completed),
        _ => None,
    }
}

#[must_use]
fn objective_key(status: ObjectiveStatus) -> &'static str {
    match status {
        ObjectiveStatus::Pending => "pending",
        ObjectiveStatus::InProgress => "in_progress",
        ObjectiveStatus::AwaitingAcceptance => "awaiting_acceptance",
        ObjectiveStatus::Completed => "completed",
    }
}

/// 目标态（Roadmap / Milestone）pill 词色：待开始灰、进行中主色、待验收琥珀、完成绿。
#[must_use]
fn objective_variant(status: &str) -> PillVariant {
    match status {
        "in_progress" => PillVariant::Accent,
        "awaiting_acceptance" => PillVariant::Amber,
        "completed" => PillVariant::Green,
        _ => PillVariant::Gray,
    }
}

/// Spec pill 词色：待评审 / 待验收琥珀、已批准 / 实现中主色、完成绿、其余灰。
#[must_use]
fn spec_variant(status: &str) -> PillVariant {
    match status {
        "awaiting_approval" | "awaiting_acceptance" => PillVariant::Amber,
        "approved" | "in_progress" => PillVariant::Accent,
        "completed" => PillVariant::Green,
        _ => PillVariant::Gray,
    }
}

/// Task pill 词色：进行中主色、完成绿、受阻红、其余灰。
#[must_use]
fn task_variant(status: &str) -> PillVariant {
    match status {
        "in_progress" => PillVariant::Accent,
        "completed" => PillVariant::Green,
        "blocked" => PillVariant::Red,
        _ => PillVariant::Gray,
    }
}

fn named(id: String) -> ElementId {
    ElementId::Name(id.into())
}

impl RoadmapXrayPage {
    /// 透视状态读数（走查断言用）。
    #[must_use]
    pub fn xray(&self) -> &XrayState {
        &self.state
    }

    /// Segmented 候选读数（走查断言与点击锚用）。
    #[must_use]
    pub fn roadmaps(&self) -> &[String] {
        &self.roadmaps
    }

    /// 读面失败码读数（走查诊断用）。
    #[must_use]
    pub fn failure_code(&self) -> Option<&'static str> {
        self.failure.as_ref().map(|failure| failure.code)
    }

    /// 左树读面装配：门面 `project_tree` 一次调用；未带 seed slug 时落到首条 Roadmap。
    pub fn reload_tree(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let rail = self.rail.downgrade();
        let reader = Arc::clone(&self.reader);
        let project_key = self.project_key.clone();
        cx.spawn(async move |_, cx| {
            let model = load_tree_rail(&reader, &project_key, stderr_diag_sink());
            rail.update(cx, |rail, cx| rail.set_model(model, cx)).ok();
            let tree = reader
                .project_tree(&forge_dispatch::studio_read::ProjectTreeInput {
                    project_key: project_key.clone(),
                })
                .ok();
            let roadmaps: Vec<String> = tree.map_or_else(Vec::new, |tree| {
                tree.roadmaps
                    .iter()
                    .map(|roadmap| roadmap.slug.clone())
                    .collect()
            });
            page.update(cx, |page, cx| {
                page.roadmaps = roadmaps;
                let fallback = page
                    .state
                    .active_roadmap
                    .is_empty()
                    .then(|| page.roadmaps.first().cloned())
                    .flatten();
                if let Some(slug) = fallback {
                    page.set_active_roadmap(slug, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 透视读面装配：`roadmap_xray` 一次调用（经 xray_data 装配边与亲缘）。
    pub fn reload_graph(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let reader = Arc::clone(&self.reader);
        let slug = self.state.active_roadmap.clone();
        cx.spawn(async move |_, cx| {
            let mut loaded = None;
            let mut failure = None;
            if !slug.is_empty() {
                match xray_data::load_xray_graph(&reader, &slug) {
                    Ok(graph) => loaded = Some(graph),
                    Err(load_failure) => failure = Some(load_failure),
                }
            }
            page.update(cx, |page, cx| {
                page.failure = failure;
                page.state.graph = loaded;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Segmented / 左树切换激活路线图：窗口与折叠复位后重装配。
    pub fn set_active_roadmap(&mut self, slug: String, cx: &mut Context<Self>) {
        if self.state.active_roadmap == slug {
            return;
        }
        self.state.active_roadmap = slug;
        self.state.collapsed.clear();
        self.state.limits = [NODE_BATCH; 4];
        self.state.hover_anchor = None;
        self.reload_graph(cx);
        cx.notify();
    }

    fn toggle_caret(&mut self, anchor: NodeId, cx: &mut Context<Self>) {
        if !self.state.collapsed.remove(&anchor) {
            self.state.collapsed.insert(anchor);
        }
        cx.notify();
    }

    fn set_hover(&mut self, anchor: Option<NodeId>, cx: &mut Context<Self>) {
        if self.state.hover_anchor != anchor {
            self.state.hover_anchor = anchor;
            cx.notify();
        }
    }

    /// 离场清种子只在当前仍指向该锚时生效：后入场的锚不被前离场清掉。
    fn clear_hover_if(&mut self, was: NodeId, cx: &mut Context<Self>) {
        if self.state.hover_anchor == Some(was) {
            self.state.hover_anchor = None;
            cx.notify();
        }
    }

    fn expand_column(&mut self, column: XrayColumn, cx: &mut Context<Self>) {
        let Some(graph) = self.state.graph.as_ref() else {
            return;
        };
        let next = expanded_limit(self.state.limit_of(column), column_total(graph, column));
        if next != self.state.limit_of(column) {
            self.state.set_limit(column, next);
            cx.notify();
        }
    }

    /// 页头状态 pill → Roadmap 流转弹窗：边表取内核 `ROADMAP_MACHINE`（显示 =
    /// 实际可切换边），确认直落 `transition_roadmap` 写径；成功后重装配图与壳计数。
    fn open_transition_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(graph) = self.state.graph.as_ref() else {
            return;
        };
        let Some(status) = objective_status_of(&graph.data.roadmap.status) else {
            return;
        };
        let slug = graph.data.roadmap.slug.clone();
        let project_key = self.project_key.clone();
        let page = cx.entity().downgrade();
        let edges: Vec<TransitionEdge> = ROADMAP_MACHINE
            .available_transitions(status)
            .into_iter()
            .map(|(to, meta)| TransitionEdge {
                id: SharedString::from(format!("xr-tr-{}", objective_key(to))),
                from_label: status.label().into(),
                from_variant: objective_variant(objective_key(status)),
                to_label: to.label().into(),
                to_variant: objective_variant(objective_key(to)),
                verdict: if meta.note_required {
                    TransitionEdgeVerdict::NoteRequired
                } else {
                    TransitionEdgeVerdict::Switchable
                },
                description: if meta.note_required {
                    "退回须填说明（记入审计台账）。".into()
                } else {
                    "可切换。".into()
                },
                blocked_reason: None,
            })
            .collect();
        let faces = Arc::clone(&self.faces);
        let data = TransitionDialogData {
            title: format!("状态流转 · roadmap {slug}").into(),
            status_variant: objective_variant(objective_key(status)),
            status_label: status.label().into(),
            checks: Vec::new(),
            docs: Vec::new(),
            edges,
            on_confirm: Some(Rc::new(
                move |edge: &TransitionEdge, note: &str, window: &mut Window, cx| {
                    let Some(to) = edge.id.strip_prefix("xr-tr-").and_then(objective_status_of)
                    else {
                        return;
                    };
                    match faces.transition_roadmap_status(&project_key, &slug, to, note) {
                        Ok(()) => {
                            window.push_notification(
                                Notification::success(format!("已流转 {slug} → {}", to.label())),
                                cx,
                            );
                            page.update(cx, |page: &mut RoadmapXrayPage, cx| {
                                cx.emit(ShellStatus::Pending);
                                page.reload_graph(cx);
                            })
                            .ok();
                        }
                        Err(failure) => window.push_notification(
                            Notification::error(format!("状态流转失败：{failure}")),
                            cx,
                        ),
                    }
                    window.close_dialog(cx);
                },
            )),
            on_docs: None,
        };
        let state = TransitionDialogState::new(data, window, cx);
        window.open_dialog(cx, move |_, window, cx| {
            transition_dialog(&state, window, cx)
        });
    }

    fn header(&self, page: &WeakEntity<Self>, theme: &Theme, cx: &App) -> AnyElement {
        let slug = self.state.active_roadmap.clone();
        let graph = self.state.graph.as_ref();
        let status = graph.map(|graph| graph.data.roadmap.status.clone());
        let counts = graph.map(|graph| {
            let c = &graph.data.counts;
            format!(
                "{} 产品 AC · {} 里程碑 · {} Spec · {} 任务",
                c.product_acs, c.milestones, c.specs, c.tasks
            )
        });
        let selected = self
            .roadmaps
            .iter()
            .position(|candidate| *candidate == slug)
            .unwrap_or(0);
        let page_seg = page.clone();
        let seg = TabBar::new("xr-roadmap-seg").segmented().small().children(
            self.roadmaps.iter().enumerate().map(|(ix, candidate)| {
                let page_tab = page_seg.clone();
                Tab::new()
                    .label(SharedString::from(candidate.clone()))
                    .selected(ix == selected)
                    .on_click(move |_, _, cx| select_roadmap_at(&page_tab, ix, cx))
            }),
        );
        let page_pill = page.clone();
        h_flex()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .py(px(10.))
            .bg(theme.popover)
            .border_b_1()
            .border_color(theme.border)
            .child(seg)
            .child(
                div()
                    .id("xr-title")
                    .test_support()
                    .min_w_0()
                    .text_size(px(14.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(graph.map_or(slug.clone(), |graph| graph.data.roadmap.title.clone())),
            )
            .children(status.clone().map(|status| {
                Button::new("xr-status-pill")
                    .ghost()
                    .xsmall()
                    .child(pill(cx, objective_variant(&status), status.clone()))
                    .on_click(move |_, window, cx| {
                        page_pill
                            .update(cx, |page: &mut RoadmapXrayPage, cx| {
                                page.open_transition_dialog(window, cx);
                            })
                            .ok();
                    })
            }))
            .child(div().flex_1())
            .children(counts.map(|counts| {
                div()
                    .id("xr-counts")
                    .test_support()
                    .flex_shrink_0()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(11.5))
                    .text_color(theme.muted_foreground)
                    .child(counts)
            }))
            .into_any_element()
    }

    /// AC 行（ui-usage §1 `.xr-ac`）：状态行带达标点（met），任务引用行不带点。
    /// 行悬浮写行锚（引用行落到所属卡）；行遮蔽卡片 hitbox（卡级事件只在
    /// 事件目标是卡片本身时处理），hl 行取四态底色（色值只在 theme.rs）。
    fn ac_row(
        theme: &Theme,
        ctx: &HlFrame,
        page: &WeakEntity<Self>,
        card_anchor: NodeId,
        card_class: NodeClass,
        row: &AcRow,
    ) -> AnyElement {
        let anchor = row.node.unwrap_or(card_anchor);
        let class = row
            .node
            .and_then(|node| ctx.out.node_state.get(&node))
            .copied()
            .unwrap_or(card_class);
        let page_hover = page.clone();
        let card_bounds = Rc::clone(&ctx.anchors);
        let mut el = h_flex()
            .block_mouse_except_scroll()
            .id(named(format!("xr-ac-{card_anchor}-{}", row.id)))
            .test_support()
            .items_center()
            .gap(px(6.))
            .py(px(5.))
            .px(px(10.))
            .when(class == NodeClass::Dim, |row| row.opacity(DIM_ROW_OPACITY))
            .when(node_card_colors(class).is_some(), |row| {
                row.bg(Hsla::from(rgb(hl::HL.1)))
            })
            .on_hover(move |hovering, window, cx| {
                let in_card = pointer_in_card(window, &card_bounds, card_anchor);
                page_hover
                    .update(cx, |page: &mut RoadmapXrayPage, cx| {
                        if *hovering {
                            page.set_hover(Some(anchor), cx);
                        } else if !in_card {
                            page.clear_hover_if(anchor, cx);
                        }
                    })
                    .ok();
            });
        if let Some(met) = row.met {
            el = el.child(
                div()
                    .size(px(7.))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(dot_color(if met { DOT_GREEN } else { DOT_AMBER })),
            );
        }
        el.child(
            div()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(10.5))
                .text_color(theme.muted_foreground)
                .flex_shrink_0()
                .child(row.id.clone()),
        )
        .when(!row.text.is_empty(), |el| {
            el.child(
                div()
                    .min_w_0()
                    .text_size(px(11.5))
                    .text_color(theme.secondary_foreground)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(row.text.clone()),
            )
        })
        .into_any_element()
    }

    /// 节点卡（ui-usage §1 `.xr-node`）：圆角 8、边 `--bd-2`、头 = caret + 标题 +
    /// slug 等宽 + 状态 pill，下属区 = AC 行（caret 折叠）。悬浮四态边框 /
    /// dim 透明度由 highlight 输出驱动（本页只接 state 与重绘）；卡 bounds 由
    /// 子项实测回填（连线几何源）。摘要弹窗后置接线。
    #[expect(
        clippy::too_many_arguments,
        reason = "四类卡共用的装配：锚点 / 头字段 / AC 行 / 状态 / 折叠一次给全"
    )]
    fn node_card(
        cx: &App,
        theme: &Theme,
        frame: &HlFrame,
        page: &WeakEntity<Self>,
        anchor: NodeId,
        title: &str,
        sub: Option<&str>,
        status: StatusSpec<'_>,
        with_caret: bool,
        collapsed: bool,
        rows: &[AcRow],
    ) -> AnyElement {
        let class = frame
            .out
            .node_state
            .get(&anchor)
            .copied()
            .unwrap_or(NodeClass::Normal);
        let (border, background) = node_card_colors(class)
            .map_or((border_strong(), theme.popover), |(border, background)| {
                (rgb(border).into(), rgb(background).into())
            });
        let page_hover = page.clone();
        let row_anchors: Vec<NodeId> = rows.iter().filter_map(|row| row.node).collect();
        let capture = capture_rows(row_anchors, &frame.anchors);
        let mut card = v_flex()
            .on_children_prepainted(capture)
            .id(named(format!("xr-node-{anchor}")))
            .test_support()
            .w_full()
            .flex_shrink_0()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .bg(background)
            .p(px(10.))
            .gap(px(2.))
            .when(class == NodeClass::Dim, |card| {
                card.opacity(DIM_NODE_OPACITY)
            })
            .on_hover(move |hovering, _, cx| {
                page_hover
                    .update(cx, |page: &mut RoadmapXrayPage, cx| {
                        if *hovering {
                            page.set_hover(Some(anchor), cx);
                        } else {
                            page.clear_hover_if(anchor, cx);
                        }
                    })
                    .ok();
            })
            .child(Self::card_head(
                cx, theme, page, anchor, title, sub, status, with_caret, collapsed,
            ));
        if !collapsed {
            card = card.children(
                rows.iter()
                    .map(|row| Self::ac_row(theme, frame, page, anchor, class, row)),
            );
        }
        card.into_any_element()
    }

    /// 卡头（ui-usage §1 `.xr-node-h`）：caret + 标题 + slug 等宽 + 状态 pill。
    #[expect(
        clippy::too_many_arguments,
        reason = "卡头字段一次给全，与 node_card 同口径"
    )]
    fn card_head(
        cx: &App,
        theme: &Theme,
        page: &WeakEntity<Self>,
        anchor: NodeId,
        title: &str,
        sub: Option<&str>,
        status: StatusSpec<'_>,
        with_caret: bool,
        collapsed: bool,
    ) -> AnyElement {
        let page_caret = page.clone();
        let mut head = h_flex().items_center().gap(px(6.)).min_w_0();
        if with_caret {
            head = head.child(
                div()
                    .id(named(format!("xr-caret-{anchor}")))
                    .test_support()
                    .flex()
                    .size(px(18.))
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .rounded(px(4.))
                    .text_color(theme.muted_foreground)
                    .hover(|this| this.bg(theme.list_hover))
                    .child(if collapsed {
                        Icon::new(IconName::ChevronRight).size_3()
                    } else {
                        Icon::new(IconName::ChevronDown).size_3()
                    })
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        toggle_caret_at(&page_caret, anchor, cx);
                    }),
            );
        }
        head = head.child(
            div()
                .min_w_0()
                .flex_1()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(title.to_owned()),
        );
        if let Some(sub) = sub {
            head = head.child(
                div()
                    .flex_shrink_0()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(11.))
                    .text_color(theme.muted_foreground)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(sub.to_owned()),
            );
        }
        if let Some((status, variant_of)) = status {
            head = head.child(pill(cx, variant_of(status), status.to_owned()));
        }
        head.into_any_element()
    }

    /// 单列装配：列头（名称 + 计数）+ 可见卡 + 「展开更多」；Spec / Task 列空态。
    #[expect(
        clippy::too_many_lines,
        reason = "四列各自装配与空态 / 列窗口头同处一函数，拆分会散落列语义"
    )]
    fn column(
        &self,
        cx: &App,
        theme: &Theme,
        page: &WeakEntity<Self>,
        column: XrayColumn,
        frame: &HlFrame,
    ) -> AnyElement {
        let code = usize::try_from(column.code()).unwrap_or(0);
        let Some(graph) = self.state.graph.as_ref() else {
            return v_flex().into_any_element();
        };
        let total = column_total(graph, column);
        let (visible, hidden) = node_window(total, self.state.limit_of(column));
        let collapsed = |anchor: NodeId| self.state.collapsed.contains(&anchor);
        let mut card_anchors: Vec<NodeId> = Vec::new();
        let cards: Vec<AnyElement> = match column {
            XrayColumn::Roadmap => {
                let rows: Vec<AcRow> = graph
                    .data
                    .roadmap
                    .product_acs
                    .iter()
                    .enumerate()
                    .map(|(ix, ac)| AcRow {
                        id: ac.id.clone(),
                        text: ac.text.clone(),
                        met: Some(ac.met),
                        node: Some(product_ac_row(ix)),
                    })
                    .collect();
                card_anchors.push(roadmap_card());
                vec![Self::node_card(
                    cx,
                    theme,
                    frame,
                    page,
                    roadmap_card(),
                    &graph.data.roadmap.title,
                    Some(&graph.data.roadmap.slug),
                    Some((&graph.data.roadmap.status, objective_variant)),
                    true,
                    collapsed(roadmap_card()),
                    &rows,
                )]
            }
            XrayColumn::Milestone => graph.data.milestones[..visible]
                .iter()
                .enumerate()
                .map(|(ix, milestone)| {
                    let rows: Vec<AcRow> = milestone
                        .module_acs
                        .iter()
                        .enumerate()
                        .map(|(ac_ix, ac)| AcRow {
                            // 模块 AC 行文案按原型 M{n}-AC{m} 渲染（ui-usage §1）。
                            id: format!("M{}-AC{}", ix + 1, ac_ix + 1),
                            text: ac.text.clone(),
                            met: Some(ac.met),
                            node: Some(module_ac_row(ix, ac_ix)),
                        })
                        .collect();
                    let sub = format!("M{}", ix + 1);
                    let anchor = milestone_card(ix);
                    card_anchors.push(anchor);
                    Self::node_card(
                        cx,
                        theme,
                        frame,
                        page,
                        anchor,
                        &milestone.title,
                        Some(&sub),
                        Some((&milestone.status, objective_variant)),
                        true,
                        collapsed(anchor),
                        &rows,
                    )
                })
                .collect(),
            XrayColumn::Spec => graph.data.specs[..visible]
                .iter()
                .enumerate()
                .map(|(ix, spec)| {
                    let anchor = spec_card(ix);
                    card_anchors.push(anchor);
                    let rows: Vec<AcRow> = spec
                        .acs
                        .iter()
                        .enumerate()
                        .map(|(ac_ix, ac)| AcRow {
                            id: ac.id.clone(),
                            text: ac.text.clone(),
                            met: Some(ac.met),
                            node: Some(spec_ac_row(ix, ac_ix)),
                        })
                        .collect();
                    Self::node_card(
                        cx,
                        theme,
                        frame,
                        page,
                        anchor,
                        &spec.title,
                        Some(&spec.slug),
                        Some((&spec.status, spec_variant)),
                        true,
                        collapsed(anchor),
                        &rows,
                    )
                })
                .collect(),
            XrayColumn::Task => graph.data.tasks[..visible]
                .iter()
                .enumerate()
                .map(|(ix, task)| {
                    let anchor = task_card(ix);
                    card_anchors.push(anchor);
                    let rows: Vec<AcRow> = task
                        .ac_ids
                        .iter()
                        .map(|ac_id| AcRow {
                            id: ac_id.clone(),
                            text: String::new(),
                            met: None,
                            node: None,
                        })
                        .collect();
                    Self::node_card(
                        cx,
                        theme,
                        frame,
                        page,
                        anchor,
                        &task.title,
                        Some(&format!("{}#{}", task.slug, task.local_id)),
                        Some((&task.status, task_variant)),
                        false,
                        false,
                        &rows,
                    )
                })
                .collect(),
        };
        let capture = capture_cards(card_anchors, &frame.anchors);

        let body: Vec<AnyElement> = match column {
            XrayColumn::Spec if total == 0 => {
                vec![Self::column_empty(theme, code, "暂无挂接 Spec")]
            }
            XrayColumn::Task if total == 0 => vec![Self::column_empty(theme, code, "暂无任务")],
            _ => cards,
        };
        // 列窗口头（WireCanvas 同款先例）：计数与「展开更多」置于列头，避免
        // 超视口列把按钮推出可点区。
        let more = hidden.map(|count| {
            let page_more = page.clone();
            Button::new(named(format!("xr-more-{code}")))
                .ghost()
                .xsmall()
                .label(format!("展开更多（还有 {count} 个）"))
                .on_click(move |_, _, cx| {
                    page_more
                        .update(cx, |page: &mut RoadmapXrayPage, cx| {
                            page.expand_column(column, cx);
                        })
                        .ok();
                })
        });

        v_flex()
            .on_children_prepainted(capture)
            .min_w(px(190.))
            .flex_1()
            .min_w_0()
            .gap(px(8.))
            .child(
                h_flex()
                    .id(named(format!("xr-col-head-{code}")))
                    .test_support()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.muted_foreground)
                            .child(COLUMN_LABELS[code]),
                    )
                    .child(
                        h_flex().items_center().gap(px(6.)).children(more).child(
                            div()
                                .id(named(format!("xr-col-count-{code}")))
                                .test_support()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(px(11.))
                                .text_color(theme.muted_foreground)
                                .child(format!("{total}")),
                        ),
                    ),
            )
            .children(body)
            .into_any_element()
    }

    fn column_empty(theme: &Theme, code: usize, text: &str) -> AnyElement {
        div()
            .id(named(format!("xr-empty-{code}")))
            .test_support()
            .w_full()
            .py(px(14.))
            .text_size(px(12.))
            .text_color(theme.muted_foreground)
            .child(text.to_owned())
            .into_any_element()
    }

    fn canvas(
        &self,
        page: &WeakEntity<Self>,
        theme: &Theme,
        frame: &HlFrame,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let app: &App = cx;
        let header = self.header(page, theme, cx);
        let grid = match self.state.graph.as_ref() {
            Some(graph) => {
                let classes = edge_classes(&graph.edges, &frame.out);
                // 画布区（ui-usage §1 `.xr-canvas`）：连线层（绝对定位、画在网格
                // 下层）+ 四列网格；离开画布区清悬浮种子由卡 / 行离场各自收口。
                div()
                    .id(named("xr-board".to_owned()))
                    .relative()
                    .w_full()
                    .child(wire_layer(&graph.edges, &classes, frame))
                    .child(
                        h_flex()
                            .items_start()
                            .gap(px(28.))
                            .child(self.column(app, theme, page, XrayColumn::Roadmap, frame))
                            .child(self.column(app, theme, page, XrayColumn::Milestone, frame))
                            .child(self.column(app, theme, page, XrayColumn::Spec, frame))
                            .child(self.column(app, theme, page, XrayColumn::Task, frame)),
                    )
                    .into_any_element()
            }
            None => h_flex()
                .child(
                    div()
                        .py(px(14.))
                        .text_size(px(12.))
                        .text_color(theme.muted_foreground)
                        .child(if self.failure.is_some() {
                            "读取失败，请重试"
                        } else {
                            "装配中…"
                        }),
                )
                .into_any_element(),
        };
        let page_retry = page.clone();
        let retry = self.failure.is_some().then(|| {
            Button::new("xr-retry")
                .xsmall()
                .outline()
                .label("重试")
                .on_click(move |_, _, cx| {
                    page_retry
                        .update(cx, |page: &mut RoadmapXrayPage, cx| {
                            page.failure = None;
                            page.reload_graph(cx);
                        })
                        .ok();
                })
        });
        // 页头入滚动内容（概览画布同款：主列即滚动容器，页头随内容滚动）。
        v_flex()
            .id("xray-canvas")
            .test_support()
            .self_stretch()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll() // ast-grep-ignore: forge-ui-no-overflow-scroll-y
            .track_scroll(&self.canvas_scroll)
            .vertical_scrollbar(&self.canvas_scroll)
            .bg(theme.background)
            .child(header)
            .child(
                v_flex()
                    .flex_shrink_0()
                    .m(px(16.))
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.popover)
                    .p(px(14.))
                    .gap(px(10.))
                    .child(grid)
                    .children(retry),
            )
            // 画布下方「修订记录」卡（ui-usage §1，与里程碑页共用 shell-common 卡）。
            .child(
                history_card(
                    app,
                    &self
                        .state
                        .graph
                        .as_ref()
                        .map_or_else(Vec::new, |graph| history_entries(&graph.data.history)),
                ),
            )
            .into_any_element()
    }
    /// 每帧高亮上下文：悬浮种子 → shell-common `highlight` 纯函数（本页只接
    /// state 与重绘，不做高亮推导）。
    fn hl_frame(&self) -> HlFrame {
        match self.state.graph.as_ref() {
            Some(graph) => HlFrame {
                out: highlight(&graph.edges, self.state.hover_anchor, &graph.kinship),
                anchors: Rc::default(),
            },
            None => HlFrame {
                out: HighlightOut::default(),
                anchors: Rc::default(),
            },
        }
    }
}

impl Render for RoadmapXrayPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let page = cx.entity().downgrade();
        let frame = self.hl_frame();
        let canvas = self.canvas(&page, &theme, &frame, cx);
        h_flex()
            .id("xray-root")
            .test_support()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(theme.background)
            .child(self.rail.clone())
            .child(canvas)
    }
}

/// 树行键 → 跨页导航目标；Roadmap 行落在本页由壳重建注入 seed。
#[must_use]
fn nav_target(key: &TreeRowKey) -> NavTarget {
    match key {
        TreeRowKey::Overview => NavTarget::Overview,
        TreeRowKey::Ledger => NavTarget::Ledger,
        TreeRowKey::Roadmap(slug) => NavTarget::Roadmap { slug: slug.clone() },
        TreeRowKey::Milestone { roadmap, id } => NavTarget::Milestone {
            roadmap: roadmap.clone(),
            id: id.clone(),
        },
        TreeRowKey::Spec { slug, .. } => NavTarget::SpecDetail {
            slug: slug.clone(),
            view: crate::pages::SpecView::AcLink,
        },
    }
}

impl EventEmitter<NavEvent> for RoadmapXrayPage {}

impl EventEmitter<ShellStatus> for RoadmapXrayPage {}

pub fn build(
    _window: &mut Window,
    cx: &mut Context<Studio>,
    seed: &PageSeed,
) -> Entity<RoadmapXrayPage> {
    let project_key = seed.project_key.clone().unwrap_or_default();
    let reader = Arc::clone(&cx.global::<StudioReaderHandle>().0);
    let faces = decision_faces(cx);
    let initial_slug = match seed.nav.as_ref() {
        Some(NavTarget::Roadmap { slug }) => slug.clone(),
        Some(NavTarget::Milestone { roadmap, .. }) => roadmap.clone(),
        _ => String::new(),
    };
    cx.new(|cx| {
        let page_weak = cx.entity().downgrade();
        let on_row_click: RowClickHandler = Rc::new(move |key, _, cx| {
            let target = nav_target(key);
            page_weak
                .update(
                    cx,
                    |_: &mut RoadmapXrayPage, cx: &mut Context<RoadmapXrayPage>| {
                        cx.emit(NavEvent {
                            target,
                            selection: None,
                        });
                    },
                )
                .ok();
        });
        let rail = cx.new(|cx| TreeRailState::new(TreeRailModel::default(), on_row_click, cx));
        let mut page = RoadmapXrayPage {
            rail,
            reader,
            faces,
            project_key,
            roadmaps: Vec::new(),
            state: XrayState {
                active_roadmap: initial_slug,
                limits: [NODE_BATCH; 4],
                ..XrayState::default()
            },
            failure: None,
            canvas_scroll: ScrollHandle::default(),
        };
        page.reload_tree(cx);
        if !page.state.active_roadmap.is_empty() {
            page.reload_graph(cx);
        }
        page
    })
}
