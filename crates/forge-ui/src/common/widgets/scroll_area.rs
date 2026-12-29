use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, InteractiveElement as _, IntoElement, ParentElement as _, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div,
};

/// 滚动条与滚动容器为兄弟且后绘制：不随内容滚走、叠在条目之上；`configure` 补容器样式与子元素。
#[must_use]
pub fn vertical_scroll_area(
    scroll_handle: &ScrollHandle,
    scroll_id: SharedString,
    configure: impl FnOnce(gpui_kit::Stateful<gpui_kit::Div>) -> gpui_kit::Stateful<gpui_kit::Div>,
) -> AnyElement {
    let bar_id = SharedString::from(format!("{}-scrollbar", &*scroll_id));
    let scroller = configure(
        div()
            .id(scroll_id)
            .size_full()
            .overflow_y_scroll() // ast-grep-ignore: forge-ui-no-overflow-scroll-y
            .track_scroll(scroll_handle),
    )
    .test_support();
    v_flex()
        .relative()
        .size_full()
        .child(scroller)
        .child(Scrollbar::vertical(scroll_handle).id(bar_id))
        .into_any_element()
}
