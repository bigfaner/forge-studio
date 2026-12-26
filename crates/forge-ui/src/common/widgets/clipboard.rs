use gpui_kit::component::Sizable as _;
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::{ElementId, IntoElement, SharedString};

#[must_use]
pub fn copy_button(id: impl Into<ElementId>, text: String) -> impl IntoElement {
    copy_button_with_tooltip(id, text, "复制")
}

#[must_use]
pub(super) fn copy_button_with_tooltip(
    id: impl Into<ElementId>,
    text: String,
    tooltip: impl Into<SharedString>,
) -> impl IntoElement {
    let tooltip = tooltip.into();
    Clipboard::new(id)
        .value(text)
        .small()
        .tooltip(tooltip.clone())
        .accessibility_label(tooltip)
}
