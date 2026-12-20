use gpui_kit::component::Sizable as _;
use gpui_kit::component::alert::Alert;
use gpui_kit::{
    ElementId, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, TestSupportExt as _, div,
};

#[must_use]
pub fn warning_alert(
    id: impl Into<ElementId>,
    message: impl Into<SharedString>,
) -> impl IntoElement {
    let (id, message) = (id.into(), message.into());
    div()
        .id(id.clone())
        .aria_label(message.clone())
        .test_support()
        .child(Alert::warning(id, message).small())
}

#[must_use]
pub fn danger_alert(
    id: impl Into<ElementId>,
    message: impl Into<SharedString>,
) -> impl IntoElement {
    let (id, message) = (id.into(), message.into());
    div()
        .id(id.clone())
        .aria_label(message.clone())
        .test_support()
        .child(Alert::error(id, message).small())
}
