use gpui_kit::SharedString;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, FontWeight, IntoElement, ParentElement as _, Styled as _, Window,
    div, px,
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
) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let border = theme.border;
    let builtin = card.builtin;
    let name = card.name.to_string();
    let description = card.description.to_string();
    let badges = card.badges;
    let has_toggle = card.toggle.is_some();
    let toggle = std::cell::RefCell::new(card.toggle);
    let index = card.index;
    let active = card.active;
    // ListItem 选中底色被主题层钳到低透明度，且组件内部在实例样式合并之后重设背景，
    // 同链 .bg 覆盖不到；改为外层垫同色实底，半透明叠加同色后仍为本色。
    let list_active = theme.list_active.alpha(1.0);
    let body = v_flex()
        .min_w_0()
        .child(
            h_flex().items_center().gap_2().child(
                div()
                    .min_w_0()
                    .font_family(mono.clone())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(13.))
                    .text_ellipsis()
                    .child(name),
            ),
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
        );
    div()
        .when(active, |row| row.bg(list_active))
        .child(list_item(
            index, active, border, on_select, body, has_toggle, toggle,
        ))
        .into_any_element()
}

fn list_item(
    index: usize,
    active: bool,
    border: gpui_kit::Hsla,
    on_select: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    body: impl IntoElement,
    has_toggle: bool,
    toggle: std::cell::RefCell<Option<AnyElement>>,
) -> ListItem {
    ListItem::new(SharedString::from(format!("entry-card-{index}")))
        .selected(active)
        .px(px(12.))
        .py(px(10.))
        .border_b_1()
        .border_color(border)
        .on_click(on_select)
        .child(body)
        .when(has_toggle, |item| {
            item.suffix(move |_, _| {
                toggle
                    .borrow_mut()
                    .take()
                    .unwrap_or_else(|| div().into_any_element())
            })
        })
}
