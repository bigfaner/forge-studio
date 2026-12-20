use gpui_kit::{AppContext as _, Context, Entity, EventEmitter, IntoElement, Render, Window};

use crate::Studio;
use crate::pages::{NavEvent, PageSeed};
use crate::shell_counts::ShellStatus;

#[derive(Debug)]
pub struct SpecDetailPage;

impl Render for SpecDetailPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui_kit::div()
    }
}

impl EventEmitter<NavEvent> for SpecDetailPage {}

impl EventEmitter<ShellStatus> for SpecDetailPage {}

pub fn build(_: &mut Window, cx: &mut Context<Studio>, _: &PageSeed) -> Entity<SpecDetailPage> {
    cx.new(|_| SpecDetailPage)
}
