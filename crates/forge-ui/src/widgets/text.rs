use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, Font, IntoElement, ParentElement as _, Pixels, Styled as _, TextRun, WindowTextSystem,
    black, div, px,
};

pub(crate) fn text_width(
    text: &str,
    font: &Font,
    size: Pixels,
    text_system: &WindowTextSystem,
) -> Pixels {
    if text.is_empty() {
        return px(0.);
    }
    text_system
        .layout_line(
            text,
            size,
            &[TextRun {
                len: text.len(),
                font: font.clone(),
                color: black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        )
        .width
}

#[must_use]
pub fn mono_text_block(cx: &App, text: &str) -> impl IntoElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let popover = theme.popover;
    let text = text.to_string();
    div()
        .px(px(14.))
        .py(px(12.))
        .bg(popover)
        .font_family(mono)
        .text_size(px(12.5))
        .text_color(theme.foreground)
        .child(text)
}

#[must_use]
pub fn mono_text_lines(cx: &App, text: &str) -> impl IntoElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let popover = theme.popover;
    let text = text.to_string();
    div()
        .px(px(14.))
        .py(px(12.))
        .bg(popover)
        .font_family(mono)
        .text_size(px(12.5))
        .text_color(theme.foreground)
        .child(text)
}
