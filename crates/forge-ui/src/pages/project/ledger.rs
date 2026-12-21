//! Bug 台账页（ui-usage §1）：两栏 224 / 1fr 骨架 + 三张分布图行。
//! 左栏挂壳级 TreeRail（wire.rs 正本），右栏只做分布图行；全表与详情由后续卡承接。

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use forge_dispatch::studio_read::BugStats;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::h_flex;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    TestSupportExt as _, Window, canvas, div, px, rgb,
};

use crate::Studio;
use crate::common::charts::{DonutChart, DonutSlice, TypeBar, TypeBarChart};
use crate::common::wire::{RowClickHandler, TreeRailModel, TreeRailState};
use crate::pages::NavEvent;
use crate::pages::PageSeed;
use crate::pages::project::ledger_data::{LedgerSnapshot, load_ledger_view};
use crate::pages::project::ledger_filter::{
    LedgerFilter, recurrence_segments, status_segments, type_bar_chart,
};
use crate::pages::project::overview::nav_target;
use crate::shell_counts::ShellStatus;
use crate::studio_read::SharedReader;
use crate::studio_read::StudioReaderHandle;
use crate::theme::{DOT_AMBER, DOT_GREEN, DOT_NEUTRAL, DOT_RED, dot_color};

/// 状态环形图四段：固定顺序 待修复 / 已修复 / 无法复现 / 已关闭（ui-usage §1.1）。
const STATUS_LABELS: [&str; 4] = ["待修复", "已修复", "无法复现", "已关闭"];
const STATUS_COLORS: [u32; 4] = [DOT_RED, DOT_GREEN, DOT_AMBER, DOT_NEUTRAL];

/// 复发链环形图两段：复发（琥珀）/ 首次登记（绿）。
const RECURRENCE_LABELS: [&str; 2] = ["复发", "首次登记"];
const RECURRENCE_COLORS: [u32; 2] = [DOT_AMBER, DOT_GREEN];

pub struct LedgerPage {
    project_key: String,
    rail: Entity<TreeRailState>,
    /// 读模型经构造注入（studio-read-faces 4.6）：由壳组合根传入 SharedReader。
    reader: SharedReader,
    snapshot: Option<LedgerSnapshot>,
    /// 类型柱图容器实测宽：条数窗口只认上一帧真实布局，不算几何。
    bar_slot_width: Rc<Cell<f32>>,
}

impl std::fmt::Debug for LedgerPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LedgerPage")
            .field("project_key", &self.project_key)
            .field("loaded", &self.snapshot.is_some())
            .finish_non_exhaustive()
    }
}

impl LedgerPage {
    /// 读面装配（architecture §2）：门面 `load_ledger_view` 一次（stats + list 同筛）。
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let project_key = self.project_key.clone();
        let filter = LedgerFilter::default();
        let reader = Arc::clone(&self.reader);
        let stats_input = filter.to_stats_input(&project_key);
        let list_input = filter.to_list_input(&project_key);
        cx.spawn(async move |this, cx| {
            let snapshot = load_ledger_view(&reader, &stats_input, &list_input);
            this.update(cx, |page, _| page.snapshot = snapshot.ok())
                .ok();
        })
        .detach();
    }

    #[must_use]
    pub fn is_loaded(&self) -> bool {
        self.snapshot.is_some()
    }

    /// 装载后的统计投影：走查按它断言「显示 = 数据」。
    #[must_use]
    pub fn stats(&self) -> Option<&BugStats> {
        self.snapshot.as_ref().map(|snapshot| &snapshot.stats)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "bug 计数是 UI 规模小整数，u64→u32 无精度损失"
)]
fn segment(label: &str, color: u32, count: u64) -> DonutSlice {
    DonutSlice {
        label: SharedString::from(label.to_owned()),
        count: count as u32,
        color: dot_color(color),
    }
}

fn status_slices(stats: &BugStats) -> Vec<DonutSlice> {
    let counts: Vec<u64> = status_segments(stats)
        .into_iter()
        .map(|(_, count)| count)
        .collect();
    STATUS_LABELS
        .iter()
        .zip(STATUS_COLORS)
        .zip(counts)
        .map(|((label, color), count)| segment(label, color, count))
        .collect()
}

fn recurrence_slices(stats: &BugStats) -> Vec<DonutSlice> {
    let counts: Vec<u64> = recurrence_segments(stats)
        .into_iter()
        .map(|(_, count)| count)
        .collect();
    RECURRENCE_LABELS
        .iter()
        .zip(RECURRENCE_COLORS)
        .zip(counts)
        .map(|((label, color), count)| segment(label, color, count))
        .collect()
}

/// `.chart-card`（ui-usage §1.1）：padding 11×13、h4 11.5px 600 `--tx-3`、圆角 10。
/// gpui-kit GroupBox 是 `.card` 语义（38px 卡头条 + 12.5px 前景标题），与 chart-card
/// 无卡头、小号标题的形态不同，故按手册数值自绘容器。
fn chart_card(cx: &gpui_kit::App, id: &'static str, title: &str, body: AnyElement) -> AnyElement {
    let theme = cx.theme();
    div()
        .id(id)
        .test_support()
        .flex()
        .flex_col()
        .gap(px(8.))
        .rounded(px(10.))
        .border_1()
        .bg(rgb(0xff_ff_ff))
        .py(px(11.))
        .px(px(13.))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.muted_foreground)
                .child(title.to_owned()),
        )
        .child(body)
        .into_any_element()
}

/// 记录所在容器 bounds 的透明画布：条数窗口换算只认上一帧真实布局，不算几何。
fn width_recorder(slot: &Rc<Cell<f32>>) -> impl IntoElement + use<> {
    let slot = Rc::clone(slot);
    canvas(
        move |_, _, _| {},
        move |bounds, (), _, _| slot.set(bounds.size.width.as_f32()),
    )
    .absolute()
    .inset_0()
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "bug 计数是 UI 规模小整数，u64→u32 无精度损失"
)]
impl LedgerPage {
    fn bug_charts_row(
        &self,
        snapshot: &LedgerSnapshot,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let measured = self.bar_slot_width.get();
        let container_width = if measured > 0.0 {
            measured
        } else {
            window.viewport_size().width.as_f32()
        };
        let windowed = type_bar_chart(&snapshot.stats, container_width);
        let bars: Vec<TypeBar> = windowed
            .shown
            .iter()
            .map(|(name, count)| TypeBar {
                name: SharedString::from(name.clone()),
                count: *count as u32,
            })
            .collect();
        let status =
            cx.new(|_| DonutChart::new("ledger-donut-status", status_slices(&snapshot.stats)));
        let recurrence = cx.new(|_| {
            DonutChart::new(
                "ledger-donut-recurrence",
                recurrence_slices(&snapshot.stats),
            )
        });
        let types =
            cx.new(|_| TypeBarChart::new("ledger-type-chart", bars).overflow(windowed.overflow));
        let slot = Rc::clone(&self.bar_slot_width);
        let type_body = div()
            .relative()
            .w_full()
            .child(types)
            .child(width_recorder(&slot));
        h_flex()
            .id("ledger-charts")
            .test_support()
            .items_stretch()
            .gap(px(10.))
            .child(
                div()
                    .id("ledger-chart-status")
                    .test_support()
                    .w(px(230.))
                    .flex_shrink_0()
                    .child(chart_card(
                        cx,
                        "chart-status-card",
                        "按状态分布",
                        status.into_any_element(),
                    )),
            )
            .child(
                div()
                    .id("ledger-chart-recurrence")
                    .test_support()
                    .w(px(230.))
                    .flex_shrink_0()
                    .child(chart_card(
                        cx,
                        "chart-recurrence-card",
                        "复发链",
                        recurrence.into_any_element(),
                    )),
            )
            .child(
                div()
                    .id("ledger-chart-types")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .child(chart_card(
                        cx,
                        "chart-types-card",
                        "按错误类型分布",
                        type_body.into_any_element(),
                    )),
            )
            .into_any_element()
    }
}

impl Render for LedgerPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let stage = match self.snapshot.as_ref() {
            Some(snapshot) => {
                let charts = self.bug_charts_row(snapshot, window, cx);
                div()
                    .id("ledger-main")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .p(px(24.))
                    .child(charts)
                    .into_any_element()
            }
            None => div()
                .id("ledger-main")
                .test_support()
                .flex_1()
                .min_w_0()
                .into_any_element(),
        };
        h_flex()
            .id("ledger-page")
            .test_support()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(theme.background)
            .child(self.rail.clone())
            .child(stage)
    }
}

impl EventEmitter<NavEvent> for LedgerPage {}

impl EventEmitter<ShellStatus> for LedgerPage {}

pub fn build(_: &mut Window, cx: &mut Context<Studio>, seed: &PageSeed) -> Entity<LedgerPage> {
    let project_key = seed.project_key.clone().unwrap_or_default();
    let reader = Arc::clone(&cx.global::<StudioReaderHandle>().0);
    cx.new(|cx| {
        let page_weak = cx.entity().downgrade();
        let on_row_click: RowClickHandler = Rc::new(move |key, _, cx| {
            let Some(target) = nav_target(key) else {
                return;
            };
            page_weak
                .update(cx, |_, cx| {
                    cx.emit(NavEvent {
                        target,
                        selection: None,
                    });
                })
                .ok();
        });
        let rail = cx.new(|cx| TreeRailState::new(TreeRailModel::default(), on_row_click, cx));
        let mut page = LedgerPage {
            project_key,
            rail,
            reader,
            snapshot: None,
            bar_slot_width: Rc::new(Cell::new(0.0)),
        };
        page.reload(cx);
        page
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_dispatch::studio_read::BugStats;
    use forge_project::repos::BugStatus;
    use forge_project::service::RecurrenceSplit;

    use super::*;

    fn stats(open: u64, fixed: u64, unresolved: u64, closed: u64) -> BugStats {
        let mut by_status = BTreeMap::new();
        for (status, count) in [
            (BugStatus::Open, open),
            (BugStatus::Fixed, fixed),
            (BugStatus::Unresolved, unresolved),
            (BugStatus::Closed, closed),
        ] {
            if count > 0 {
                by_status.insert(status, count);
            }
        }
        BugStats {
            by_status,
            by_error_type: Vec::new(),
            recurrence: RecurrenceSplit::default(),
        }
    }

    #[test]
    fn status_slices_fix_four_segment_order_and_colors() {
        let slices = status_slices(&stats(2, 1, 0, 3));
        let labels: Vec<&str> = slices.iter().map(|s| s.label.as_ref()).collect();
        assert_eq!(labels, ["待修复", "已修复", "无法复现", "已关闭"]);
        let counts: Vec<u32> = slices.iter().map(|s| s.count).collect();
        assert_eq!(counts, [2, 1, 0, 3]);
        let colors: Vec<_> = slices.iter().map(|s| s.color).collect();
        assert_eq!(
            colors,
            vec![
                dot_color(DOT_RED),
                dot_color(DOT_GREEN),
                dot_color(DOT_AMBER),
                dot_color(DOT_NEUTRAL),
            ]
        );
    }

    #[test]
    fn recurrence_slices_fix_two_segment_order_and_colors() {
        let slices = recurrence_slices(&stats(0, 0, 0, 0));
        let labels: Vec<&str> = slices.iter().map(|s| s.label.as_ref()).collect();
        assert_eq!(labels, ["复发", "首次登记"]);
        assert_eq!(slices[0].color, dot_color(DOT_AMBER));
        assert_eq!(slices[1].color, dot_color(DOT_GREEN));
    }

    #[test]
    fn palette_neighbors_never_repeat() {
        for total in 1..=24 {
            let indices = crate::common::graph::palette_indices(total);
            assert!(
                indices.windows(2).all(|pair| pair[0] != pair[1]),
                "total {total} 相邻柱同色"
            );
        }
    }
}
