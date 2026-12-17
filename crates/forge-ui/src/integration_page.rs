use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div,
};

use crate::Studio;
use crate::pages::{NavEvent, PageSeed};
use crate::widgets;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IntegrationState {
    pub selected_agent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntegrationEvent {
    SelectAgent(Option<String>),
}

impl IntegrationState {
    #[must_use]
    pub fn apply(self, event: IntegrationEvent) -> Self {
        let mut state = self;
        match event {
            IntegrationEvent::SelectAgent(agent) => state.selected_agent = agent,
        }
        state
    }
}

pub struct IntegrationPage {
    state: IntegrationState,
}

impl std::fmt::Debug for IntegrationPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IntegrationPage")
            .field("state", &self.state)
            .finish()
    }
}

impl EventEmitter<NavEvent> for IntegrationPage {}

pub fn build(_: &mut Window, cx: &mut Context<Studio>, seed: &PageSeed) -> Entity<IntegrationPage> {
    let mut state = IntegrationState::default();
    if let Some(agent) = &seed.selection {
        state = state.apply(IntegrationEvent::SelectAgent(Some(agent.clone())));
    }
    cx.new(|_| IntegrationPage { state })
}

impl Render for IntegrationPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(widgets::page_header(
                cx,
                "Agent 集成",
                "查看各 Agent 实际安装了什么",
                div().into_any_element(),
            ))
            .child(div().flex_1())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_state_selects_no_agent() {
        assert_eq!(IntegrationState::default().selected_agent, None);
    }

    #[test]
    fn select_agent_records_selection() {
        let state =
            IntegrationState::default().apply(IntegrationEvent::SelectAgent(Some("Claude".into())));
        assert_eq!(state.selected_agent.as_deref(), Some("Claude"));
    }

    #[test]
    fn selection_can_be_cleared() {
        let state = IntegrationState::default()
            .apply(IntegrationEvent::SelectAgent(Some("Claude".into())))
            .apply(IntegrationEvent::SelectAgent(None));
        assert_eq!(state.selected_agent, None);
    }
}
