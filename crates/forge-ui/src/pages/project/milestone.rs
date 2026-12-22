//! 里程碑视图 L5（ui-usage §2）：两栏 224 / 1fr，自上而下页头卡（标题 + 备注 +
//! MiniBar + n/m AC + 状态 pill 流转弹窗）、「承接的 Roadmap AC」行列表、
//! 「AC ↔ Spec」两列连线（1.15fr / 0.95fr，列距 56，link-node 悬浮规则同透视
//! 页）、「相关 Bug」（bugs 为空不渲染），置底修订记录卡。读面装配经
//! `milestone_data`，本文件不直接调内核读函数。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use crate::Studio;
use crate::common::dialogs::{
    DetailDialogData, DetailDialogKind, DetailRow, TransitionDialogData, TransitionDialogState,
    TransitionEdge, TransitionEdgeVerdict, detail_dialog, transition_dialog,
};
use crate::common::highlight::{
    Edge, EdgeClass, EdgeKey, HighlightOut, NodeClass, NodeId, highlight,
};
use crate::common::widgets::{
    HistoryEntry, HistoryLine, HistoryPill, PillVariant, history_card, pill,
};
use crate::common::wire::{
    RowClickHandler, TreeRailModel, TreeRailState, TreeRowKey, edge_style, node_card_colors,
};
use crate::pages::project::milestone_data::{MilestoneBundle, module_ac_node, spec_node};
use crate::pages::project::overview_data::LoadFailure;
use crate::pages::project::tree_source::load_tree_rail;
use crate::pages::{NavEvent, NavTarget, PageSeed};
use crate::shell_counts::ShellStatus;
use crate::studio_read::{
    SharedReader, StudioDecisionFaces, StudioReaderHandle, decision_faces, stderr_diag_sink,
};
use crate::theme::{DIM_NODE_OPACITY, border_strong};
use forge_dispatch::studio_read::{AcNode, BugCard, HistoryRow, MilestoneModuleAc, SpecProgress};
use forge_spec::machines::{MILESTONE_MACHINE, ObjectiveStatus, SpecStatus};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::Size;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::theme::Theme;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, ElementId, Entity, EventEmitter, FontWeight,
    Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Path, PathBuilder, Pixels,
    Point, Render, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, WeakEntity, Window, canvas, div, point, px, rgb,
};

/// 连线锚点实测几何（prepaint 回填、paint 期消费），窗口坐标。
type AnchorMap = HashMap<NodeId, Bounds<Pixels>>;

/// 每帧高亮上下文：`common::highlight` 输出 + 锚点实测几何。
struct HlFrame {
    out: HighlightOut,
    anchors: Rc<RefCell<AnchorMap>>,
}

/// 里程碑视图状态：读面束、悬浮锚点与树序（页头 `M{seq}` 标识）。
#[derive(Debug, Default)]
pub struct MilestoneState {
    pub milestone_id: String,
    pub data: Option<MilestoneBundle>,
    pub hover_anchor: Option<NodeId>,
    pub seq: Option<i64>,
}

pub struct MilestonePage {
    rail: Entity<TreeRailState>,
    reader: SharedReader,
    faces: Arc<StudioDecisionFaces>,
    project_key: String,
    state: MilestoneState,
    failure: Option<LoadFailure>,
    scroll: ScrollHandle,
}

impl std::fmt::Debug for MilestonePage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MilestonePage")
            .field("project_key", &self.project_key)
            .field("state", &self.state)
            .field("failure", &self.failure)
            .finish_non_exhaustive()
    }
}

/// 连线几何（透视页同形：`M x1 y1 C cx y1, cx y2, x2 y2`，cx = 中点）。
fn wire_path(start: Point<Pixels>, end: Point<Pixels>, width: f32) -> Option<Path> {
    let mut builder = PathBuilder::stroke(px(width));
    builder.move_to(start);
    let mid_x = px(f32::midpoint(start.x.as_f32(), end.x.as_f32()));
    builder.cubic_bezier_to(end, point(mid_x, start.y), point(mid_x, end.y));
    builder.build().ok()
}

/// 边端点：出边右缘中点 → 入边左缘中点。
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

/// 列容器子项实测回填：child[0] 为列头，其后按装配序为 link-node。
fn capture_nodes(
    node_anchors: Vec<NodeId>,
    anchors: &Rc<RefCell<AnchorMap>>,
) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
    let anchors = Rc::clone(anchors);
    move |children: Vec<Bounds<Pixels>>, _, _| {
        let mut map = anchors.borrow_mut();
        for (anchor, bounds) in node_anchors.iter().zip(children.iter().skip(1)) {
            map.insert(*anchor, *bounds);
        }
    }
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

/// 连线层：画在网格下层，两端锚缺失或零尺寸的边不画（透视页同形）。
fn wire_layer(edges: &[Edge], classes: &[EdgeClass], frame: &HlFrame) -> AnyElement {
    let anchors = Rc::clone(&frame.anchors);
    let edges = edges.to_vec();
    let classes = classes.to_vec();
    canvas(
        move |_, _, _| {},
        move |_, (), window, _| {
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

/// 目标态（里程碑）pill 词色：同透视页 Roadmap / Milestone 口径。
#[must_use]
fn objective_variant(status: &str) -> PillVariant {
    match status {
        "in_progress" => PillVariant::Accent,
        "awaiting_acceptance" => PillVariant::Amber,
        "completed" => PillVariant::Green,
        _ => PillVariant::Gray,
    }
}

/// Spec pill 词色：同透视页 Spec 列口径。
#[must_use]
fn spec_variant(status: &str) -> PillVariant {
    match status {
        "awaiting_approval" | "awaiting_acceptance" => PillVariant::Amber,
        "approved" | "in_progress" => PillVariant::Accent,
        "completed" => PillVariant::Green,
        _ => PillVariant::Gray,
    }
}

/// Bug 状态 pill 词色：同概览页待修复 Bug 卡口径。
#[must_use]
fn bug_variant(status: &str) -> PillVariant {
    match status {
        "open" => PillVariant::Red,
        "unresolved" => PillVariant::Amber,
        "fixed" => PillVariant::Green,
        _ => PillVariant::Gray,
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

#[must_use]
pub(crate) fn spec_status_of(status: &str) -> Option<SpecStatus> {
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

/// 流转史行状态 → （词, 色）：目标态 / Spec 态分别走各自词表，未知态原文灰显。
#[must_use]
fn history_status_pill(status: &str) -> HistoryPill {
    if let Some(objective) = objective_status_of(status) {
        return HistoryPill {
            variant: objective_variant(status),
            label: objective.label().into(),
        };
    }
    if let Some(spec) = spec_status_of(status) {
        return HistoryPill {
            variant: spec_variant(status),
            label: spec.label().into(),
        };
    }
    HistoryPill {
        variant: PillVariant::Gray,
        label: status.to_owned().into(),
    }
}

/// 流转史行 → 修订记录卡条目（shell-common §3.3：from pill → to pill）。
#[must_use]
pub(crate) fn history_entries(rows: &[HistoryRow]) -> Vec<HistoryEntry> {
    rows.iter()
        .map(|row| HistoryEntry {
            line: HistoryLine::Transition {
                from: history_status_pill(&row.from_status),
                to: history_status_pill(&row.to_status),
            },
            note: None,
            actor: row.actor.clone().into(),
            time: row.created_at.clone().into(),
        })
        .collect()
}

fn named(id: String) -> ElementId {
    ElementId::Name(id.into())
}

/// 右列 Spec 卡清单：与 `milestone_data::assemble` 的 spec_index_of 同序
/// （按模块 AC 的 spec_progress 首现序），保证边端点与列内序号一致。
#[must_use]
fn linked_specs(bundle: &MilestoneBundle) -> Vec<SpecProgress> {
    let mut specs: Vec<SpecProgress> = Vec::new();
    for module in &bundle.module_acs {
        for progress in &module.spec_progress {
            if !specs.iter().any(|known| known.slug == progress.slug) {
                specs.push(progress.clone());
            }
        }
    }
    specs
}

/// 迷你进度条（原型 `.mini-bar` 58×5 绿条）：gpui-kit 官方 `Progress` 收窄定高复用。
#[expect(
    clippy::cast_precision_loss,
    reason = "AC 达标率展示用百分比，u64 计数在此量级无精度风险"
)]
fn mini_bar(id: &'static str, met: u64, total: u64, cx: &App) -> AnyElement {
    let pct = if total == 0 {
        0.
    } else {
        met as f32 / total as f32 * 100.
    };
    Progress::new(named(id.to_owned()))
        .with_size(Size::Size(px(5.)))
        .value(pct.clamp(0., 100.))
        .color(cx.theme().success)
        .w(px(58.))
        .into_any_element()
}

/// 卡容器（概览页 `.card` 同形）：白底、边线、radius-lg、卡头浅底带下边线。
fn card(
    cx: &App,
    id: &'static str,
    head: AnyElement,
    body: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    let theme = cx.theme();
    v_flex()
        .id(named(id.to_owned()))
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
                .bg(crate::theme::head_surface())
                .border_b_1()
                .border_color(theme.border)
                .child(head),
        )
        .children(body)
        .into_any_element()
}

/// 卡头右侧 `.sub` 计数（等宽 11.5 `--tx-3`）。
fn sub_count(cx: &App, id: &'static str, text: String) -> AnyElement {
    div()
        .id(named(id.to_owned()))
        .test_support()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(11.5))
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

/// 卡头：标题 + 右侧 sub。
fn card_head(cx: &App, title: &str, sub: AnyElement) -> AnyElement {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(cx.theme().foreground)
                .child(title.to_owned()),
        )
        .child(sub)
        .into_any_element()
}

impl MilestonePage {
    /// 里程碑状态读数（走查断言用）。
    #[must_use]
    pub fn milestone(&self) -> &MilestoneState {
        &self.state
    }

    /// 读面失败码读数（走查诊断用）。
    #[must_use]
    pub fn failure_code(&self) -> Option<&'static str> {
        self.failure.as_ref().map(|failure| failure.code)
    }

    /// 读面装配：左树模型（取 seq）+ `milestone_view` 一次调用，后台 Task 装载。
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let reader = Arc::clone(&self.reader);
        let project_key = self.project_key.clone();
        let milestone_id = self.state.milestone_id.clone();
        cx.spawn(async move |_, cx| {
            let model = load_tree_rail(&reader, &project_key, stderr_diag_sink());
            let seq = milestone_seq(&model, &milestone_id);
            let mut loaded = None;
            let mut failure = None;
            if !milestone_id.is_empty() {
                match crate::pages::project::milestone_data::load_milestone_view(
                    &reader,
                    &milestone_id,
                ) {
                    Ok(bundle) => loaded = Some(bundle),
                    Err(load_failure) => failure = Some(load_failure),
                }
            }
            page.update(cx, |page, cx| {
                page.failure = failure;
                page.state.seq = seq;
                page.state.data = loaded;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 左树里程碑行点击：同页切换目标里程碑后重装配。
    fn navigate(&mut self, target: NavTarget, cx: &mut Context<Self>) {
        if let NavTarget::Milestone { id, .. } = &target {
            if *id != self.state.milestone_id {
                self.state.milestone_id.clone_from(id);
                self.state.hover_anchor = None;
                self.reload(cx);
                cx.notify();
            }
        } else {
            cx.emit(NavEvent {
                target,
                selection: None,
            });
        }
    }

    fn set_hover(&mut self, anchor: Option<NodeId>, cx: &mut Context<Self>) {
        if self.state.hover_anchor != anchor {
            self.state.hover_anchor = anchor;
            cx.notify();
        }
    }

    /// 离场清种子只在当前仍指向该锚时生效。
    fn clear_hover_if(&mut self, was: NodeId, cx: &mut Context<Self>) {
        if self.state.hover_anchor == Some(was) {
            self.state.hover_anchor = None;
            cx.notify();
        }
    }

    /// 页头状态 pill → 里程碑流转弹窗：边表取内核 `MILESTONE_MACHINE`（显示 =
    /// 实际可切换边），确认直落 `transition_milestone` 写径；成功后重装配。
    fn open_transition_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bundle) = self.state.data.as_ref() else {
            return;
        };
        let Some(status) = objective_status_of(&bundle.head.status) else {
            return;
        };
        let milestone_id = bundle.head.id.clone();
        let page = cx.entity().downgrade();
        let edges: Vec<TransitionEdge> = MILESTONE_MACHINE
            .available_transitions(status)
            .into_iter()
            .map(|(to, meta)| TransitionEdge {
                id: SharedString::from(format!("ms-tr-{}", objective_key(to))),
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
            title: format!("状态流转 · milestone {}", bundle.head.title).into(),
            status_variant: objective_variant(objective_key(status)),
            status_label: status.label().into(),
            checks: Vec::new(),
            docs: Vec::new(),
            edges,
            on_confirm: Some(Rc::new(
                move |edge: &TransitionEdge, note: &str, window: &mut Window, cx| {
                    let Some(to) = edge.id.strip_prefix("ms-tr-").and_then(objective_status_of)
                    else {
                        return;
                    };
                    match faces.transition_milestone_status(&milestone_id, to, note) {
                        Ok(()) => {
                            window.push_notification(
                                Notification::success(format!("已流转里程碑 → {}", to.label())),
                                cx,
                            );
                            page.update(cx, |page: &mut MilestonePage, cx| {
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
                },
            )),
            on_docs: None,
        };
        let state = TransitionDialogState::new(data, window, cx);
        window.open_dialog(cx, move |_, window, cx| {
            transition_dialog(&state, window, cx)
        });
    }

    /// 页头卡（ui-usage §2.1）：左标题 + 备注，右 MiniBar + n/m AC + 状态 pill。
    fn head_card(&self, page: &WeakEntity<Self>, theme: &Theme, cx: &App) -> AnyElement {
        let Some(bundle) = self.state.data.as_ref() else {
            return div().into_any_element();
        };
        let head = &bundle.head;
        let seq_label = self
            .state
            .seq
            .map_or_else(String::new, |seq| format!("M{seq} · "));
        let page_pill = page.clone();
        h_flex()
            .items_start()
            .justify_between()
            .gap(px(16.))
            .px(px(16.))
            .py(px(12.))
            .child(
                v_flex()
                    .min_w_0()
                    .gap(px(3.))
                    .child(
                        div()
                            .id(named("ms-title".to_owned()))
                            .test_support()
                            .text_size(px(14.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(format!("{seq_label}{}", head.title)),
                    )
                    .children(head.note.clone().map(|note| {
                        div()
                            .id(named("ms-note".to_owned()))
                            .test_support()
                            .text_size(px(12.))
                            .text_color(theme.muted_foreground)
                            .child(note)
                    })),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(10.))
                    .child(mini_bar("ms-bar", head.ac_done, head.ac_total, cx))
                    .child(
                        div()
                            .id(named("ms-ac-count".to_owned()))
                            .test_support()
                            .font_family(theme.mono_font_family.clone())
                            .text_size(px(12.))
                            .text_color(theme.foreground)
                            .child(format!("{}/{} AC", head.ac_done, head.ac_total)),
                    )
                    .child(
                        Button::new(named("ms-status-pill".to_owned()))
                            .ghost()
                            .xsmall()
                            .child(pill(
                                cx,
                                objective_variant(&head.status),
                                head.status.clone(),
                            ))
                            .on_click(move |_, window, cx| {
                                page_pill
                                    .update(cx, |page: &mut MilestonePage, cx| {
                                        page.open_transition_dialog(window, cx);
                                    })
                                    .ok();
                            }),
                    ),
            )
            .into_any_element()
    }

    /// 「承接的 Roadmap AC」卡（ui-usage §2.2）：行 = 产品 AC 标识 + 文案 /
    /// 已达标·待达标 pill；行点击 → 产品 AC 摘要弹窗。
    fn roadmap_ac_card(&self, cx: &App) -> AnyElement {
        let Some(bundle) = self.state.data.as_ref() else {
            return div().into_any_element();
        };
        let head = &bundle.head;
        let sub = sub_count(
            cx,
            "ms-rm-count",
            format!("{} · {} 条", head.roadmap_slug, bundle.product_acs.len()),
        );
        let rows = bundle
            .product_acs
            .iter()
            .enumerate()
            .map(|(ix, ac)| {
                roadmap_ac_row(
                    cx,
                    ac,
                    &head.roadmap_slug,
                    &head.title,
                    ix + 1 == bundle.product_acs.len(),
                )
            })
            .collect::<Vec<_>>();
        card(
            cx,
            "ms-rm-card",
            card_head(cx, "承接的 Roadmap AC", sub),
            rows,
        )
    }

    /// 「AC ↔ Spec」卡（ui-usage §2.3）：两列 1.15fr / 0.95fr 列距 56，
    /// 模块 AC 行 → Spec 卡连线，悬浮规则同透视页。
    fn link_card(
        &self,
        page: &WeakEntity<Self>,
        theme: &Theme,
        frame: &HlFrame,
        cx: &App,
    ) -> AnyElement {
        let Some(bundle) = self.state.data.as_ref() else {
            return div().into_any_element();
        };
        let specs = linked_specs(bundle);
        let sub = sub_count(
            cx,
            "ms-link-count",
            format!(
                "{} 条模块 AC · {} 份 Spec",
                bundle.module_acs.len(),
                specs.len()
            ),
        );
        let left_anchors: Vec<NodeId> = (0..bundle.module_acs.len()).map(module_ac_node).collect();
        let right_anchors: Vec<NodeId> = (0..specs.len()).map(spec_node).collect();
        let left_capture = capture_nodes(left_anchors, &frame.anchors);
        let right_capture = capture_nodes(right_anchors, &frame.anchors);
        let seq = self.state.seq.unwrap_or(0);
        let left_nodes: Vec<AnyElement> = bundle
            .module_acs
            .iter()
            .enumerate()
            .map(|(ix, module)| Self::module_ac_node_el(cx, page, theme, frame, seq, ix, module))
            .collect();
        let right_nodes: Vec<AnyElement> = specs
            .iter()
            .enumerate()
            .map(|(ix, spec)| Self::spec_node_el(cx, page, theme, frame, ix, spec))
            .collect();
        let grid = div()
            .relative()
            .w_full()
            .child(wire_layer(
                &bundle.edges,
                &edge_classes(&bundle.edges, &frame.out),
                frame,
            ))
            .child(
                h_flex()
                    .items_start()
                    .gap(px(56.))
                    .child(
                        v_flex()
                            .on_children_prepainted(left_capture)
                            .flex_basis(px(0.))
                            .flex_grow(1.15)
                            .min_w_0()
                            .gap(px(8.))
                            .child(Self::column_head(
                                theme,
                                "MILESTONE AC",
                                bundle.module_acs.len(),
                                "ms-col-head-1",
                            ))
                            .children(left_nodes),
                    )
                    .child(
                        v_flex()
                            .on_children_prepainted(right_capture)
                            .flex_basis(px(0.))
                            .flex_grow(0.95)
                            .min_w_0()
                            .gap(px(8.))
                            .child(Self::column_head(
                                theme,
                                "SPEC",
                                specs.len(),
                                "ms-col-head-2",
                            ))
                            .children(right_nodes),
                    ),
            );
        card(
            cx,
            "ms-link-card",
            card_head(cx, "AC ↔ Spec", sub),
            [grid.into_any_element()],
        )
    }

    /// 列头（原型 `.link-col-h`）：等宽列名 + 计数。
    fn column_head(theme: &Theme, label: &str, count: usize, id: &'static str) -> AnyElement {
        h_flex()
            .id(named(id.to_owned()))
            .test_support()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .child(
                div()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.muted_foreground)
                    .child(label.to_owned()),
            )
            .child(
                div()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(11.))
                    .text_color(theme.muted_foreground)
                    .child(count.to_string()),
            )
            .into_any_element()
    }

    /// 左列模块 AC link-node（ui-usage §2.3）：`M{seq}-AC{n}` 等宽 + 承接产品
    /// AC pill + 状态 pill，下方文案 12px。悬浮写行锚，四态边框由 highlight 驱动。
    fn module_ac_node_el(
        cx: &App,
        page: &WeakEntity<Self>,
        theme: &Theme,
        frame: &HlFrame,
        seq: i64,
        ix: usize,
        module: &MilestoneModuleAc,
    ) -> AnyElement {
        let anchor = module_ac_node(ix);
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
        let status = if module.met {
            ("已达标", PillVariant::Green)
        } else {
            ("待达标", PillVariant::Gray)
        };
        v_flex()
            .id(named(format!("ms-node-{anchor}")))
            .test_support()
            .w_full()
            .flex_shrink_0()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .bg(background)
            .p(px(10.))
            .gap(px(6.))
            .when(class == NodeClass::Dim, |node| {
                node.opacity(DIM_NODE_OPACITY)
            })
            .on_hover(move |hovering, _, cx| {
                page_hover
                    .update(cx, |page: &mut MilestonePage, cx| {
                        if *hovering {
                            page.set_hover(Some(anchor), cx);
                        } else {
                            page.clear_hover_if(anchor, cx);
                        }
                    })
                    .ok();
            })
            .child(
                h_flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .id(named(format!("ms-module-id-{ix}")))
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .font_family(theme.mono_font_family.clone())
                            .text_size(px(11.5))
                            .text_color(theme.foreground)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(format!("M{seq}-AC{}", ix + 1)),
                    )
                    .child(pill(cx, PillVariant::Gray, module.address.clone()))
                    .child(pill(cx, status.1, status.0)),
            )
            .child(
                div()
                    .id(named(format!("ms-module-text-{ix}")))
                    .test_support()
                    .text_size(px(12.))
                    .text_color(theme.secondary_foreground)
                    .child(module.text.clone()),
            )
            .into_any_element()
    }

    /// 右列 Spec link-node（ui-usage §2.3）：slug 等宽 600 + 状态 pill、标题、
    /// 一行 `mini-bar · n/m AC · n/m 任务` 11px。悬浮规则同左列。
    fn spec_node_el(
        cx: &App,
        page: &WeakEntity<Self>,
        theme: &Theme,
        frame: &HlFrame,
        ix: usize,
        spec: &SpecProgress,
    ) -> AnyElement {
        let anchor = spec_node(ix);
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
        v_flex()
            .id(named(format!("ms-node-{anchor}")))
            .test_support()
            .w_full()
            .flex_shrink_0()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .bg(background)
            .p(px(10.))
            .gap(px(6.))
            .when(class == NodeClass::Dim, |node| {
                node.opacity(DIM_NODE_OPACITY)
            })
            .on_hover(move |hovering, _, cx| {
                page_hover
                    .update(cx, |page: &mut MilestonePage, cx| {
                        if *hovering {
                            page.set_hover(Some(anchor), cx);
                        } else {
                            page.clear_hover_if(anchor, cx);
                        }
                    })
                    .ok();
            })
            .child(
                h_flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .id(named(format!("ms-spec-slug-{ix}")))
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .font_family(theme.mono_font_family.clone())
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(spec.slug.clone()),
                    )
                    .child(pill(cx, spec_variant(&spec.status), spec.status.clone())),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.foreground)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(spec.title.clone()),
            )
            .child(
                h_flex()
                    .id(named(format!("ms-spec-meta-{ix}")))
                    .test_support()
                    .items_center()
                    .gap(px(6.))
                    .child(mini_bar("ms-spec-bar", spec.ac_met, spec.ac_total, cx))
                    .child(
                        div()
                            .font_family(theme.mono_font_family.clone())
                            .text_size(px(11.))
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{}/{} AC · {}/{} 任务",
                                spec.ac_met, spec.ac_total, spec.tasks_done, spec.tasks_total
                            )),
                    ),
            )
            .into_any_element()
    }

    /// 「相关 Bug」卡（ui-usage §2.4）：仅下属 Spec 有 Bug 时渲染；
    /// 行点击开 Bug 详情（台账弹窗宿主后置接线，本页先落行）。
    fn bug_card(&self, cx: &App) -> Option<AnyElement> {
        let bundle = self.state.data.as_ref()?;
        if !bundle.renders_bugs() {
            return None;
        }
        let sub = sub_count(cx, "ms-bug-count", format!("{} 条", bundle.bugs.len()));
        let rows = bundle
            .bugs
            .iter()
            .enumerate()
            .map(|(ix, bug)| bug_row(cx, bug, ix + 1 == bundle.bugs.len()))
            .collect::<Vec<_>>();
        Some(card(
            cx,
            "ms-bug-card",
            card_head(cx, "相关 Bug", sub),
            rows,
        ))
    }

    fn hl_frame(&self) -> HlFrame {
        match self.state.data.as_ref() {
            Some(bundle) => HlFrame {
                out: highlight(&bundle.edges, self.state.hover_anchor, &bundle.kinship),
                anchors: Rc::default(),
            },
            None => HlFrame {
                out: HighlightOut::default(),
                anchors: Rc::default(),
            },
        }
    }
}

/// 「承接的 Roadmap AC」行：标识等宽 + 文案，右侧达标 pill；行点击 → 产品 AC
/// 摘要弹窗（ui-usage §3，数据取本页已加载 MilestoneView 缓存）。
fn roadmap_ac_row(
    cx: &App,
    ac: &AcNode,
    roadmap_slug: &str,
    milestone_title: &str,
    last: bool,
) -> AnyElement {
    let theme = cx.theme();
    let (word, variant) = if ac.met {
        ("已达标", PillVariant::Green)
    } else {
        ("待达标", PillVariant::Gray)
    };
    let dialog = Rc::new(DetailDialogData {
        title: ac.id.clone().into(),
        badge: Some(if ac.met { "已达标" } else { "待达标" }.into()),
        desc: Some(ac.text.clone().into()),
        kind: DetailDialogKind::Stacked,
        rows: vec![
            DetailRow::text("所属路线图", roadmap_slug.to_owned()),
            DetailRow::text("承接里程碑", milestone_title.to_owned()),
        ],
        markdown: None,
        action: None,
    });
    h_flex()
        .id(named(format!("ms-rm-row-{}", ac.id)))
        .test_support()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .py(px(9.))
        .px(px(14.))
        .cursor_pointer()
        .hover(|style| style.bg(crate::theme::head_surface()))
        .when(!last, |row| row.border_b_1().border_color(theme.border))
        .on_click(move |_, window, cx| {
            let dialog = Rc::clone(&dialog);
            window.open_dialog(cx, move |_, window, cx| detail_dialog(&dialog, window, cx));
        })
        .child(
            h_flex()
                .min_w_0()
                .flex_1()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.foreground)
                        .child(ac.id.clone()),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(12.5))
                        .text_color(theme.secondary_foreground)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(ac.text.clone()),
                ),
        )
        .child(pill(cx, variant, word))
        .into_any_element()
}

/// 相关 Bug 行：`id · 摘要` / `首发任务 · 报告人` / 错误类型 pill + 状态 pill。
fn bug_row(cx: &App, bug: &BugCard, last: bool) -> AnyElement {
    let theme = cx.theme();
    let meta = [
        bug.source_task_id.clone().unwrap_or_default(),
        bug.reporter.clone(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    h_flex()
        .id(named(format!("ms-bug-row-{}", bug.id)))
        .test_support()
        .w_full()
        .items_start()
        .justify_between()
        .gap(px(12.))
        .py(px(9.))
        .px(px(14.))
        .hover(|style| style.bg(crate::theme::head_surface()))
        .when(!last, |row| row.border_b_1().border_color(theme.border))
        .child(
            v_flex()
                .min_w_0()
                .flex_1()
                .gap(px(3.))
                .child(
                    h_flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.foreground)
                                .child(bug.id.clone()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.foreground)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(bug.summary.clone()),
                        ),
                )
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(11.5))
                        .text_color(theme.muted_foreground)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(meta),
                ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(6.))
                .children(
                    bug.error_type
                        .clone()
                        .filter(|ty| !ty.is_empty())
                        .map(|error_type| pill(cx, PillVariant::Accent, error_type)),
                )
                .child(pill(
                    cx,
                    bug_variant(&bug.bug_status),
                    bug.bug_status.clone(),
                )),
        )
        .into_any_element()
}

/// 树行键 → 跨页导航目标；里程碑行在本页内切换。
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

/// 树模型中里程碑的 seq（页头 `M{seq}` 标识取树序，读面单次调用同源）。
#[must_use]
fn milestone_seq(model: &TreeRailModel, milestone_id: &str) -> Option<i64> {
    model
        .roadmaps
        .iter()
        .flat_map(|roadmap| roadmap.milestones.iter())
        .find(|milestone| milestone.id == milestone_id)
        .map(|milestone| milestone.seq)
}

impl Render for MilestonePage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let page = cx.entity().downgrade();
        let frame = self.hl_frame();
        let loading = self.state.data.is_none();
        let head_card = self.head_card(&page, &theme, cx);
        let rm_card = self.roadmap_ac_card(cx);
        let link_card = self.link_card(&page, &theme, &frame, cx);
        let bug_card = self.bug_card(cx);
        let history = self
            .state
            .data
            .as_ref()
            .map_or_default(|bundle| history_entries(&bundle.history));
        let history_card = history_card(cx, &history);
        let retry = self.failure.is_some().then(|| {
            let page_retry = page.clone();
            Button::new(named("ms-retry".to_owned()))
                .xsmall()
                .outline()
                .label("重试")
                .on_click(move |_, _, cx| {
                    page_retry
                        .update(cx, |page: &mut MilestonePage, cx| {
                            page.failure = None;
                            page.reload(cx);
                        })
                        .ok();
                })
        });
        let cards = v_flex()
            .flex_shrink_0()
            .m(px(16.))
            .gap(px(10.))
            .when(loading, |column| {
                column.child(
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
            })
            .when(!loading, |column| {
                column
                    .child(
                        div()
                            .id(named("ms-head-card".to_owned()))
                            .test_support()
                            .w_full()
                            .flex_shrink_0()
                            .bg(theme.popover)
                            .border_1()
                            .border_color(theme.border)
                            .rounded(theme.radius_lg)
                            .child(head_card),
                    )
                    .child(rm_card)
                    .child(link_card)
                    .children(bug_card)
                    .child(history_card)
                    .children(retry)
            });
        h_flex()
            .id(named("milestone-root".to_owned()))
            .test_support()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(theme.background)
            .child(self.rail.clone())
            .child(
                v_flex()
                    .id(named("milestone-canvas".to_owned()))
                    .test_support()
                    .self_stretch()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_y_scroll() // ast-grep-ignore: forge-ui-no-overflow-scroll-y
                    .track_scroll(&self.scroll)
                    .vertical_scrollbar(&self.scroll)
                    .bg(theme.background)
                    .child(cards),
            )
    }
}

impl EventEmitter<NavEvent> for MilestonePage {}

impl EventEmitter<ShellStatus> for MilestonePage {}

pub fn build(
    _window: &mut Window,
    cx: &mut Context<Studio>,
    seed: &PageSeed,
) -> Entity<MilestonePage> {
    let project_key = seed.project_key.clone().unwrap_or_default();
    let reader = Arc::clone(&cx.global::<StudioReaderHandle>().0);
    let faces = decision_faces(cx);
    let milestone_id = match seed.nav.as_ref() {
        Some(NavTarget::Milestone { id, .. }) => id.clone(),
        _ => String::new(),
    };
    cx.new(|cx| {
        let page_weak = cx.entity().downgrade();
        let on_row_click: RowClickHandler = Rc::new(move |key, _, cx| {
            let target = nav_target(key);
            page_weak
                .update(
                    cx,
                    |page: &mut MilestonePage, cx: &mut Context<MilestonePage>| {
                        page.navigate(target, cx);
                    },
                )
                .ok();
        });
        let rail = cx.new(|cx| TreeRailState::new(TreeRailModel::default(), on_row_click, cx));
        let mut page = MilestonePage {
            rail,
            reader,
            faces,
            project_key,
            state: MilestoneState {
                milestone_id,
                ..MilestoneState::default()
            },
            failure: None,
            scroll: ScrollHandle::default(),
        };
        page.reload(cx);
        page
    })
}
