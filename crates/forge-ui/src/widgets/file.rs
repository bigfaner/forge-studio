use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

#[derive(Clone, Debug)]
pub struct FileNode {
    pub rel: String,
    pub name: String,
    pub depth: usize,
}

#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "树节点缩进深度为个位数，转 f32 无精度风险"
)]
pub fn file_list(
    cx: &App,
    title: &str,
    entries: &[FileNode],
    active: Option<&str>,
    on_select: impl Fn(&str, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let active_bg = theme.secondary_active;
    let hover_bg = theme.secondary_hover;
    let title = title.to_string();
    let active = active.map(str::to_string);
    v_flex()
        .flex_shrink_0()
        .when(!title.is_empty(), |list| {
            list.child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(title),
            )
        })
        .children(entries.iter().enumerate().map(|(ix, node)| {
            let node_id = SharedString::from(format!("file-{ix}-{}", node.name));
            let is_active = active.as_deref() == Some(node.name.as_str());
            let rel = node.rel.clone();
            div()
                .id(node_id)
                .h(px(26.))
                .flex_shrink_0()
                .pl(px(node.depth as f32 * 14. + 6.))
                .pr(px(6.))
                .flex()
                .items_center()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .font_family(mono.clone())
                .text_size(px(12.))
                .when(is_active, |row| row.bg(active_bg))
                .when(!is_active, |row| row.hover(|row| row.bg(hover_bg)))
                .on_click({
                    let on_select = on_select.clone();
                    move |_, window, cx| on_select(rel.as_str(), window, cx)
                })
                .child(node.name.clone())
        }))
}
