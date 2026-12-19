use gpui_kit::component::Sizable as _;
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::{ElementId, IntoElement};

#[must_use]
pub fn copy_button(id: impl Into<ElementId>, text: String) -> impl IntoElement {
    Clipboard::new(id)
        .value(text)
        .small()
        .tooltip("复制")
        .accessibility_label("复制")
}
