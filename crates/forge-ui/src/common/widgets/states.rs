//! 三态共用件（ui-shape §0.5）：装载骨架、读失败错误条、空态「现状句 + 可点下一步」。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::h_flex;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::v_flex;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, px,
};

use crate::theme::{DOT_RED, dot_color};

/// typed 错误码 → 人话原因短语；未知码归「内部错误」，错误码串不直接上屏。
#[must_use]
pub fn failure_reason(code: &str) -> &'static str {
    match code {
        "ERR_STUDIO_READ_INTERNAL" => "数据读取出错",
        "ERR_STUDIO_READ_INPUT_INVALID"
        | "ERR_STUDIO_READ_INVALID_ENUM"
        | "ERR_STUDIO_READ_UNKNOWN_FIELD" => "读取参数无效",
        "ERR_STUDIO_SERVICE_UNAVAILABLE" => "内核服务未就绪",
        _ => "内部错误",
    }
}

/// 错误条：红点 + `读取失败：{原因短语}——` + 重试按钮（调用方装配重载缝）。
#[must_use]
pub fn failure_bar(cx: &App, id: &str, code: &str, retry: AnyElement) -> AnyElement {
    let reason = failure_reason(code);
    h_flex()
        .id(SharedString::from(id.to_owned()))
        .test_support()
        .aria_label(format!("读取失败：{reason}——重试"))
        .w_full()
        .items_center()
        .gap(px(10.))
        .px(px(14.))
        .py(px(9.))
        .child(
            div()
                .w(px(7.))
                .h(px(7.))
                .rounded_full()
                .bg(dot_color(DOT_RED)),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(cx.theme().muted_foreground)
                .child(format!("读取失败：{reason}")),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(cx.theme().muted_foreground)
                .child("——"),
        )
        .child(retry)
        .into_any_element()
}

/// 空态行：现状句 + 可选「——[{下一步}]」；无下一步只写现状句。
#[must_use]
pub fn empty_next(
    cx: &App,
    id: &str,
    sentence: impl Into<SharedString>,
    action: Option<AnyElement>,
) -> AnyElement {
    let sentence = sentence.into();
    let mut row = h_flex()
        .id(SharedString::from(id.to_owned()))
        .test_support()
        .aria_label(sentence.clone())
        .w_full()
        .items_center()
        .gap(px(8.))
        .py(px(9.))
        .px(px(14.))
        .child(
            div()
                .text_size(px(12.))
                .text_color(cx.theme().muted_foreground)
                .child(sentence),
        );
    if let Some(action) = action {
        row = row
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child("——"),
            )
            .child(action);
    }
    row.into_any_element()
}

#[must_use]
pub fn next_step_button(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Button {
    Button::new(id.into()).xsmall().outline().label(label)
}

#[must_use]
pub fn loading_skeleton(id: &str, rows: usize) -> AnyElement {
    let widths = [0.92_f32, 0.78, 0.85, 0.64, 0.72];
    v_flex()
        .id(SharedString::from(id.to_owned()))
        .test_support()
        .w_full()
        .gap(px(8.))
        .px(px(14.))
        .py(px(9.))
        .children((0..rows).map(|row| {
            let width = px(200. + 260. * widths[row % widths.len()]);
            Skeleton::new().h(px(14.)).rounded(px(5.)).w(width)
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::failure_reason;

    #[test]
    fn failure_reason_maps_service_unavailable() {
        assert_ne!(failure_reason("ERR_STUDIO_SERVICE_UNAVAILABLE"), "内部错误");
        assert_eq!(
            failure_reason("ERR_STUDIO_SERVICE_UNAVAILABLE"),
            "内核服务未就绪"
        );
    }
}
