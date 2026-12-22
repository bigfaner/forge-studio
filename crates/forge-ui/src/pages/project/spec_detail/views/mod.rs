use super::*;

pub(super) mod aclink;
pub(super) mod dag;
pub(super) mod swimlane;

/// 四视图容器（2.3–2.5 填充）：空态占位 + 视图专属查询 id。
pub(super) fn view_body(cx: &App, view: SpecView) -> AnyElement {
    let id = SharedString::from(match view {
        SpecView::AcLink => "sd-view-aclink",
        SpecView::Evidence => "sd-view-evidence",
        SpecView::Dag => "sd-view-dag",
        SpecView::Swimlane => "sd-view-swimlane",
    });
    div()
        .id(id)
        .test_support()
        .w_full()
        .flex_col()
        .items_center()
        .py(px(14.))
        .child(
            div()
                .text_size(px(13.))
                .text_color(cx.theme().muted_foreground)
                .child("暂无内容"),
        )
        .into_any_element()
}
