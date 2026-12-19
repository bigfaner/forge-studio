use gpui_kit::component::empty::{Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyTitle};
use gpui_kit::{
    AnyElement, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    TestSupportExt as _, div,
};

#[must_use]
pub fn empty_state(
    title: impl Into<SharedString>,
    description: Option<impl Into<SharedString>>,
    action: Option<AnyElement>,
) -> AnyElement {
    let mut header = EmptyHeader::new().title(EmptyTitle::new().child(title.into()));
    if let Some(description) = description {
        header = header.description(EmptyDescription::new().child(description.into()));
    }
    let mut empty = Empty::new().header(header);
    if let Some(action) = action {
        empty = empty.content(EmptyContent::new().child(action));
    }
    div()
        .id("empty-state")
        .test_support()
        .child(empty)
        .into_any_element()
}
