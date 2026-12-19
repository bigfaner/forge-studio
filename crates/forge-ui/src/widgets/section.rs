use crate::soft_amber;
use gpui_kit::InteractiveElement as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, FontWeight, IntoElement, ParentElement as _, Styled as _, Window,
    div, px,
};

use super::clipboard::copy_button;

#[must_use]
pub fn section_block(
    cx: &App,
    title: &str,
    tools: AnyElement,
    body: impl IntoElement,
) -> AnyElement {
    let theme = cx.theme();
    v_flex()
        .flex_shrink_0()
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius)
        .overflow_hidden()
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .px(px(14.))
                .py(px(8.))
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.to_string()),
                )
                .child(tools),
        )
        .child(body)
        .into_any_element()
}

#[must_use]
pub fn segmented(
    id: &'static str,
    options: &[&'static str],
    selected: usize,
    on_click: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    TabBar::new(id)
        .segmented()
        .small()
        .children(
            options
                .iter()
                .enumerate()
                .map(|(index, label)| Tab::new().label(*label).selected(index == selected)),
        )
        .on_click(on_click)
}

#[must_use]
pub fn kv_row(cx: &App, key: &str, value: impl IntoElement) -> AnyElement {
    let theme = cx.theme();
    h_flex()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .w(px(84.))
                .flex_shrink_0()
                .self_stretch()
                .px(px(10.))
                .py(px(6.))
                .text_size(px(12.))
                .text_color(theme.muted_foreground)
                .child(key.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px(px(10.))
                .py(px(6.))
                .text_size(px(12.5))
                .child(value),
        )
        .into_any_element()
}

#[must_use]
pub fn command_row(
    cx: &App,
    label: &str,
    id: impl Into<ElementId>,
    command: &str,
    amber: bool,
) -> AnyElement {
    let id = id.into();
    let theme = cx.theme();
    let amber_text = soft_amber().text;
    h_flex()
        .items_center()
        .gap_2()
        .px(px(14.))
        .py(px(8.))
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(11.5))
                .text_color(theme.muted_foreground)
                .child(label.to_string()),
        )
        .child(
            div()
                .id(id.clone())
                .flex_1()
                .min_w_0()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(12.))
                .when(amber, |row| row.text_color(amber_text))
                .child(command.to_string()),
        )
        .child(copy_button(id, command.to_string()))
        .into_any_element()
}
