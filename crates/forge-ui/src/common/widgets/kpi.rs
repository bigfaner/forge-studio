//! L3 KPI 五格条（components.md §4）：原型 `.kpi-strip` / `.kpi` 落点——等分网格、
//! 健康态染色、筛选态浅灰下划线与去向 tooltip；gpui-kit 无同语义组件（核销），自研归位。

use std::rc::Rc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, Window, div, px,
};

use crate::theme::{border_strong, kpi_hover_surface, soft_amber, soft_green, soft_red};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KpiTone {
    Green,
    Amber,
    Red,
}

#[must_use]
pub fn kpi_tone_color(tone: KpiTone) -> Hsla {
    match tone {
        KpiTone::Green => soft_green().text,
        KpiTone::Amber => soft_amber().text,
        KpiTone::Red => soft_red().text,
    }
}

/// 单格点击：页面实体把点击落到滚动 / 导航 / 筛选，组件不持有页面类型。
pub type KpiClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct KpiCell {
    pub id: &'static str,
    pub label: &'static str,
    pub value: SharedString,
    pub tone: KpiTone,
    /// 筛选态：边 `--bd-2` + 数字下浅灰下划线，不加黑边。
    pub active: bool,
    pub tooltip: &'static str,
    pub on_click: Option<KpiClick>,
}

impl std::fmt::Debug for KpiCell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KpiCell")
            .field("id", &self.id)
            .field("label", &self.label)
            .field("value", &self.value)
            .field("tone", &self.tone)
            .field("active", &self.active)
            .finish_non_exhaustive()
    }
}

fn is_zero_kpi_value(value: &str) -> bool {
    value.trim().strip_prefix('0').is_some_and(|rest| {
        let rest = rest.trim_start();
        rest.is_empty() || rest.starts_with('/')
    })
}

#[must_use]
fn kpi_cell(cx: &App, cell: &KpiCell) -> AnyElement {
    let theme = cx.theme();
    let border = theme.border;
    let border_strong = border_strong();
    let hover_bg = kpi_hover_surface();
    let surface = theme.popover;
    let muted = theme.muted_foreground;
    let mono = theme.mono_font_family.clone();
    let value_color = if is_zero_kpi_value(cell.value.as_ref()) {
        muted
    } else {
        kpi_tone_color(cell.tone)
    };
    let radius = theme.radius;
    let label = cell.label.to_string();
    let value = cell.value.clone();
    let active = cell.active;
    let tooltip = cell.tooltip;

    let mut kpi = div()
        .id(ElementId::from(cell.id))
        .test_support()
        .flex_1()
        .min_w_0()
        .flex_col()
        .gap_2()
        .py(px(8.))
        .px(px(11.))
        .bg(surface)
        .border_1()
        .border_color(border)
        .rounded(radius)
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg).border_color(border_strong))
        .child(div().text_size(px(11.)).text_color(muted).child(label))
        .child(
            div()
                .id(ElementId::from(SharedString::from(format!(
                    "{}-value",
                    cell.id
                ))))
                .test_support()
                .flex_col()
                .items_start()
                .child(
                    div()
                        .font_family(mono)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(15.5))
                        .text_color(value_color)
                        .child(value),
                )
                .when(active, |value_block| {
                    value_block.child(
                        div()
                            .id(ElementId::from(SharedString::from(format!(
                                "{}-underline",
                                cell.id
                            ))))
                            .test_support()
                            .mt(px(4.))
                            .h(px(1.))
                            .w_full()
                            .bg(border_strong),
                    )
                }),
        );
    if let Some(on_click) = cell.on_click.clone() {
        kpi = kpi.on_click(move |event, window, cx| on_click(event, window, cx));
    }
    kpi = kpi.tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx));
    kpi.into_any_element()
}

/// KPI 条：`columns` 等分网格（宽屏 5、窄屏 3），间距 8。
#[must_use]
pub fn kpi_strip(cx: &App, cells: &[KpiCell], columns: usize) -> AnyElement {
    let strip = div()
        .id("kpi-strip")
        .test_support()
        .w_full()
        .flex_col()
        .gap_2()
        .children(cells.chunks(columns.max(1)).map(|row| {
            div()
                .flex()
                .gap_2()
                .w_full()
                .children(row.iter().map(|cell| kpi_cell(cx, cell)))
        }));
    strip.into_any_element()
}

/// 读面未就绪占位：五格骨架（gpui-kit `Skeleton` 复用）。
#[must_use]
pub fn kpi_strip_skeleton(columns: usize) -> AnyElement {
    div()
        .id("kpi-strip")
        .test_support()
        .w_full()
        .flex_col()
        .gap_2()
        .children(
            std::iter::successors(Some(5usize), |left| left.checked_sub(columns.max(1)))
                .take_while(|left| *left > 0)
                .map(|left| left.min(columns.max(1)))
                .map(|row_cells| {
                    div()
                        .flex()
                        .gap_2()
                        .w_full()
                        .children((0..row_cells).map(|_| {
                            div()
                                .flex_1()
                                .child(Skeleton::new().h(px(46.)).rounded(px(7.)))
                        }))
                }),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::is_zero_kpi_value;

    #[test]
    fn detects_zero_kpi_values() {
        assert!(is_zero_kpi_value("0"));
        assert!(is_zero_kpi_value("0/0"));
        assert!(is_zero_kpi_value("0/4"));
        assert!(is_zero_kpi_value("0/0 (0%)"));
        assert!(!is_zero_kpi_value("1"));
        assert!(!is_zero_kpi_value("1/4"));
        assert!(!is_zero_kpi_value("10"));
    }
}
