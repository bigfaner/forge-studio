use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::{ClipboardItem, ElementId, IntoElement};

#[must_use]
pub fn copy_button(id: impl Into<ElementId>, text: String) -> impl IntoElement {
    Button::new(id)
        .small()
        .label("复制")
        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
}
