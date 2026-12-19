use crate::catalog;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, Font, FontWeight, IntoElement, ParentElement as _, Styled as _,
    WindowTextSystem, div, px,
};

use super::text::text_width;

#[must_use]
pub fn page_header(cx: &App, title: &str, count: &str, trailing: AnyElement) -> impl IntoElement {
    let theme = cx.theme();
    let title = title.to_string();
    let count = count.to_string();
    let muted = theme.muted_foreground;
    let border = theme.border;
    let title_bar = theme.title_bar;
    h_flex()
        .h(px(38.))
        .flex_shrink_0()
        .px(px(16.))
        .items_center()
        .justify_between()
        .bg(title_bar)
        .border_b_1()
        .border_color(border)
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .when(!count.is_empty(), |row| {
                    row.child(div().text_size(px(12.)).text_color(muted).child(count))
                }),
        )
        .child(trailing)
}

#[must_use]
pub fn search_input(state: &Entity<InputState>, width: f32) -> impl IntoElement {
    Input::new(state).w(px(width))
}

pub type AgentSelectState = SelectState<Vec<&'static str>>;

#[must_use]
pub fn agent_select(
    cx: &App,
    state: &Entity<AgentSelectState>,
    id: &'static str,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let font = Font {
        family: theme.font_family.clone(),
        ..Font::default()
    };
    let text_system = WindowTextSystem::new(std::sync::Arc::clone(cx.text_system()));
    let longest = catalog::agent_display_names()
        .iter()
        .map(|name| text_width(name, &font, px(13.), &text_system).as_f32())
        .fold(0.0_f32, f32::max);
    let width = px(longest + 56.);
    div()
        .w(width)
        .child(Select::new(state).id(id).small().w_full().menu_width(width))
        .into_any_element()
}
