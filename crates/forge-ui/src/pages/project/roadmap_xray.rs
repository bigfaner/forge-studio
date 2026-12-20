use gpui_kit::{AppContext as _, Context, Entity, EventEmitter, IntoElement, Render, Window};

use crate::Studio;
use crate::pages::{NavEvent, PageSeed};
use crate::shell_counts::ShellStatus;

#[derive(Debug)]
pub struct RoadmapXrayPage;

impl Render for RoadmapXrayPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui_kit::div()
    }
}

impl EventEmitter<NavEvent> for RoadmapXrayPage {}

impl EventEmitter<ShellStatus> for RoadmapXrayPage {}

pub fn build(_: &mut Window, cx: &mut Context<Studio>, _: &PageSeed) -> Entity<RoadmapXrayPage> {
    cx.new(|_| RoadmapXrayPage)
}
