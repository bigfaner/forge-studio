use super::section::segmented;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, Font, FontWeight, InteractiveElement as _, IntoElement, ParentElement,
    SharedString, Styled as _, TestSupportExt as _, Window, WindowTextSystem, div, px,
};

use super::text::text_width;

#[must_use]
pub fn view_toolbar(
    cx: &App,
    id: &'static str,
    options: &'static [&'static str],
    selected: usize,
    on_segment: impl Fn(&usize, &mut Window, &mut App) + 'static,
    leading: Option<AnyElement>,
    trailing: Option<AnyElement>,
) -> AnyElement {
    let border = cx.theme().border;
    let mut segments = h_flex()
        .gap_2()
        .child(segmented(id, options, selected, on_segment).into_any_element());
    if let Some(leading) = leading {
        segments = segments.child(leading);
    }
    h_flex()
        .flex_shrink_0()
        .px(px(16.))
        .py(px(8.))
        .gap_2()
        .justify_between()
        .border_b_1()
        .border_color(border)
        .id(SharedString::from(format!("{id}-toolbar")))
        .test_support()
        .child(segments.flex_shrink_0())
        .when_some(trailing, ParentElement::child)
        .into_any_element()
}

#[must_use]
pub fn page_header(cx: &App, title: &str, count: &str, trailing: AnyElement) -> impl IntoElement {
    page_header_with_leading(cx, title, count, None, trailing)
}

#[must_use]
pub fn page_header_with_leading(
    cx: &App,
    title: &str,
    count: &str,
    leading_extra: Option<AnyElement>,
    trailing: AnyElement,
) -> impl IntoElement {
    let theme = cx.theme();
    let title = title.to_string();
    let count = count.to_string();
    let muted = theme.muted_foreground;
    let border = theme.border;
    let title_bar = theme.title_bar;
    h_flex()
        .id("page-header-bar")
        .test_support()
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
                .id("page-header")
                .test_support()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id("page-header-title")
                        .test_support()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .when(!count.is_empty(), |row| {
                    row.child(div().text_size(px(12.)).text_color(muted).child(count))
                })
                .children(leading_extra),
        )
        .child(trailing)
}

#[must_use]
pub fn search_input(state: &Entity<InputState>, width: f32, id: &'static str) -> impl IntoElement {
    Input::new(state).id(id).w(px(width))
}

pub type AgentSelectState = SelectState<Vec<&'static str>>;

#[must_use]
pub fn agent_select(
    cx: &App,
    state: &Entity<AgentSelectState>,
    id: &'static str,
    agent_names: &[&'static str],
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let font = Font {
        family: theme.font_family.clone(),
        ..Font::default()
    };
    let text_system = WindowTextSystem::new(std::sync::Arc::clone(cx.text_system()));
    let longest = agent_names
        .iter()
        .map(|name| text_width(name, &font, px(13.), &text_system).as_f32())
        .fold(0.0_f32, f32::max);
    let width = px(longest + 56.);
    div()
        .w(width)
        .child(Select::new(state).id(id).small().w_full().menu_width(width))
        .into_any_element()
}
