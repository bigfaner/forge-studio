use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    AnyView, AppContext as _, Context, FontWeight, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div, px,
};

use crate::Studio;
use crate::pages::PageSeed;

#[derive(Debug)]
pub struct IntegrationPage;

pub fn build(_window: &mut Window, cx: &mut Context<Studio>, _seed: &PageSeed) -> AnyView {
    cx.new(|_| IntegrationPage).into()
}

impl Render for IntegrationPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(
                h_flex()
                    .h(px(38.))
                    .flex_shrink_0()
                    .px(px(16.))
                    .items_center()
                    .gap_2()
                    .bg(theme.title_bar)
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Agent 集成"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme.muted_foreground)
                            .child("查看各 Agent 实际安装了什么"),
                    ),
            )
            .child(div().flex_1())
    }
}
