use gpui_kit::component::Sizable as _;
use gpui_kit::component::alert::Alert;
use gpui_kit::{
    ElementId, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div,
};

use crate::theme::{soft_amber, soft_red};

#[must_use]
pub fn warning_alert(
    id: impl Into<ElementId>,
    message: impl Into<SharedString>,
) -> impl IntoElement {
    let (id, message) = (id.into(), message.into());
    let palette = soft_amber();
    div()
        .id(id.clone())
        .aria_label(message.clone())
        .test_support()
        .child(
            Alert::warning(id, message)
                .small()
                .bg(palette.bg)
                .border_color(palette.border)
                .text_color(palette.text),
        )
}

#[must_use]
pub fn danger_alert(
    id: impl Into<ElementId>,
    message: impl Into<SharedString>,
) -> impl IntoElement {
    let (id, message) = (id.into(), message.into());
    let palette = soft_red();
    div()
        .id(id.clone())
        .aria_label(message.clone())
        .test_support()
        .child(
            Alert::error(id, message)
                .small()
                .bg(palette.bg)
                .border_color(palette.border)
                .text_color(palette.text),
        )
}
