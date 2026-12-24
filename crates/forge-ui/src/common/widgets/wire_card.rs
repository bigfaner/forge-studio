//! 连线任务卡共用行装配（ui-shape §0.2）：AC 连线画布、DAG 与泳道的任务卡
//! 同源——首行 local_id（等宽）+ 标题，次行可读信息 + 状态胶囊，一处成图。

use gpui_kit::InteractiveElement as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::theme::Theme;
use gpui_kit::{
    AnyElement, ElementId, FontWeight, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, TestSupportExt as _, div, px,
};

use super::{PillVariant, pill_preset};

#[derive(Debug)]
pub struct WireTaskCardFace<'a> {
    pub id_prefix: &'a str,
    pub label: &'a str,
    pub title: &'a str,
    pub meta: Option<&'a str>,
    pub pill: Option<(PillVariant, &'a str)>,
}

/// 任务卡两行：首行 local_id + 标题（省略），次行可读信息 + 状态胶囊。
#[must_use]
pub fn wire_task_card_rows(face: &WireTaskCardFace<'_>, theme: &Theme) -> Vec<AnyElement> {
    let lid_key = ElementId::from(SharedString::from(format!("{}-lid", face.id_prefix)));
    let title_key = ElementId::from(SharedString::from(format!("{}-title", face.id_prefix)));
    let meta_key = ElementId::from(SharedString::from(format!("{}-meta", face.id_prefix)));
    vec![
        h_flex()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .child(
                div()
                    .id(lid_key)
                    .test_support()
                    .flex_shrink_0()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(11.5))
                    .text_color(theme.secondary_foreground)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(SharedString::from(face.label)),
            )
            .child(
                div()
                    .id(title_key)
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(SharedString::from(face.title)),
            )
            .into_any_element(),
        h_flex()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .mt(px(3.))
            .children(face.meta.map(|meta| {
                div()
                    .id(meta_key)
                    .test_support()
                    .min_w_0()
                    .text_size(px(11.))
                    .text_color(theme.muted_foreground)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(SharedString::from(meta))
            }))
            .children(face.pill.map(|(variant, text)| {
                // 元素 id 同 pill() 的 `tag-{text}` 约定，走查按词表词点名。
                div()
                    .id(ElementId::Name(SharedString::from(format!("tag-{text}"))))
                    .test_support()
                    .flex_shrink_0()
                    .child(pill_preset(variant).tag().child(SharedString::from(text)))
            }))
            .into_any_element(),
    ]
}

#[cfg(test)]
mod tests {
    // 结构守卫：泳道卡与连线任务卡两处消费方引用同一组件，任一处退回自拼即红。
    #[test]
    fn swimlane_and_wire_card_reference_the_same_component() {
        let swimlane = include_str!("../../pages/project/spec_detail/views/swimlane.rs");
        let wire = include_str!("../wire.rs");
        for (name, source) in [("swimlane", swimlane), ("wire", wire)] {
            assert!(
                source.contains("wire_task_card_rows("),
                "{name} 应引用共用任务卡组件 wire_task_card_rows"
            );
        }
    }
}
