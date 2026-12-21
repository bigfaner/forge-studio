//! 概览页 L5（ui-usage §1 / architecture §3–§4）：三栏装配（224 / 1fr / 310）、
//! 中画布区块顺序与显示条件、KPI 五格、响应式 <1120；`OverviewEvent` 一次定全，
//! 后续区块卡只发不增。读面装配全部经 `overview_data`，本文件不直接调内核。

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use forge_spec::machines::SpecStatus;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, ClickEvent, Context, Entity, EventEmitter,
    FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render,
    ScrollHandle, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, WeakEntity,
    Window, div, px,
};

use crate::Studio;
use crate::common::widgets::{KpiCell, KpiClick, KpiTone, kpi_strip, kpi_strip_skeleton};
use crate::common::wire::{
    RowClickHandler, TREE_RAIL_WIDTH, TreeRailModel, TreeRailState, TreeRowKey,
};
use crate::pages::project::overview_data::{self, KpiCounts};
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
    OpenSpec { slug: String, view: SpecView },
    OpenRoadmap { slug: String },
    OpenLedger,
    OpenBug { bug_id: String },
    SelectWorker { session_id: String },
    CloseWorker,
    ScrollTo(OverviewBlock),
    OpenTransitionDialog { slug: String },
    OpenDocSequence { title: String, paths: Vec<String> },
    TransitionRequested { slug: String, to: SpecStatus },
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
        | OverviewEvent::TransitionRequested { .. } => None,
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
    /// KPI 读面缓存；None 渲染 Skeleton。
    kpi: Option<KpiCounts>,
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

    /// 事件统一分派：跨页目标上抛 NavEvent，页内目标就地消化。
    pub fn handle_event(&mut self, event: &OverviewEvent, cx: &mut Context<Self>) {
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
            // 各区块卡落地前的预留宿主：事件词汇先行定全，宿主卡逐张接线。
            OverviewEvent::OpenBug { .. }
            | OverviewEvent::SelectWorker { .. }
            | OverviewEvent::CloseWorker
            | OverviewEvent::OpenTransitionDialog { .. }
            | OverviewEvent::OpenDocSequence { .. }
            | OverviewEvent::TransitionRequested { .. }
            | OverviewEvent::OpenSpec { .. }
            | OverviewEvent::OpenRoadmap { .. }
            | OverviewEvent::OpenLedger => {}
        }
    }

    fn kpi_cells(&self, page: &WeakEntity<Self>) -> Vec<KpiCell> {
        let Some(kpi) = self.kpi.as_ref() else {
            return Vec::new();
        };
        let dispatch = {
            move |event: OverviewEvent| -> KpiClick {
                let page = page.clone();
                Rc::new(move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    page.update(cx, |page, cx| page.handle_event(&event, cx))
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
fn card(cx: &App, id: &'static str, head: AnyElement, amber: bool) -> AnyElement {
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
        let mut canvas = v_flex()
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
            .child(card(cx, "ov-active-card", card_title("进行中"), false))
            .child(card(cx, "ov-spec-card", card_title("规格进度"), false))
            .child(card(cx, "ov-bug-card", card_title("待修复 Bug"), false));
        if decisions_shown(self.kpi.as_ref()) {
            let count = self.kpi.as_ref().map_or(0, |kpi| kpi.pending_decisions);
            canvas = canvas.child(card(cx, "ov-dec-card", amber_dot_head(count), true));
        }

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
                    cx.notify();
                })
                .ok();
        })
        .detach();
        OverviewPage {
            rail,
            project_key,
            reader,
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
                title: "t".into(),
                paths: vec!["a.md".into()],
            },
            OverviewEvent::TransitionRequested {
                slug: "s".into(),
                to: SpecStatus::Completed,
            },
        ] {
            assert_eq!(event_nav_target(&event), None, "{event:?} 应页内消化");
        }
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
