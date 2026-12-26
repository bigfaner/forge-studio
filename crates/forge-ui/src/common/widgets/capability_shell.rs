use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ClickEvent, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    Window, div, px,
};

use super::detail::entry_toggle;
use super::entry::{EntryCard, entry_card};
use super::tag::{PillVariant, pill};

pub struct CapabilityEntryItem<'a> {
    pub index: usize,
    pub active: bool,
    pub name: &'a str,
    pub description: &'a str,
    pub builtin: bool,
    pub enabled: bool,
    pub toggle_id: SharedString,
}

impl std::fmt::Debug for CapabilityEntryItem<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CapabilityEntryItem")
            .field("index", &self.index)
            .field("active", &self.active)
            .field("name", &self.name)
            .field("builtin", &self.builtin)
            .field("enabled", &self.enabled)
            .finish_non_exhaustive()
    }
}

#[must_use]
pub fn capability_entry_card(
    cx: &App,
    item: CapabilityEntryItem<'_>,
    on_select: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_toggle: Option<impl Fn(&bool, &mut Window, &mut App) + 'static>,
) -> AnyElement {
    let toggle = (!item.builtin)
        .then(|| on_toggle.map(|action| entry_toggle(item.toggle_id, item.enabled, action)))
        .flatten();
    let badges = if item.builtin {
        div().into_any_element()
    } else {
        pill(cx, PillVariant::Default, "自定义").into_any_element()
    };
    entry_card(
        cx,
        EntryCard {
            index: item.index,
            active: item.active,
            name: item.name,
            description: item.description,
            builtin: item.builtin,
            badges,
            toggle,
        },
        on_select,
    )
}

#[must_use]
pub fn capability_left_pane(
    cx: &App,
    search_id: &'static str,
    search_state: &Entity<InputState>,
    body: AnyElement,
) -> AnyElement {
    let border = cx.theme().border;
    v_flex()
        .size_full()
        .min_h_0()
        .min_w_0()
        .child(
            div()
                .flex_shrink_0()
                .w_full()
                .p_2()
                .border_b_1()
                .border_color(border)
                .child(Input::new(search_state).id(search_id).small().w_full()),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(body),
        )
        .into_any_element()
}

#[must_use]
pub fn capability_list_container(
    id: &'static str,
    scroll_handle: &ScrollHandle,
    cards: Vec<AnyElement>,
) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .size_full()
        .overflow_y_scroll() // ast-grep-ignore: forge-ui-no-overflow-scroll-y
        .track_scroll(scroll_handle)
        .vertical_scrollbar(scroll_handle)
        .py(px(6.))
        .children(cards)
        .into_any_element()
}

#[derive(Clone, Copy, Debug)]
pub struct CapabilityHeaderActionsSpec {
    pub import_id: &'static str,
    pub new_id: &'static str,
    pub new_label: &'static str,
    pub busy: bool,
    pub editing: bool,
}

#[must_use]
pub fn capability_header_actions(
    spec: CapabilityHeaderActionsSpec,
    on_import: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_new: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let disabled = spec.busy || spec.editing;
    h_flex()
        .items_center()
        .gap_2()
        .child(
            Button::new(spec.import_id)
                .small()
                .label("导入")
                .disabled(disabled)
                .on_click(on_import),
        )
        .child(
            Button::new(spec.new_id)
                .small()
                .primary()
                .label(spec.new_label)
                .disabled(disabled)
                .on_click(on_new),
        )
        .into_any_element()
}

#[must_use]
pub fn capability_split_shell(
    cx: &App,
    split_id: &'static str,
    banner: Option<AnyElement>,
    left: AnyElement,
    detail: AnyElement,
) -> AnyElement {
    let background = cx.theme().background;
    v_flex()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .bg(background)
        .children(banner)
        .child(
            div().relative().flex_1().min_h_0().child(
                h_resizable(split_id)
                    .child(
                        resizable_panel()
                            .size(px(340.))
                            .size_range(px(240.)..px(520.))
                            .flex_none()
                            .self_stretch()
                            .child(left),
                    )
                    .child(resizable_panel().self_stretch().child(detail)),
            ),
        )
        .into_any_element()
}
