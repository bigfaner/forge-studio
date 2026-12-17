use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    AnyView, AppContext as _, Context, Entity, FontWeight, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div, px,
};

use crate::Studio;
use crate::catalog;
use crate::pages::PageSeed;

#[derive(Debug)]
pub struct SkillsPage {
    search: Entity<InputState>,
}

pub fn build(window: &mut Window, cx: &mut Context<Studio>, _seed: &PageSeed) -> AnyView {
    let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索技能…"));
    cx.new(|_| SkillsPage { search }).into()
}

impl Render for SkillsPage {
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
                    .justify_between()
                    .bg(theme.title_bar)
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("技能"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(theme.muted_foreground)
                                    .child(format!("{} 项", catalog::skills().len())),
                            ),
                    )
                    .child(Input::new(&self.search).w(px(170.))),
            )
            .child(div().flex_1())
    }
}
