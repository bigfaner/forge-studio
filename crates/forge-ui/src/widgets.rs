use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px,
};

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

#[derive(Clone, Copy, Debug)]
pub struct InstallBadge {
    pub agent: &'static str,
    pub installed: bool,
}

#[must_use]
pub fn install_badges(badges: &[InstallBadge]) -> impl IntoElement {
    h_flex().gap_1().children(badges.iter().map(|badge| {
        let tag = if badge.installed {
            Tag::success()
        } else {
            Tag::secondary()
        };
        tag.small().child(badge.agent)
    }))
}

#[derive(Clone, Copy, Debug)]
pub struct EntryCard<'a> {
    pub index: usize,
    pub active: bool,
    pub name: &'a str,
    pub description: &'a str,
    pub builtin: bool,
    pub badges: &'a [InstallBadge],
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
    let badges = card.badges.to_vec();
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
            div()
                .font_family(mono.clone())
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(13.))
                .child(name),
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
                    row.child(Tag::secondary().small().child("内置"))
                })
                .child(install_badges(&badges)),
        )
}

#[must_use]
pub fn mono_text_block(cx: &App, text: &str) -> impl IntoElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let popover = theme.popover;
    let text = text.to_string();
    div()
        .flex_1()
        .min_h_0()
        .px(px(14.))
        .py(px(12.))
        .bg(popover)
        .font_family(mono)
        .text_size(px(12.5))
        .text_color(theme.foreground)
        .child(text)
}

#[derive(Clone, Copy, Debug)]
pub struct FileNode {
    pub name: &'static str,
    pub depth: usize,
}

#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "树节点缩进深度为个位数，转 f32 无精度风险"
)]
pub fn file_list(
    cx: &App,
    title: &str,
    entries: &[FileNode],
    active: Option<&str>,
    on_select: impl Fn(&ClickEvent, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let active_bg = theme.secondary_active;
    let hover_bg = theme.secondary_hover;
    let title = title.to_string();
    let active = active.map(str::to_string);
    v_flex()
        .flex_shrink_0()
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(muted)
                .child(title),
        )
        .children(entries.iter().map(|node| {
            let node_id = SharedString::from(format!("file-{}-{}", node.depth, node.name));
            let is_active = active.as_deref() == Some(node.name);
            div()
                .id(node_id)
                .h(px(26.))
                .flex_shrink_0()
                .pl(px(node.depth as f32 * 14. + 6.))
                .pr(px(6.))
                .flex()
                .items_center()
                .font_family(mono.clone())
                .text_size(px(12.))
                .when(is_active, |row| row.bg(active_bg))
                .when(!is_active, |row| row.hover(|row| row.bg(hover_bg)))
                .on_click(on_select.clone())
                .child(node.name)
        }))
}
