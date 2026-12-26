use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::chart::{BarChart, PieChart};
use gpui_kit::component::h_flex;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Bounds, Context, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, ParentElement as _, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, canvas, div, px,
    relative,
};

use crate::common::graph;
use crate::theme::{dot_color, hl, type_color};

/// 环形图直径（components.md §4 DonutChart）。
pub const DONUT_SIZE_PX: f32 = 72.0;
/// 环外半径：72px 环铺满容器。
pub const DONUT_OUTER_RADIUS: f32 = 36.0;
/// 环内半径占外半径比例。
pub const DONUT_INNER_RATIO: f32 = 0.6;
/// 弧段间隔角（弧度）。
pub const DONUT_PAD_ANGLE: f32 = 0.03;

/// 柱图总高：柱区 60（柱高 = 数量 ÷ 最大 × 60）+ 横轴标签行 18 + 柱顶计数行 12。
pub const BAR_CHART_HEIGHT_PX: f32 = 90.0;

/// 与 gpui-base plot 内部常量同值（VALUE_AXIS_GAP 下限 32、AXIS_GAP 18）：
/// 值轴刻度是整数计数，宽度不超过 32px 时 gutter 恒取下限。
pub const VALUE_AXIS_GUTTER: f32 = 32.0;
pub const BAND_AXIS_GAP: f32 = 18.0;

#[derive(Clone, Debug)]
pub struct DonutSlice {
    pub label: SharedString,
    pub count: u32,
    pub color: Hsla,
}

#[derive(Clone, Debug)]
pub struct TypeBar {
    pub name: SharedString,
    pub count: u32,
}

type OnIndex = Rc<dyn Fn(usize, &mut Window, &mut App)>;

type BoundsSlot = Rc<RefCell<Option<Bounds<Pixels>>>>;

fn bounds_slot() -> BoundsSlot {
    Rc::new(RefCell::new(None))
}

/// 记录所在容器 bounds 的透明画布：鼠标命中换算只认上一帧真实布局，不算几何。
fn bounds_recorder(slot: &BoundsSlot) -> impl IntoElement + use<> {
    let slot = Rc::clone(slot);
    canvas(
        move |_, _, _| {},
        move |bounds, (), _, _| *slot.borrow_mut() = Some(bounds),
    )
    .absolute()
    .inset_0()
}

/// 弧段命中：与 gpui-base `Arc::contains` 同一口径——屏角 0 点在 12 点钟方向顺时针，
/// 半径在 [内, 外] 区间。返回原始数据下标（0 值弧不画但下标保留）。
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "计数转 f32 参与角度比例，UI 规模小整数精度足够"
)]
pub fn donut_slice_at(slices: &[DonutSlice], dx: f32, dy: f32) -> Option<usize> {
    let radius = dx.hypot(dy);
    if !(DONUT_OUTER_RADIUS * DONUT_INNER_RATIO..=DONUT_OUTER_RADIUS).contains(&radius) {
        return None;
    }
    let angle = (dy.atan2(dx) + std::f32::consts::FRAC_PI_2).rem_euclid(std::f32::consts::TAU);
    let total: f32 = slices.iter().map(|s| s.count as f32).sum();
    let mut start = 0.0_f32;
    for (index, slice) in slices.iter().enumerate() {
        if slice.count == 0 {
            continue;
        }
        let delta = slice.count as f32 / total * std::f32::consts::TAU;
        if (start..start + delta).contains(&angle) {
            return Some(index);
        }
        start += delta;
    }
    None
}

/// 柱命中：与 `BarChart` 纵向布局同口径——值轴 gutter 让位在左，带槽均分剩余宽度，
/// 柱体落在自己的带槽内，按带槽下取整取带。dy 落在横轴标签行（含）不命中。
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "命中下标取整截断，UI 规模小整数精度足够"
)]
pub fn bar_index_at(width: f32, height: f32, count: usize, dx: f32, dy: f32) -> Option<usize> {
    if count == 0 || dy < 0.0 || dy > height - BAND_AXIS_GAP || dx < VALUE_AXIS_GUTTER {
        return None;
    }
    let step = (width - VALUE_AXIS_GUTTER) / count as f32;
    if step <= 0.0 {
        return None;
    }
    let index = ((dx - VALUE_AXIS_GUTTER) / step).floor() as usize;
    Some(index.min(count - 1))
}

/// 柱图窗口拆分（components.md §4）：条数走 `graph::bar_window`，调用方把
/// 显示部分喂给图表、溢出数喂给溢出文案。
#[must_use]
pub fn type_bar_window(width: f32, bars: &[TypeBar]) -> (Vec<TypeBar>, usize) {
    let (shown, hidden) = graph::bar_window(width, bars.len());
    (bars[..shown].to_vec(), hidden)
}

impl std::fmt::Debug for DonutChart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DonutChart")
            .field("id", &self.id)
            .field("slices", &self.slices)
            .field("selected", &self.selected)
            .finish_non_exhaustive()
    }
}

pub struct DonutChart {
    id: SharedString,
    slices: Vec<DonutSlice>,
    selected: Option<usize>,
    on_select: Option<OnIndex>,
    pie_bounds: BoundsSlot,
}

impl DonutChart {
    pub fn new(id: impl Into<SharedString>, slices: Vec<DonutSlice>) -> Self {
        Self {
            id: id.into(),
            slices,
            selected: None,
            on_select: None,
            pie_bounds: bounds_slot(),
        }
    }

    #[must_use]
    pub fn selected(mut self, selected: Option<usize>) -> Self {
        self.selected = selected;
        self
    }

    pub fn set_slices(&mut self, slices: Vec<DonutSlice>) {
        self.slices = slices;
    }

    pub fn set_selected(&mut self, selected: Option<usize>) {
        self.selected = selected;
    }

    #[must_use]
    pub fn on_select(mut self, on_select: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(on_select));
        self
    }

    fn emit(&self, index: usize, window: &mut Window, cx: &mut App) {
        if let Some(on_select) = self.on_select.as_ref() {
            on_select(index, window, cx);
        }
    }

    fn legend_row(&self, index: usize, cx: &App) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let slice = &self.slices[index];
        let id = ElementId::from(SharedString::from(format!("{}-legend-{index}", self.id)));
        let selected = self.selected == Some(index);
        let dim = slice.count == 0 || (self.selected.is_some() && !selected);
        let mono = theme.mono_font_family.clone();
        div()
            .id(id)
            .test_support()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(6.))
            .py(px(2.))
            .rounded(px(4.))
            .when(selected, |row| row.bg(theme.list_active))
            .when(dim, |row| row.opacity(0.45))
            .on_mouse_down(MouseButton::Left, {
                let proxy = self.click_proxy();
                move |_, window, cx| proxy.emit(index, window, cx)
            })
            .child(div().size(px(7.)).rounded_full().bg(slice.color))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(theme.foreground)
                    .child(slice.label.clone()),
            )
            .child(
                div()
                    .font_family(mono)
                    .text_size(px(11.5))
                    .text_color(theme.muted_foreground)
                    .child(slice.count.to_string()),
            )
    }

    /// 图例行与弧命中的点击代理：克隆回调与命中所需数据，不借用渲染中的 self。
    fn click_proxy(&self) -> Self {
        Self {
            id: self.id.clone(),
            slices: self.slices.clone(),
            selected: self.selected,
            on_select: self.on_select.clone(),
            pie_bounds: Rc::clone(&self.pie_bounds),
        }
    }
}

/// 横向条形图一行（ui-shape §6.2）：左类目标签、右单色条形、行尾数值。
/// 官方 BarChart 复用核销：其条形/标签在 plot 画布内部绘制，类目标签不是可查询
/// 元素（走查需断言标签 bounds 互不相交）、「其余 N 类合计」行可点展开也无官方
/// 对应机械——台账图落本组件，官方 BarChart 保留给 theme_components 展示面。
#[derive(Clone, Debug)]
pub struct TypeRow {
    pub name: SharedString,
    pub count: u32,
}

/// 标签列宽：类目名 11.5px 单行省略，超出进 tooltip。
pub const TYPE_ROW_LABEL_WIDTH: f32 = 140.0;
/// 行尾数值列最小宽（等宽数字，右对齐）。
const TYPE_ROW_VALUE_MIN_W: f32 = 28.0;
/// 条形高。
const TYPE_ROW_BAR_H: f32 = 10.0;

pub struct TypeRowChart {
    id: SharedString,
    rows: Vec<TypeRow>,
    /// 选中的类型名集合：非空时未选中行压暗（opacity 0.35，与 DonutChart 同口径）。
    selected: Option<BTreeSet<SharedString>>,
    on_row_click: Option<OnIndex>,
}

impl std::fmt::Debug for TypeRowChart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TypeRowChart")
            .field("id", &self.id)
            .field("rows", &self.rows)
            .finish_non_exhaustive()
    }
}

impl TypeRowChart {
    pub fn new(id: impl Into<SharedString>, rows: Vec<TypeRow>) -> Self {
        Self {
            id: id.into(),
            rows,
            selected: None,
            on_row_click: None,
        }
    }

    /// 选中的类型名集合：非空时未选中行压暗。
    #[must_use]
    pub fn selected(mut self, selected: Option<BTreeSet<SharedString>>) -> Self {
        self.selected = selected;
        self
    }

    pub fn set_rows(&mut self, rows: Vec<TypeRow>) {
        self.rows = rows;
    }

    pub fn set_selected(&mut self, selected: Option<BTreeSet<SharedString>>) {
        self.selected = selected;
    }

    #[must_use]
    pub fn on_row_click(
        mut self,
        on_row_click: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_row_click = Some(Rc::new(on_row_click));
        self
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "计数转 f32 占比，UI 规模小整数精度足够"
)]
impl Render for TypeRowChart {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let max = self
            .rows
            .iter()
            .map(|row| row.count)
            .max()
            .unwrap_or(0)
            .max(1);
        let selected = self.selected.clone();
        let on_row_click = self.on_row_click.clone();
        let rows = self.rows.clone();
        let chart_id = self.id.clone();
        v_flex()
            .id(ElementId::from(SharedString::from(format!(
                "{chart_id}-rows"
            ))))
            .test_support()
            .w_full()
            .gap(px(2.))
            .children(rows.into_iter().enumerate().map(|(index, row)| {
                let id = ElementId::from(SharedString::from(format!("{chart_id}-{index}")));
                let label_id =
                    ElementId::from(SharedString::from(format!("{chart_id}-label-{index}")));
                let value_id =
                    ElementId::from(SharedString::from(format!("{chart_id}-value-{index}")));
                let dim = selected
                    .as_ref()
                    .is_some_and(|names| !names.is_empty() && !names.contains(&row.name));
                let share = row.count as f32 / max as f32;
                let tooltip_text = SharedString::from(format!("{} ({})", row.name, row.count));
                let count_text = row.count.to_string();
                let mono = theme.mono_font_family.clone();
                let row_name = row.name.clone();
                let click_proxy = on_row_click.clone();
                h_flex()
                    .id(id)
                    .test_support()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .when(dim, |row| row.opacity(0.35))
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        if let Some(on_row_click) = click_proxy.as_ref() {
                            on_row_click(index, window, cx);
                        }
                    })
                    .child(
                        div()
                            .id(label_id)
                            .test_support()
                            .w(px(TYPE_ROW_LABEL_WIDTH))
                            .flex_shrink_0()
                            .text_size(px(11.5))
                            .text_color(theme.foreground)
                            .text_ellipsis()
                            .tooltip(move |window, cx| {
                                Tooltip::new(tooltip_text.clone()).build(window, cx)
                            })
                            .child(row_name.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(TYPE_ROW_BAR_H))
                            .rounded(px(3.))
                            .bg(theme.muted)
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(share))
                                    .min_w(px(2.))
                                    .rounded(px(3.))
                                    // 填充色不用 theme.secondary（白，白卡上不可见）：
                                    // 条形填充必须是轨道底色可分辨的实色。
                                    .bg(dot_color(hl::HL.0)),
                            ),
                    )
                    .child(
                        div()
                            .id(value_id)
                            .test_support()
                            .min_w(px(TYPE_ROW_VALUE_MIN_W))
                            .flex_shrink_0()
                            .text_right()
                            .font_family(mono)
                            .text_size(px(11.5))
                            .text_color(theme.muted_foreground)
                            .child(count_text),
                    )
            }))
    }
}

impl Render for DonutChart {
    #[expect(
        clippy::cast_precision_loss,
        reason = "计数转 f32 弧值，UI 规模小整数精度足够"
    )]
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let id = ElementId::from(SharedString::from(format!("{}-pie", self.id)));
        let total: u32 = self.slices.iter().map(|s| s.count).sum();
        let selected = self.selected;
        let datums: Vec<(usize, DonutSlice)> = self.slices.iter().cloned().enumerate().collect();
        let pie = PieChart::new(datums)
            .id(ElementId::from(SharedString::from(format!(
                "{}-plot",
                self.id
            ))))
            .inner_radius_ratio(DONUT_INNER_RATIO)
            .outer_radius(DONUT_OUTER_RADIUS)
            .pad_angle(DONUT_PAD_ANGLE)
            .appear(false)
            .value(|d| d.1.count as f32)
            .color(move |d| {
                let (index, slice) = d;
                if selected.is_some() && selected != Some(*index) {
                    slice.color.opacity(0.35)
                } else {
                    slice.color
                }
            })
            .tooltip_name(|d| d.1.label.clone());

        let legend = v_flex()
            .justify_center()
            .gap(px(2.))
            .children((0..self.slices.len()).map(|index| self.legend_row(index, cx)));

        let click_target = self.click_proxy();
        let pie_bounds = Rc::clone(&self.pie_bounds);
        let slices = self.slices.clone();
        let pie_area = div()
            .id(id)
            .test_support()
            .relative()
            .size(px(DONUT_SIZE_PX))
            .flex_shrink_0()
            .child(pie)
            .child(bounds_recorder(&pie_bounds))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .font_family(theme.mono_font_family.clone())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(13.))
                            .text_color(theme.foreground)
                            .child(total.to_string()),
                    ),
            )
            .on_mouse_down(
                MouseButton::Left,
                move |event: &MouseDownEvent, window, cx| {
                    let guard = pie_bounds.borrow();
                    let Some(bounds) = guard.as_ref().copied() else {
                        return;
                    };
                    drop(guard);
                    let dx = (event.position.x - bounds.center().x).as_f32();
                    let dy = (event.position.y - bounds.center().y).as_f32();
                    if let Some(index) = donut_slice_at(&slices, dx, dy) {
                        click_target.emit(index, window, cx);
                    }
                },
            );

        h_flex()
            .items_center()
            .gap(px(10.))
            .child(pie_area)
            .child(legend)
    }
}

struct BarDatum {
    name: SharedString,
    count: u32,
    norm: f32,
    color: Hsla,
}

impl std::fmt::Debug for TypeBarChart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TypeBarChart")
            .field("id", &self.id)
            .field("bars", &self.bars)
            .field("hidden", &self.hidden)
            .finish_non_exhaustive()
    }
}
pub struct TypeBarChart {
    id: SharedString,
    bars: Vec<TypeBar>,
    hidden: usize,
    /// 选中的类型名集合：非空时未选中柱压暗（opacity 0.35，与 DonutChart 同口径）。
    selected: Option<BTreeSet<SharedString>>,
    on_bar_click: Option<OnIndex>,
    chart_bounds: BoundsSlot,
}

impl TypeBarChart {
    pub fn new(id: impl Into<SharedString>, bars: Vec<TypeBar>) -> Self {
        Self {
            id: id.into(),
            bars,
            hidden: 0,
            selected: None,
            on_bar_click: None,
            chart_bounds: bounds_slot(),
        }
    }

    /// 超出窗口未显示的条数：非零时图表下方给「另有 n 类未显示」文案。
    #[must_use]
    pub fn overflow(mut self, hidden: usize) -> Self {
        self.hidden = hidden;
        self
    }

    /// 选中的类型名集合：非空时未选中柱压暗。
    #[must_use]
    pub fn selected(mut self, selected: Option<BTreeSet<SharedString>>) -> Self {
        self.selected = selected;
        self
    }

    #[must_use]
    pub fn on_bar_click(
        mut self,
        on_bar_click: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_bar_click = Some(Rc::new(on_bar_click));
        self
    }

    fn click_proxy(&self) -> Self {
        Self {
            id: self.id.clone(),
            bars: self.bars.clone(),
            hidden: self.hidden,
            selected: self.selected.clone(),
            on_bar_click: self.on_bar_click.clone(),
            chart_bounds: Rc::clone(&self.chart_bounds),
        }
    }
}

impl TypeBarChart {
    fn emit(&self, index: usize, window: &mut Window, cx: &mut App) {
        if let Some(on_bar_click) = self.on_bar_click.as_ref() {
            on_bar_click(index, window, cx);
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "刻度取整转 u32，UI 规模小整数精度足够"
    )]
    fn bar_chart(
        id: &SharedString,
        datums: Vec<BarDatum>,
        selected: Option<BTreeSet<SharedString>>,
        total: u32,
        max: f64,
    ) -> impl IntoElement + use<> {
        BarChart::new(datums)
            .id(ElementId::from(SharedString::from(format!("{id}-plot"))))
            .band(|d| d.name.clone())
            .value(|d| d.norm)
            .fill(move |d, _, _, _| match &selected {
                Some(names) if !names.is_empty() && !names.contains(&d.name) => {
                    d.color.opacity(0.35)
                }
                _ => d.color,
            })
            .label(|d| SharedString::from(d.count.to_string()))
            .label_axis(true)
            .value_axis(true)
            .value_tick_count(3)
            .grid(true)
            .max_band_width(px(28.))
            .value_tick_format(move |value| {
                SharedString::from(format!("{}", (value * max).round() as u32))
            })
            .tooltip_value(move |d, _| {
                let share = if total == 0 {
                    0.0
                } else {
                    f64::from(d.count) / f64::from(total)
                };
                SharedString::from(format!("{} 条 · {:.0}%", d.count, share * 100.0))
            })
            .appear(false)
    }
}

impl Render for TypeBarChart {
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "计数转 f32/f64 比例与刻度取整，UI 规模小整数精度足够"
    )]
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let count = self.bars.len();
        let max = f64::from(
            self.bars
                .iter()
                .map(|bar| bar.count)
                .max()
                .unwrap_or(0)
                .max(1),
        );
        let colors: Vec<Hsla> = graph::palette_indices(count)
            .into_iter()
            .map(type_color)
            .collect();
        let datums: Vec<BarDatum> = self
            .bars
            .iter()
            .zip(colors)
            .map(|(bar, color)| BarDatum {
                name: bar.name.clone(),
                count: bar.count,
                norm: bar.count as f32 / max as f32,
                color,
            })
            .collect();
        let total: u32 = self.bars.iter().map(|bar| bar.count).sum();
        let bar = Self::bar_chart(&self.id.clone(), datums, self.selected.clone(), total, max);

        let click_target = self.click_proxy();
        let chart_bounds = Rc::clone(&self.chart_bounds);
        let bar_count = count;
        let plot = div()
            .id(ElementId::from(SharedString::from(format!(
                "{}-plot-area",
                self.id
            ))))
            .test_support()
            .relative()
            .w_full()
            .h(px(BAR_CHART_HEIGHT_PX))
            .child(bar)
            .child(bounds_recorder(&chart_bounds))
            .on_mouse_down(
                MouseButton::Left,
                move |event: &MouseDownEvent, window, cx| {
                    let guard = chart_bounds.borrow();
                    let Some(bounds) = guard.as_ref().copied() else {
                        return;
                    };
                    drop(guard);
                    let dx = (event.position.x - bounds.origin.x).as_f32();
                    let dy = (event.position.y - bounds.origin.y).as_f32();
                    if let Some(index) = bar_index_at(
                        bounds.size.width.as_f32(),
                        bounds.size.height.as_f32(),
                        bar_count,
                        dx,
                        dy,
                    ) {
                        click_target.emit(index, window, cx);
                    }
                },
            );

        let hidden = self.hidden;
        v_flex()
            .id(ElementId::from(self.id.clone()))
            .test_support()
            .w_full()
            .gap(px(4.))
            .child(plot)
            .when(hidden > 0, |this| {
                this.child(
                    div()
                        .id(ElementId::from(SharedString::from(format!(
                            "{}-overflow",
                            self.id
                        ))))
                        .test_support()
                        .text_size(px(11.5))
                        .text_color(theme.muted_foreground)
                        .child(format!("另有 {hidden} 类未显示，可在下方筛选查看")),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::rgb;

    fn slice(label: &'static str, count: u32) -> DonutSlice {
        DonutSlice {
            label: label.into(),
            count,
            color: rgb(0x25_63_eb).into(),
        }
    }

    #[test]
    fn donut_hit_maps_angles_clockwise_from_twelve_oclock() {
        let slices = vec![slice("a", 3), slice("b", 1)];
        // 12 点钟方向贴右侧：第一段（0..270°）。
        assert_eq!(donut_slice_at(&slices, 10.0, -26.0), Some(0));
        // 顺时针 291°：第二段（270..360°）。
        assert_eq!(donut_slice_at(&slices, -26.0, -10.0), Some(1));
    }

    #[test]
    fn donut_hit_rejects_hole_and_outside_and_keeps_zero_index() {
        let slices = vec![slice("a", 3), slice("zero", 0), slice("b", 1)];
        assert_eq!(donut_slice_at(&slices, 3.0, 3.0), None);
        assert_eq!(donut_slice_at(&slices, 0.0, 40.0), None);
        // 0 值段不占角，紧随其后的是 b 段：角 111°（a 占 0..270°）→ b 占 270..360°。
        assert_eq!(donut_slice_at(&slices, -26.0, -10.0), Some(2));
    }

    #[test]
    fn bar_hit_maps_bands_after_value_axis_gutter() {
        // gutter 32，10 带均分 (100-32)=68 → step 6.8；带中心在 gutter + (i+0.5)*step。
        assert_eq!(
            bar_index_at(100.0, 90.0, 10, 32.0 + 6.8 * 0.5, 40.0),
            Some(0)
        );
        assert_eq!(
            bar_index_at(100.0, 90.0, 10, 32.0 + 6.8 * 2.5, 40.0),
            Some(2)
        );
    }

    #[test]
    fn bar_hit_rejects_gutter_axis_row_and_out_of_range() {
        assert_eq!(bar_index_at(100.0, 90.0, 10, 20.0, 40.0), None);
        assert_eq!(bar_index_at(100.0, 90.0, 10, 50.0, 80.0), None);
        assert_eq!(bar_index_at(100.0, 90.0, 0, 50.0, 40.0), None);
    }

    #[test]
    fn type_bar_window_splits_by_width() {
        let bars: Vec<TypeBar> = (0..25)
            .map(|i| TypeBar {
                name: SharedString::from(format!("类型{i:02}")),
                count: 1,
            })
            .collect();
        let (shown, hidden) = type_bar_window(560.0, &bars);
        assert_eq!(shown.len(), 10);
        assert_eq!(hidden, 15);
        assert_eq!(type_bar_window(3000.0, &bars).1, 5);
    }
}
