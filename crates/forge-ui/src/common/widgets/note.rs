use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, FontWeight, IntoElement, ParentElement as _, Styled as _, div, px,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteField {
    pub name: String,
    pub text: String,
}

#[must_use]
pub fn inline_note_block(cx: &App, title: &str, fields: &[NoteField]) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let border = theme.border;
    let popover = theme.popover;
    let radius = theme.radius;
    v_flex()
        .mx(px(16.))
        .my(px(12.))
        .bg(popover)
        .border_1()
        .border_color(border)
        .rounded(radius)
        .child(
            div()
                .px(px(14.))
                .py(px(7.))
                .border_b_1()
                .border_color(border)
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_string()),
        )
        .children(fields.iter().map(|field| {
            h_flex()
                .px(px(14.))
                .py(px(6.))
                .gap_1p5()
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(mono.clone())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(12.))
                        .child(field.name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .text_color(muted)
                        .child(field.text.clone()),
                )
        }))
        .into_any_element()
}
