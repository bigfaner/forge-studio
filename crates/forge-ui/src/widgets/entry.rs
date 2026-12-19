use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::tag::{PillVariant, pill};

pub struct EntryCard<'a> {
    pub index: usize,
    pub active: bool,
    pub name: &'a str,
    pub description: &'a str,
    pub builtin: bool,
    pub badges: AnyElement,
    pub toggle: Option<AnyElement>,
}

impl std::fmt::Debug for EntryCard<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EntryCard")
            .field("index", &self.index)
            .field("active", &self.active)
            .field("name", &self.name)
            .field("description", &self.description)
            .field("builtin", &self.builtin)
            .finish_non_exhaustive()
    }
}

#[must_use]
pub fn entry_card(
    cx: &App,
    card: EntryCard<'_>,
    on_select: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let border = theme.border;
    let active_bg = theme.secondary_active;
    let hover_bg = theme.secondary_hover;
    let index = card.index;
    let active = card.active;
    let builtin = card.builtin;
    let name = card.name.to_string();
    let description = card.description.to_string();
    let badges = card.badges;
    let toggle = card.toggle;
    v_flex()
        .id(SharedString::from(format!("entry-card-{index}")))
        .flex_shrink_0()
        .px(px(12.))
        .py(px(10.))
        .border_b_1()
        .border_color(border)
        .when(active, |card| card.bg(active_bg))
        .when(!active, |card| card.hover(|card| card.bg(hover_bg)))
        .on_click(on_select)
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .font_family(mono.clone())
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_size(px(13.))
                        .text_ellipsis()
                        .child(name),
                )
                .children(toggle),
        )
        .when(!description.is_empty(), |card| {
            card.child(
                div()
                    .text_size(px(12.))
                    .text_color(muted)
                    .text_ellipsis()
                    .child(description),
            )
        })
        .child(
            h_flex()
                .gap_1()
                .mt_1()
                .when(builtin, |row| {
                    row.child(pill(cx, PillVariant::Default, "内置"))
                })
                .child(badges),
        )
}
