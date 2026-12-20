use gpui_kit::component::empty::{Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyTitle};
use gpui_kit::{
    AnyElement, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, TestSupportExt as _, div,
};

#[must_use]
pub fn empty_state(
    title: impl Into<SharedString>,
    description: Option<impl Into<SharedString>>,
    action: Option<AnyElement>,
) -> AnyElement {
    let title = title.into();
    let description = description.map(Into::into);
    let label = description.as_ref().map_or_else(
        || title.clone(),
        |description| format!("{title}：{description}").into(),
    );
    let mut header = EmptyHeader::new().title(EmptyTitle::new().child(title));
    if let Some(description) = description {
        header = header.description(EmptyDescription::new().child(description));
    }
    let mut empty = Empty::new().header(header);
    if let Some(action) = action {
        empty = empty.content(EmptyContent::new().child(action));
    }
    div()
        .id("empty-state")
        .aria_label(label)
        .test_support()
        .child(empty)
        .into_any_element()
}
