use gpui_kit::component::Sizable as _;
use gpui_kit::component::alert::Alert;
use gpui_kit::{ElementId, IntoElement, SharedString};

#[must_use]
pub fn warning_alert(
    id: impl Into<ElementId>,
    message: impl Into<SharedString>,
) -> impl IntoElement {
    Alert::warning(id, message.into()).small()
}

#[must_use]
pub fn danger_alert(
    id: impl Into<ElementId>,
    message: impl Into<SharedString>,
) -> impl IntoElement {
    Alert::error(id, message.into()).small()
}
