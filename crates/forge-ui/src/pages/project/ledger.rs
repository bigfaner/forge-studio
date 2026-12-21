//! Bug 台账页（ui-usage §1）：两栏 224 / 1fr 骨架 + 三张分布图行 + 全表卡头与筛选条。
//! 左栏挂壳级 TreeRail（wire.rs 正本）；图表点击接同一份筛选 state（ledger_filter 描述符），
//! 任何筛选变化回第 1 页；表体与详情由后续卡承接。

use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use forge_dispatch::studio_read::BugStats;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::group_box::{GroupBox, GroupBoxVariants as _};
use gpui_kit::component::h_flex;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, TestSupportExt as _, Window, canvas, div, px, rgb,
};

use crate::Studio;
use crate::common::charts::{DonutChart, DonutSlice, TypeBar, TypeBarChart};
use crate::common::widgets::{MultiSelectItem, head_count, multi_select, search_input, segmented};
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

/// 筛选条状态分段（ui-usage §1.2）：全部 + 内核四状态，序与 `STATUS_KEYS` 对齐。
const STATUS_SEG_LABELS: [&str; 5] = ["全部", "待修复", "已修复", "无法复现", "已关闭"];
const STATUS_KEYS: [&str; 4] = ["open", "fixed", "unresolved", "closed"];

const FILTER_BAR_BACKGROUND: u32 = 0xfa_fb_fc;
const TYPE_MULTI_SELECT_WIDTH: f32 = 180.;
const SEARCH_INPUT_WIDTH: f32 = 220.;

pub struct LedgerPage {
    project_key: String,
    rail: Entity<TreeRailState>,
    /// 读模型经构造注入（studio-read-faces 4.6）：由壳组合根传入 SharedReader。
    reader: SharedReader,
    snapshot: Option<LedgerSnapshot>,
    filter: LedgerFilter,
    search: Entity<InputState>,
    _search_events: Subscription,
    /// 类型柱图容器实测宽：条数窗口只认上一帧真实布局，不算几何。
    bar_slot_width: Rc<Cell<f32>>,
}

impl std::fmt::Debug for LedgerPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LedgerPage")
            .field("project_key", &self.project_key)
            .field("loaded", &self.snapshot.is_some())
            .field("filter", &self.filter)
            .finish_non_exhaustive()
    }
}

impl LedgerPage {
    /// 读面装配（architecture §2）：门面 `load_ledger_view` 一次（stats + list 同筛）。
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let project_key = self.project_key.clone();
        let filter = self.filter.clone();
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

    /// 装载后的全表 total（按当前筛选）：卡头「共 N 条」的数据口径。
    #[must_use]
    pub fn total(&self) -> Option<u64> {
        self.snapshot.as_ref().map(|snapshot| snapshot.rows.total)
    }

    /// 当前筛选 state：走查按它断言图表点击与筛选条的双向同步。
    #[must_use]
    pub fn filter(&self) -> &LedgerFilter {
        &self.filter
    }

    /// 翻页入口：分页器（后续卡）与走查共用；筛选语义不变、不重置页码。
    pub fn go_to_page(&mut self, page: u64, cx: &mut Context<Self>) {
        self.filter.go_to_page(page);
        self.reload(cx);
    }

    fn apply_filter(&mut self, cx: &mut Context<Self>, mutate: impl FnOnce(&mut LedgerFilter)) {
        mutate(&mut self.filter);
        self.filter.page = 1;
        cx.notify();
        self.reload(cx);
    }

    fn status_segment_index(&self) -> usize {
        self.filter
            .status
            .as_deref()
            .and_then(|key| STATUS_KEYS.iter().position(|&candidate| candidate == key))
            .map_or(0, |position| position + 1)
    }

    fn status_selected_index(&self) -> Option<usize> {
        self.filter
            .status
            .as_deref()
            .and_then(|key| STATUS_KEYS.iter().position(|&candidate| candidate == key))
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
fn chart_card(cx: &App, id: &'static str, title: &str, body: AnyElement) -> AnyElement {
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
        let shown_names: Vec<String> = windowed
            .shown
            .iter()
            .map(|(name, _)| name.clone())
            .collect();
        let (status, recurrence, type_body) =
            self.chart_entities(snapshot, bars, windowed.overflow, shown_names, cx);
        Self::charts_row_layout(status, recurrence, type_body, cx)
    }

    fn chart_entities(
        &self,
        snapshot: &LedgerSnapshot,
        bars: Vec<TypeBar>,
        overflow: usize,
        shown_names: Vec<String>,
        cx: &mut Context<Self>,
    ) -> (Entity<DonutChart>, Entity<DonutChart>, AnyElement) {
        let status_selected = self.status_selected_index();
        let recurrence_selected = self.filter.recurrence_only.then_some(0);
        let selected_types: Option<BTreeSet<SharedString>> = (!self.filter.error_types.is_empty())
            .then(|| {
                self.filter
                    .error_types
                    .iter()
                    .cloned()
                    .map(SharedString::from)
                    .collect()
            });
        let on_status_select = cx.listener(|this, index: &usize, _, cx| {
            let key = STATUS_KEYS.get(*index).map(|key| (*key).to_owned());
            this.apply_filter(cx, |filter| {
                filter.status = if filter.status == key { None } else { key };
            });
        });
        let on_recurrence_select = cx.listener(|this, index: &usize, _, cx| {
            if *index != 0 {
                return;
            }
            this.apply_filter(cx, |filter| {
                filter.recurrence_only = !filter.recurrence_only;
            });
        });
        let on_bar_click = cx.listener(move |this, index: &usize, _, cx| {
            let Some(name) = shown_names.get(*index).cloned() else {
                return;
            };
            this.apply_filter(cx, |filter| filter.toggle_error_type(&name));
        });
        let status = cx.new(|_| {
            let on_select = move |index: usize, window: &mut Window, cx: &mut App| {
                on_status_select(&index, window, cx);
            };
            DonutChart::new("ledger-donut-status", status_slices(&snapshot.stats))
                .selected(status_selected)
                .on_select(on_select)
        });
        let recurrence = cx.new(|_| {
            let on_select = move |index: usize, window: &mut Window, cx: &mut App| {
                on_recurrence_select(&index, window, cx);
            };
            DonutChart::new(
                "ledger-donut-recurrence",
                recurrence_slices(&snapshot.stats),
            )
            .selected(recurrence_selected)
            .on_select(on_select)
        });
        let types = cx.new(|_| {
            let on_click = move |index: usize, window: &mut Window, cx: &mut App| {
                on_bar_click(&index, window, cx);
            };
            TypeBarChart::new("ledger-type-chart", bars)
                .overflow(overflow)
                .selected(selected_types)
                .on_bar_click(on_click)
        });
        let slot = Rc::clone(&self.bar_slot_width);
        let type_body = div()
            .relative()
            .w_full()
            .child(types)
            .child(width_recorder(&slot))
            .into_any_element();
        (status, recurrence, type_body)
    }

    fn charts_row_layout(
        status: Entity<DonutChart>,
        recurrence: Entity<DonutChart>,
        type_body: AnyElement,
        cx: &App,
    ) -> AnyElement {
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

    fn bug_table_card(&self, snapshot: &LedgerSnapshot, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let total = snapshot.rows.total;
        let head = h_flex()
            .id("ledger-card-head")
            .test_support()
            .flex_1()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .id("ledger-card-title")
                    .test_support()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child("Bug 列表"),
            )
            .child(head_count(cx, "ledger-total", format!("共 {total} 条")));
        let filter_bar = self.filter_bar(snapshot, cx);
        GroupBox::new()
            .outline()
            .title(head)
            .child(filter_bar)
            .into_any_element()
    }

    fn filter_bar(&self, snapshot: &LedgerSnapshot, cx: &mut Context<Self>) -> AnyElement {
        let items: Vec<MultiSelectItem> = snapshot
            .stats
            .by_error_type
            .iter()
            .map(|row| MultiSelectItem {
                key: SharedString::from(row.error_type.clone()),
                label: SharedString::from(row.error_type.clone()),
                count: row.total as usize,
            })
            .collect();
        let selected: BTreeSet<SharedString> = self
            .filter
            .error_types
            .iter()
            .cloned()
            .map(SharedString::from)
            .collect();
        let recurrence_count = snapshot.stats.recurrence.recurrence;
        let on_segment = cx.listener(|this, index: &usize, _, cx| {
            let status = if *index == 0 {
                None
            } else {
                STATUS_KEYS.get(index - 1).map(|key| (*key).to_owned())
            };
            this.apply_filter(cx, |filter| filter.status = status);
        });
        let on_types_change = cx.listener(|this, next: &BTreeSet<SharedString>, _, cx| {
            let types: BTreeSet<String> = next.iter().map(ToString::to_string).collect();
            this.apply_filter(cx, |filter| filter.error_types = types);
        });
        let on_recurrence_toggle = cx.listener(|this, _, _, cx| {
            this.apply_filter(cx, |filter| {
                filter.recurrence_only = !filter.recurrence_only;
            });
        });
        h_flex()
            .id("ledger-filter-bar")
            .test_support()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .py(px(8.))
            .bg(rgb(FILTER_BAR_BACKGROUND))
            .child(segmented(
                "ledger-status-seg",
                &STATUS_SEG_LABELS,
                self.status_segment_index(),
                on_segment,
            ))
            .child(multi_select(
                "ledger-type-msel",
                px(TYPE_MULTI_SELECT_WIDTH),
                &items,
                &selected,
                move |next: BTreeSet<SharedString>, window: &mut Window, cx: &mut App| {
                    on_types_change(&next, window, cx);
                },
            ))
            .child(
                Button::new("ledger-recurrence-btn")
                    .outline()
                    .xsmall()
                    .label(SharedString::from(format!(
                        "仅看复发链 ({recurrence_count})"
                    )))
                    .toggled(self.filter.recurrence_only)
                    .on_click(on_recurrence_toggle),
            )
            .child(
                div()
                    .id("ledger-search-wrap")
                    .test_support()
                    .child(search_input(&self.search, SEARCH_INPUT_WIDTH)),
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
                let card = self.bug_table_card(snapshot, cx);
                v_flex()
                    .id("ledger-main")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .p(px(24.))
                    .gap(px(12.))
                    .child(charts)
                    .child(card)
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

pub fn build(window: &mut Window, cx: &mut Context<Studio>, seed: &PageSeed) -> Entity<LedgerPage> {
    let project_key = seed.project_key.clone().unwrap_or_default();
    let reader = Arc::clone(&cx.global::<StudioReaderHandle>().0);
    let search =
        cx.new(|cx| InputState::new(window, cx).placeholder("搜索摘要 / 描述 / 错误类型…"));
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
        let search_events = cx.subscribe(
            &search,
            |page, _, event: &InputEvent, cx: &mut Context<LedgerPage>| {
                if matches!(event, InputEvent::Change) {
                    let search = page.search.read(cx).value().clone();
                    page.apply_filter(cx, move |filter| filter.search = search.to_string());
                }
            },
        );
        let mut page = LedgerPage {
            project_key,
            rail,
            reader,
            snapshot: None,
            filter: LedgerFilter::default(),
            search,
            _search_events: search_events,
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

    #[test]
    fn status_segment_index_maps_keys_to_segment_order() {
        let index_of = |status: Option<&str>| {
            status
                .and_then(|key| STATUS_KEYS.iter().position(|&candidate| candidate == key))
                .map_or(0, |position| position + 1)
        };
        assert_eq!(index_of(None), 0, "全部 = 首段");
        assert_eq!(index_of(Some("open")), 1);
        assert_eq!(index_of(Some("fixed")), 2);
        assert_eq!(index_of(Some("unresolved")), 3);
        assert_eq!(index_of(Some("closed")), 4);
        assert_eq!(index_of(Some("unknown")), 0, "未知状态回落到全部");
    }
}
