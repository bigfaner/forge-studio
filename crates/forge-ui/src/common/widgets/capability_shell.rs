use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ClickEvent, InteractiveElement as _, IntoElement, ParentElement as _,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    Window, div, px,
};

use super::detail::entry_toggle;
use super::entry::{EntryCard, entry_card};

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
    entry_card(
        cx,
        EntryCard {
            index: item.index,
            active: item.active,
            name: item.name,
            description: item.description,
            builtin: item.builtin,
            badges: div().into_any_element(),
            toggle,
        },
        on_select,
    )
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
    search: AnyElement,
    on_import: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_new: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let disabled = spec.busy || spec.editing;
    h_flex()
        .gap_2()
        .child(search)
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
    header: impl IntoElement,
    banner: Option<AnyElement>,
    left: AnyElement,
    detail: AnyElement,
    overlay: Option<AnyElement>,
) -> AnyElement {
    let background = cx.theme().background;
    v_flex()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .bg(background)
        .child(header)
        .children(banner)
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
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
                )
                .children(overlay),
        )
        .into_any_element()
}
