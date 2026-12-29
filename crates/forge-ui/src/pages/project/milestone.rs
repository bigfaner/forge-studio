//! 里程碑视图：两栏 224 / 1fr，自上而下页头卡、「承接的 Roadmap AC」行列表、
//! 「AC ↔ Spec」两列连线、「相关 Bug」（为空不渲染），置底修订记录卡。
//! 读面装配经 `milestone_data`，本文件不直接调内核读函数。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use crate::Studio;
use crate::common::bug_read::{
    BugDetailCache, BugPredecessor, load_predecessors, new_detail_cache, open_bug,
};
use crate::common::dialogs::{
    CommitDialogHost, DetailLinkAction, TransitionDialogState, TransitionEdge,
    TransitionEdgeVerdict, bug_dialog_data, detail_dialog, transition_dialog,
};
use crate::common::highlight::{HighlightOut, NodeClass, NodeId, highlight};
use crate::common::status::{
    history_entries, objective_key, objective_status_of, objective_variant,
};
use crate::common::widgets::{self as widgets, history_card, pill};
use crate::common::wire::{
    AnchorMap, MilestoneNode, TreeRailModel, TreeRailState, TreeRowKey, edge_classes,
    node_card_colors, wire_layer,
};
use crate::pages::project::dialog_data::{
    ac_transition_dialog, milestone_transition_dialog, product_ac_detail_dialog,
};
use crate::pages::project::milestone_data::{MilestoneBundle, module_ac_node, spec_node};
use crate::pages::project::overview_data::LoadFailure;
use crate::pages::{NavEvent, NavTarget, PageSeed, SpecView};
use crate::shell_counts::ShellStatus;
use crate::studio_read::{SharedReader, StudioDecisionFaces, StudioReaderHandle, decision_faces};
use crate::theme::{DIM_NODE_OPACITY, border_strong};
use forge_dispatch::studio_read::{
    AcNode, BugCard, GetBugResponse, MilestoneModuleAc, SpecProgress,
};
use forge_spec::machines::MILESTONE_MACHINE;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::Size;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::Dialog;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::theme::Theme;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, ElementId, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, WeakEntity,
    Window, div, px, rgb,
};

#[derive(Clone)]
enum AcToggleTarget {
    Roadmap { slug: String, ac_id: String },
    Milestone { ac_id: String },
}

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
    pub pin: Option<NodeId>,
    pub seq: Option<i64>,
}

pub struct MilestonePage {
    _escape_filter: crate::shell::EscapeExitGuard,
    rail: Option<WeakEntity<TreeRailState>>,
    reader: SharedReader,
    faces: Arc<StudioDecisionFaces>,
    project_key: String,
    state: MilestoneState,
    failure: Option<LoadFailure>,
    scroll: ScrollHandle,
    bug_cache: BugDetailCache,
    bug_detail: Option<Arc<GetBugResponse>>,
    bug_pending_open: bool,
    bug_predecessors: HashMap<String, BugPredecessor>,
    commit_host: CommitDialogHost,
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

/// 列容器子项实测回填：child[0] 为列头，其后按装配序为 link-node。
fn capture_nodes(
    node_anchors: Vec<NodeId>,
    anchors: &Rc<RefCell<AnchorMap>>,
) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
    let anchors = Rc::clone(anchors);
    move |children: Vec<Bounds<Pixels>>, _, _| {
        let mut map = anchors.borrow_mut();
        for (anchor, bounds) in node_anchors.iter().zip(children) {
            map.insert(*anchor, bounds);
        }
    }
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
        .color(cx.theme().success_foreground)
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

/// aria_label 承载文案读数（缓存视图下文本绘制不重采，走查经 label 断言）。
fn empty_card_line(cx: &App, id: &'static str, text: &str) -> AnyElement {
    div()
        .id(named(id.to_owned()))
        .test_support()
        .aria_label(text.to_owned())
        .w_full()
        .py(px(9.))
        .px(px(14.))
        .text_size(px(12.))
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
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

    /// 左树当前选中键（走查断言当前里程碑行高亮回填）。
    #[must_use]
    pub fn rail_selected(&self, cx: &App) -> Option<TreeRowKey> {
        self.rail
            .clone()
            .and_then(|rail| rail.upgrade())
            .and_then(|rail| rail.read(cx).selected().cloned())
    }

    /// 壳层左树模型中定位当前里程碑：(seq, 行键) 同源。
    fn rail_anchor(&self, cx: &App, milestone_id: &str) -> (Option<i64>, Option<TreeRowKey>) {
        let Some(rail) = self.rail.clone().and_then(|rail| rail.upgrade()) else {
            return (None, None);
        };
        milestone_row(rail.read(cx).model(), milestone_id).map_or(
            (None, None),
            |(roadmap, milestone)| {
                (
                    Some(milestone.seq),
                    Some(TreeRowKey::Milestone {
                        roadmap: roadmap.to_owned(),
                        id: milestone.id.clone(),
                    }),
                )
            },
        )
    }

    fn hydrate_from_cache(&mut self, cx: &App) {
        if self.state.milestone_id.is_empty() {
            return;
        }
        let Some(snapshot) = crate::read_cache::NodeSnapshotCache::get_milestone(
            cx,
            &self.project_key,
            &self.state.milestone_id,
        ) else {
            return;
        };
        let (seq, _) = self.rail_anchor(cx, &self.state.milestone_id);
        self.state.seq = seq;
        self.state.data = Some(snapshot.bundle);
        self.bug_predecessors = snapshot.bug_predecessors;
    }

    /// 读面装配：左树模型归壳层（选中回填从壳层实体读），`milestone_view`
    /// 一次调用，后台 Task 装载。
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        let reader = Arc::clone(&self.reader);
        let milestone_id = self.state.milestone_id.clone();
        let rail_entity = self.rail.clone().and_then(|rail| rail.upgrade());
        let (seq, row_key) = self.rail_anchor(cx, &milestone_id);
        let load_milestone_id = milestone_id.clone();
        let task =
            cx.background_executor()
                .spawn_with_priority(gpui_kit::Priority::High, async move {
                    let mut loaded = None;
                    let mut failure = None;
                    let mut predecessors = HashMap::new();
                    if !load_milestone_id.is_empty() {
                        match crate::pages::project::milestone_data::load_milestone_view(
                            &reader,
                            &load_milestone_id,
                        ) {
                            Ok(bundle) => {
                                predecessors = load_predecessors(
                                    &reader,
                                    missing_predecessor_ids(&bundle.bugs),
                                );
                                loaded = Some(bundle);
                            }
                            Err(load_failure) => failure = Some(load_failure),
                        }
                    }
                    (loaded, predecessors, failure)
                });
        cx.spawn(async move |_, cx| {
            let (loaded, predecessors, failure) = task.await;
            page.update(cx, |page, cx| {
                if let Some(bundle) = loaded.as_ref() {
                    crate::read_cache::NodeSnapshotCache::put_milestone(
                        cx,
                        &page.project_key,
                        &milestone_id,
                        crate::read_cache::MilestoneSnapshot {
                            bundle: bundle.clone(),
                            bug_predecessors: predecessors.clone(),
                        },
                    );
                    let hashes = bundle
                        .bugs
                        .iter()
                        .filter_map(|bug| bug.commit_hash.clone())
                        .collect::<Vec<_>>();
                    crate::common::commit_cache::CommitMetaCache::prewarm(
                        &page.project_key,
                        hashes,
                        cx,
                    );
                }
                page.failure = failure;
                page.state.seq = seq;
                page.state.data = loaded;
                page.state.pin = None;
                page.bug_predecessors = predecessors;
                // 面包屑回填：seq 与页头 M{seq} 同源（左树树序）；读失败时不
                // 回填，壳侧按 id 回落显示既有标签。
                if let (Some(seq), Some(bundle)) = (seq, page.state.data.as_ref()) {
                    cx.emit(ShellStatus::Crumb {
                        id: milestone_id.clone(),
                        label: format!("M{seq} · {}", bundle.head.title),
                    });
                }
                if let Some(rail) = &rail_entity {
                    rail.update(cx, |rail, cx| rail.set_selected(row_key.clone(), cx));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 左树里程碑行点击：壳层经 seed 重建本页完成同页切换，页面内不保留
    /// 行点击导航入口。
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
        let data = milestone_transition_dialog(
            &bundle.head.title,
            status,
            edges,
            Rc::new(
                move |edge: &TransitionEdge, note: &str, window: &mut Window, cx| {
                    let Some(to) = edge.id.strip_prefix("ms-tr-").and_then(objective_status_of)
                    else {
                        return;
                    };
                    let faces = Arc::clone(&faces);
                    let milestone_id = milestone_id.clone();
                    let note = note.to_owned();
                    let page = page.clone();
                    window.close_dialog(cx);
                    let task = cx.background_spawn(async move {
                        faces.transition_milestone_status(&milestone_id, to, &note)
                    });
                    window
                        .spawn(cx, async move |cx| {
                            let result = task.await;
                            let _ = page.update_in(cx, |page: &mut MilestonePage, window, cx| {
                                page.settle_transition(result, to.label(), window, cx);
                            });
                        })
                        .detach();
                },
            ),
        );
        let state = TransitionDialogState::new(data, window, cx);
        window.open_dialog(cx, move |_, window, cx| {
            transition_dialog(&state, window, cx)
        });
    }

    fn settle_transition(
        &mut self,
        result: Result<(), crate::studio_read::WriteFailure>,
        to_label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                window.push_notification(
                    Notification::success(format!("已流转里程碑 → {to_label}")),
                    cx,
                );
                cx.emit(ShellStatus::Pending);
                self.reload(cx);
            }
            Err(failure) => window
                .push_notification(Notification::error(format!("状态流转失败：{failure}")), cx),
        }
    }

    fn open_ac_transition_dialog(
        page: WeakEntity<Self>,
        title: &str,
        ac_text: &str,
        current_met: bool,
        target: AcToggleTarget,
        window: &mut Window,
        cx: &mut App,
    ) {
        let data = ac_transition_dialog(
            title,
            ac_text,
            current_met,
            Rc::new(move |_, _, window, cx| {
                window.close_dialog(cx);
                let next_met = !current_met;
                let target = target.clone();
                let _ = page.update(cx, |page: &mut MilestonePage, cx| match target {
                    AcToggleTarget::Roadmap { slug, ac_id } => {
                        page.toggle_roadmap_ac_met(slug, ac_id, next_met, window, cx);
                    }
                    AcToggleTarget::Milestone { ac_id } => {
                        page.toggle_milestone_ac_met(ac_id, next_met, window, cx);
                    }
                });
            }),
        );
        let state = TransitionDialogState::new(data, window, cx);
        state.update(cx, |state, cx| state.select(0, cx));
        window.open_dialog(cx, move |_, window, cx| {
            transition_dialog(&state, window, cx)
        });
    }

    fn toggle_roadmap_ac_met(
        &mut self,
        roadmap_slug: String,
        ac_id: String,
        next_met: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let faces = Arc::clone(&self.faces);
        let project_key = self.project_key.clone();
        let page = cx.entity().downgrade();
        let label =
            crate::common::labels::ac_status_label(if next_met { "met" } else { "unmet" }).label;
        let task = cx.background_spawn(async move {
            faces.set_roadmap_ac_met(&project_key, &roadmap_slug, &ac_id, next_met)
        });
        window
            .spawn(cx, async move |cx| {
                let result = task.await;
                let _ = page.update_in(cx, |page: &mut MilestonePage, window, cx| match result {
                    Ok(()) => {
                        window.push_notification(
                            Notification::success(format!("已更新产品 AC 状态 → {label}")),
                            cx,
                        );
                        cx.emit(ShellStatus::Pending);
                        page.reload(cx);
                    }
                    Err(failure) => window.push_notification(
                        Notification::error(format!("更新产品 AC 状态失败：{failure}")),
                        cx,
                    ),
                });
            })
            .detach();
    }

    fn toggle_milestone_ac_met(
        &mut self,
        ac_id: String,
        next_met: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let faces = Arc::clone(&self.faces);
        let milestone_id = self.state.milestone_id.clone();
        let page = cx.entity().downgrade();
        let label =
            crate::common::labels::ac_status_label(if next_met { "met" } else { "unmet" }).label;
        let task = cx.background_spawn(async move {
            faces.set_milestone_ac_met(&milestone_id, &ac_id, next_met)
        });
        window
            .spawn(cx, async move |cx| {
                let result = task.await;
                let _ = page.update_in(cx, |page: &mut MilestonePage, window, cx| match result {
                    Ok(()) => {
                        window.push_notification(
                            Notification::success(format!("已更新模块 AC 状态 → {label}")),
                            cx,
                        );
                        cx.emit(ShellStatus::Pending);
                        page.reload(cx);
                    }
                    Err(failure) => window.push_notification(
                        Notification::error(format!("更新模块 AC 状态失败：{failure}")),
                        cx,
                    ),
                });
            })
            .detach();
    }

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
        let page_roadmap = page.clone();
        let roadmap_slug = head.roadmap_slug.clone();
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
                    .child(
                        Button::new(named("ms-roadmap-link".to_owned()))
                            .ghost()
                            .xsmall()
                            .child("查看 Roadmap ›")
                            .on_click(move |_, _, cx| {
                                let _ = page_roadmap.update(cx, |_, cx| {
                                    cx.emit(NavEvent {
                                        target: NavTarget::Roadmap {
                                            slug: roadmap_slug.clone(),
                                        },
                                        selection: None,
                                    });
                                });
                            }),
                    )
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
                            .child({
                                let label =
                                    crate::common::labels::objective_status_label(&head.status);
                                pill(cx, label.variant, label.label)
                            })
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

    fn roadmap_ac_card(&self, page: &WeakEntity<Self>, cx: &App) -> AnyElement {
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
                    page,
                    ac,
                    ix + 1,
                    &head.roadmap_slug,
                    &head.title,
                    ix + 1 == bundle.product_acs.len(),
                )
            })
            .collect::<Vec<_>>();
        let body = if bundle.product_acs.is_empty() {
            vec![empty_card_line(cx, "ms-rm-empty", "本里程碑未承接产品 AC")]
        } else {
            rows
        };
        card(
            cx,
            "ms-rm-card",
            card_head(cx, "承接的 Roadmap AC", sub),
            body,
        )
    }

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
        let left_children = if bundle.module_acs.is_empty() {
            vec![empty_card_line(
                cx,
                "ms-module-ac-empty",
                "本里程碑暂无模块 AC",
            )]
        } else {
            left_nodes
        };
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
                &frame.anchors,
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
                            .children(left_children),
                    )
                    .child(
                        v_flex()
                            .on_children_prepainted(right_capture)
                            .flex_basis(px(0.))
                            .flex_grow(0.95)
                            .min_w_0()
                            .gap(px(8.))
                            .children(right_nodes),
                    ),
            );
        let padded_grid = div()
            .id(named("ms-link-grid".to_owned()))
            .test_support()
            .w_full()
            .py(px(4.))
            .px(px(14.))
            .child(grid);
        // 对齐记录 = 模块 AC → Spec 连线（spec_slugs 对齐）：无边即尚无对齐记录。
        let body = if bundle.edges.is_empty() {
            vec![
                padded_grid.into_any_element(),
                empty_card_line(
                    cx,
                    "ms-link-empty",
                    "Goal AC 判据需与模块 AC 判据文本逐字对齐——尚无对齐记录",
                ),
            ]
        } else {
            vec![padded_grid.into_any_element()]
        };
        card(cx, "ms-link-card", card_head(cx, "AC ↔ Spec", sub), body)
    }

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
            .cursor_pointer()
            .on_click({
                let page = page.clone();
                move |_, _, cx| {
                    let _ = page.update(cx, |page, cx| {
                        page.state.pin = (page.state.pin != Some(anchor)).then_some(anchor);
                        cx.notify();
                    });
                }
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
                    .child(Self::module_ac_status_pill(cx, page, ix, module)),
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

    fn module_ac_status_pill(
        cx: &App,
        page: &WeakEntity<Self>,
        ix: usize,
        module: &MilestoneModuleAc,
    ) -> AnyElement {
        let ac_label =
            crate::common::labels::ac_status_label(if module.met { "met" } else { "unmet" });
        let page = page.clone();
        let ac_id = module.id.clone();
        let ac_text = module.text.clone();
        let current_met = module.met;
        let ordinal = ix + 1;
        div()
            .id(named(format!("ms-module-status-{ix}")))
            .test_support()
            .flex_shrink_0()
            .cursor_pointer()
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                Self::open_ac_transition_dialog(
                    page.clone(),
                    &format!("状态流转 · 模块 AC #{ordinal}"),
                    &ac_text,
                    current_met,
                    AcToggleTarget::Milestone {
                        ac_id: ac_id.clone(),
                    },
                    window,
                    cx,
                );
            })
            .child(pill(cx, ac_label.variant, ac_label.label))
            .into_any_element()
    }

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
                    .child({
                        let label = crate::common::labels::spec_status_label(&spec.status);
                        pill(cx, label.variant, label.label)
                    }),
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

    fn bug_card(&self, cx: &App, page: &WeakEntity<MilestonePage>) -> Option<AnyElement> {
        let bundle = self.state.data.as_ref()?;
        if !bundle.renders_bugs() {
            return None;
        }
        let sub = sub_count(cx, "ms-bug-count", format!("{} 条", bundle.bugs.len()));
        let rows = bundle
            .bugs
            .iter()
            .enumerate()
            .map(|(ix, bug)| {
                bug_row(
                    cx,
                    page,
                    ix,
                    bug,
                    &bundle.bugs,
                    &self.bug_predecessors,
                    ix + 1 == bundle.bugs.len(),
                )
            })
            .collect::<Vec<_>>();
        Some(card(
            cx,
            "ms-bug-card",
            card_head(cx, "相关 Bug", sub),
            rows,
        ))
    }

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

    fn swap_bug_target(&mut self, bug_id: &str, cx: &mut Context<Self>) {
        if let Ok(detail) = open_bug(&mut self.bug_cache, &self.reader, bug_id) {
            self.bug_detail = Some(detail);
            cx.notify();
        }
    }

    fn open_bug_transition_dialog(
        &self,
        bug_id: &str,
        summary: &str,
        current_status: forge_project::BugStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let faces = Arc::clone(&self.faces);
        let project_key = self.project_key.clone();
        let bug_id = bug_id.to_owned();
        let page = cx.entity().downgrade();
        let data = crate::common::dialogs::BugTransitionDialogData {
            summary: SharedString::from(summary.to_owned()),
            current_status,
            on_confirm: Rc::new(move |choice, window, cx| {
                crate::common::dialog_stack::clear_in(cx);
                window.close_dialog(cx);
                let faces = Arc::clone(&faces);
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
                    faces.resolve_bug_status(&project_key, &task_bug_id, outcome)
                });
                window
                    .spawn(cx, async move |cx| {
                        let result = task.await;
                        let _ = page.update_in(cx, |page: &mut MilestonePage, window, cx| {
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
        result: Result<(), crate::studio_read::WriteFailure>,
        bug_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                window.push_notification(Notification::success("已更新 Bug 状态"), cx);
                cx.emit(ShellStatus::Pending);
                self.bug_cache.invalidate(&bug_id.to_owned());
                self.bug_detail = None;
                self.reload(cx);
            }
            Err(failure) => {
                window
                    .push_notification(Notification::error(format!("Bug 流转失败：{failure}")), cx);
            }
        }
    }

    fn request_commit_detail(
        &mut self,
        commit_hash: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

    fn hl_frame(&self) -> HlFrame {
        match self.state.data.as_ref() {
            Some(bundle) => HlFrame {
                out: highlight(
                    &bundle.edges,
                    self.state.pin.or(self.state.hover_anchor),
                    &bundle.kinship,
                ),
                anchors: Rc::default(),
            },
            None => HlFrame {
                out: HighlightOut::default(),
                anchors: Rc::default(),
            },
        }
    }
}

fn roadmap_ac_row(
    cx: &App,
    page: &WeakEntity<MilestonePage>,
    ac: &AcNode,
    index: usize,
    roadmap_slug: &str,
    milestone_title: &str,
    last: bool,
) -> AnyElement {
    let theme = cx.theme();
    let ac_label = crate::common::labels::ac_status_label(if ac.met { "met" } else { "unmet" });
    let (word, variant) = (ac_label.label, ac_label.variant);
    let mut dialog_data =
        product_ac_detail_dialog(index, ac, roadmap_slug, &[milestone_title.to_owned()]);
    let open_confirm = |close_first: bool| {
        let page = page.clone();
        let slug = roadmap_slug.to_owned();
        let ac_id = ac.id.clone();
        let ac_text = ac.text.clone();
        let current_met = ac.met;
        move |window: &mut Window, cx: &mut App| {
            if close_first {
                window.close_dialog(cx);
            }
            MilestonePage::open_ac_transition_dialog(
                page.clone(),
                &format!("状态流转 · 产品 AC #{index}"),
                &ac_text,
                current_met,
                AcToggleTarget::Roadmap {
                    slug: slug.clone(),
                    ac_id: ac_id.clone(),
                },
                window,
                cx,
            );
        }
    };
    let dialog_next_label =
        crate::common::labels::ac_status_label(if ac.met { "unmet" } else { "met" }).label;
    let dialog_confirm = open_confirm(true);
    dialog_data.action = Some(crate::common::dialogs::DetailAction {
        id: "ms-rm-ac-toggle",
        label: format!("标记为{dialog_next_label}").into(),
        on_click: Rc::new(move |_, window, cx| dialog_confirm(window, cx)),
    });
    let dialog = Rc::new(dialog_data);
    let row_confirm = open_confirm(false);
    h_flex()
        .id(named(format!("ms-rm-row-{index}")))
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
                        .child(index.to_string()),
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
        .child(
            div()
                .id(named(format!("ms-rm-status-{index}")))
                .test_support()
                .flex_shrink_0()
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    row_confirm(window, cx);
                })
                .child(pill(cx, variant, word)),
        )
        .into_any_element()
}

fn missing_predecessor_ids(bugs: &[BugCard]) -> Vec<String> {
    bugs.iter()
        .filter_map(|bug| bug.recurrence_of.as_deref())
        .filter(|pred| !pred.is_empty() && !bugs.iter().any(|b| b.id == *pred))
        .map(str::to_owned)
        .collect()
}

fn bug_row(
    cx: &App,
    page: &WeakEntity<MilestonePage>,
    ix: usize,
    bug: &BugCard,
    bugs: &[BugCard],
    predecessors: &HashMap<String, BugPredecessor>,
    last: bool,
) -> AnyElement {
    let predecessor = bug
        .recurrence_of
        .as_deref()
        .filter(|pred| !pred.is_empty())
        .map(|pred_id| {
            if let Some(known) = predecessors.get(pred_id) {
                widgets::BugPredecessorView {
                    id: pred_id,
                    status: Some(known.status.as_str()),
                    branch: known.branch.as_deref(),
                    summary: Some(known.summary.as_str()),
                }
            } else if let Some(known) = bugs.iter().find(|item| item.id == pred_id) {
                widgets::BugPredecessorView {
                    id: pred_id,
                    status: Some(known.bug_status.as_str()),
                    branch: known.branch.as_deref(),
                    summary: Some(known.summary.as_str()),
                }
            } else {
                widgets::BugPredecessorView {
                    id: pred_id,
                    status: None,
                    branch: None,
                    summary: None,
                }
            }
        });

    let bug_id = bug.id.clone();
    let page_click = page.clone();
    let on_click = Box::new(move |_: &mut Window, cx: &mut App| {
        page_click
            .update(cx, |page: &mut MilestonePage, cx| {
                page.open_bug_target(&bug_id, cx);
            })
            .ok();
    });

    let on_predecessor_click = bug
        .recurrence_of
        .as_deref()
        .filter(|pred| !pred.is_empty())
        .map(|pred_id| {
            let pred_id = pred_id.to_owned();
            let page_pred = page.clone();
            Box::new(move |_: &mut Window, cx: &mut App| {
                page_pred
                    .update(cx, |page: &mut MilestonePage, cx| {
                        page.open_bug_target(&pred_id, cx);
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
                    .update(cx, |page: &mut MilestonePage, cx| {
                        page.request_commit_detail(&hash, window, cx);
                    })
                    .ok();
            }) as Box<dyn Fn(&mut Window, &mut App) + 'static>
        });

    let on_status_click = bug_status_click(page, &bug.id, &bug.summary, &bug.bug_status);

    widgets::bug_row(
        cx,
        widgets::BugRowView {
            row_id: SharedString::from(format!("ms-bug-row-{}", bug.id)),
            project_key: &bug.project_key,
            id: &bug.id,
            summary: &bug.summary,
            status: &bug.bug_status,
            error_type: bug.error_type.as_deref(),
            error_type_id: Some(SharedString::from(format!("ms-bug-type-{ix}"))),
            status_id: Some(SharedString::from(format!("ms-bug-status-{ix}"))),
            branch: bug.branch.as_deref(),
            commit_hash: bug.commit_hash.as_deref(),
            commit_pill_id: SharedString::from(format!("ms-bug-commit-{}", bug.id)),
            created_at: &bug.created_at,
            reporter: &bug.reporter,
            predecessor,
            copy_text: Some(widgets::format_bug_card_copy_text(bug)),
            last,
            on_click: Some(on_click),
            on_predecessor_click,
            on_commit_click,
            on_status_click,
        },
    )
}

fn bug_status_click(
    page: &WeakEntity<MilestonePage>,
    bug_id: &str,
    summary: &str,
    bug_status: &str,
) -> Option<widgets::BugRowAction> {
    (bug_status == "open").then(|| {
        let bug_id = bug_id.to_owned();
        let summary = summary.to_owned();
        let page_status = page.clone();
        Box::new(move |window: &mut Window, cx: &mut App| {
            crate::common::dialog_stack::clear_in(cx);
            page_status
                .update(cx, |page: &mut MilestonePage, cx| {
                    page.open_bug_transition_dialog(
                        &bug_id,
                        &summary,
                        forge_project::BugStatus::Open,
                        window,
                        cx,
                    );
                })
                .ok();
        }) as widgets::BugRowAction
    })
}

fn bug_dialog(page: &WeakEntity<MilestonePage>, window: &mut Window, cx: &mut App) -> Dialog {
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
    let (task_link, predecessor_link) = bug_dialog_links(&detail.card.row, page);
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
            let _ = page_status.update(cx, |page: &mut MilestonePage, cx| {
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

fn commit_open_link(page: &WeakEntity<MilestonePage>) -> DetailLinkAction {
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

fn bug_dialog_links(
    row: &forge_project::BugRow,
    page: &WeakEntity<MilestonePage>,
) -> (Option<DetailLinkAction>, Option<DetailLinkAction>) {
    let task_link = row
        .source_task_id
        .clone()
        .filter(|task| !task.is_empty())
        .map(|task| {
            let slug = row.container_slug.clone();
            let page = page.clone();
            Rc::new(move |_: &mut Window, cx: &mut App| {
                let Some(slug) = slug.clone() else {
                    return;
                };
                let _ = page.update(cx, |_, cx| {
                    cx.emit(NavEvent {
                        target: NavTarget::SpecDetail {
                            slug,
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
                let _ = page.update(cx, |page, cx| {
                    page.swap_bug_target(&pred, cx);
                });
            }) as DetailLinkAction
        });
    (task_link, predecessor_link)
}

/// 树模型中定位当前里程碑：返回（所属 roadmap slug、节点）——页头 `M{seq}` 标识
/// 与左树高亮选中回填同源。
#[must_use]
fn milestone_row<'a>(
    model: &'a TreeRailModel,
    milestone_id: &str,
) -> Option<(&'a str, &'a MilestoneNode)> {
    model.roadmaps.iter().find_map(|roadmap| {
        roadmap
            .milestones
            .iter()
            .find(|milestone| milestone.id == milestone_id)
            .map(|milestone| (roadmap.slug.as_str(), milestone))
    })
}

impl Render for MilestonePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let page = cx.entity().downgrade();
        if self.bug_pending_open && self.bug_detail.is_some() {
            self.bug_pending_open = false;
            let page = page.clone();
            window.open_dialog(cx, move |_, window, cx| bug_dialog(&page, window, cx));
        }
        let frame = self.hl_frame();
        let loading = self.state.data.is_none();
        let head_card = self.head_card(&page, &theme, cx);
        let rm_card = self.roadmap_ac_card(&page, cx);
        let link_card = self.link_card(&page, &theme, &frame, cx);
        let bug_card = self.bug_card(cx, &page);
        let history = self
            .state
            .data
            .as_ref()
            .map_or_default(|bundle| history_entries(&bundle.history));
        let history_card = history_card(cx, &history);
        let cards = v_flex().flex_shrink_0().m(px(16.)).gap(px(10.)).child(
            match (loading, self.failure.as_ref()) {
                // 三态互斥：读失败 ≠ 装载中 ≠ 已加载；重试按钮只挂失败分支。
                (_, Some(failure)) => {
                    let page_retry = page.clone();
                    let retry = Button::new(named("ms-retry".to_owned()))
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
                        });
                    widgets::failure_bar(cx, "ms-failure", failure.code, retry.into_any_element())
                        .into_any_element()
                }
                (true, None) => widgets::loading_skeleton("ms-skeleton", 3).into_any_element(),
                (false, None) => v_flex()
                    .gap(px(10.))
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
                    .into_any_element(),
            },
        );
        let rail_element = self.rail.clone().and_then(|rail| rail.upgrade());
        h_flex()
            .id(named("milestone-root".to_owned()))
            .test_support()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(theme.background)
            .when_some(rail_element, gpui_kit::ParentElement::child)
            .child(
                v_flex()
                    .id(named("milestone-canvas".to_owned()))
                    .test_support()
                    .self_stretch()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .bg(theme.background)
                    .child(widgets::vertical_scroll_area(
                        &self.scroll,
                        SharedString::from("milestone-canvas-scroll"),
                        |scroller| scroller.bg(theme.background).child(cards),
                    )),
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
        let rail = seed.rail.clone();
        let mut page = MilestonePage {
            _escape_filter: crate::shell::EscapeExits::register_filter(
                cx,
                |page: &MilestonePage, _| page.state.pin.is_some(),
                |page, _, cx| {
                    page.state.pin = None;
                    page.state.hover_anchor = None;
                    cx.notify();
                },
            ),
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
            bug_cache: new_detail_cache(),
            bug_detail: None,
            bug_pending_open: false,
            bug_predecessors: HashMap::new(),
            commit_host: CommitDialogHost::default(),
        };
        page.hydrate_from_cache(cx);
        page.reload(cx);
        page
    })
}
