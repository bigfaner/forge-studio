use std::path::Path;

use forge_agents::AGENTS;
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div,
};

use crate::Studio;
use crate::catalog;
use crate::pages::PageSeed;
use crate::widgets;

#[derive(Clone, Debug, PartialEq)]
pub struct HookEntryCard {
    pub event_name: &'static str,
    pub matcher: Option<&'static str>,
    pub installed: Vec<Result<bool, String>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HooksState {
    pub selected_entry: Option<usize>,
    pub preview_agent_ix: usize,
    pub entries: Vec<HookEntryCard>,
    pub panel: widgets::FloatingPanelState,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HooksEvent {
    SelectEntry(usize),
    SetPreviewAgent(usize),
    TogglePanel,
    CollapsePanel,
    MovePanel { dx: f32, dy: f32 },
}

impl HooksState {
    #[must_use]
    pub fn initial(entries: Vec<HookEntryCard>) -> Self {
        Self {
            selected_entry: None,
            preview_agent_ix: 0,
            entries,
            panel: widgets::FloatingPanelState::docked(),
        }
    }

    #[must_use]
    pub fn apply(self, event: HooksEvent) -> Self {
        let mut state = self;
        match event {
            HooksEvent::SelectEntry(index) => state.selected_entry = Some(index),
            HooksEvent::SetPreviewAgent(index) => {
                state.preview_agent_ix = if index < AGENTS.len() { index } else { 0 };
            }
            HooksEvent::TogglePanel => state.panel.collapsed = !state.panel.collapsed,
            HooksEvent::CollapsePanel => state.panel.collapsed = true,
            HooksEvent::MovePanel { dx, dy } => {
                state.panel.dx = (state.panel.dx - dx).max(0.0);
                state.panel.dy = (state.panel.dy - dy).max(0.0);
            }
        }
        state
    }
}

#[must_use]
pub fn entry_cards(root: &Path) -> Vec<HookEntryCard> {
    let views: Vec<forge_agents::HookView> = (0..AGENTS.len())
        .map(|agent_ix| catalog::hook_view(agent_ix, root))
        .collect();
    let entry_count = views
        .iter()
        .map(|view| view.entries.len())
        .max()
        .unwrap_or(0);
    (0..entry_count)
        .map(|entry_ix| {
            let base = views.iter().find_map(|view| view.entries.get(entry_ix));
            HookEntryCard {
                event_name: base.map_or("", |entry| entry.event_name),
                matcher: base.and_then(|entry| entry.matcher),
                installed: views
                    .iter()
                    .map(|view| {
                        view.entries.get(entry_ix).map_or_else(
                            || Err("该 Agent 未定义此入口".to_string()),
                            |e| e.installed.clone(),
                        )
                    })
                    .collect(),
            }
        })
        .collect()
}

pub struct HooksPage {
    state: HooksState,
}

impl std::fmt::Debug for HooksPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HooksPage")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<crate::pages::NavEvent> for HooksPage {}

pub fn build(
    _window: &mut Window,
    cx: &mut Context<Studio>,
    _seed: &PageSeed,
) -> Entity<HooksPage> {
    let entries = entry_cards(&catalog::user_root());
    cx.new(|_| HooksPage {
        state: HooksState::initial(entries),
    })
}

impl Render for HooksPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let count = format!("{} 项", self.state.entries.len());
        let header = widgets::page_header(cx, "Hooks", &count, div().into_any_element());
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(header)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(event_name: &'static str) -> HookEntryCard {
        HookEntryCard {
            event_name,
            matcher: None,
            installed: vec![Ok(false)],
        }
    }

    #[test]
    fn initial_has_no_selected_entry_and_docked_panel() {
        let state = HooksState::initial(vec![card("PreToolUse")]);
        assert_eq!(state.selected_entry, None);
        assert_eq!(state.preview_agent_ix, 0);
        assert_eq!(state.entries.len(), 1);
        assert_eq!(state.panel, widgets::FloatingPanelState::docked());
    }

    #[test]
    fn select_entry_records_index() {
        let state = HooksState::initial(vec![card("a"), card("b")]);
        let state = state.apply(HooksEvent::SelectEntry(1));
        assert_eq!(state.selected_entry, Some(1));
        let state = state.apply(HooksEvent::SelectEntry(0));
        assert_eq!(state.selected_entry, Some(0));
    }

    #[test]
    fn set_preview_agent_records_index() {
        let state = HooksState::initial(vec![]).apply(HooksEvent::SetPreviewAgent(2));
        assert_eq!(state.preview_agent_ix, 2);
    }

    #[test]
    fn set_preview_agent_beyond_agents_falls_back_to_zero() {
        let state = HooksState::initial(vec![]).apply(HooksEvent::SetPreviewAgent(AGENTS.len()));
        assert_eq!(state.preview_agent_ix, 0);
    }

    #[test]
    fn toggle_panel_flips_collapsed_roundtrip() {
        let state = HooksState::initial(vec![]);
        let collapsed = state.clone().apply(HooksEvent::TogglePanel);
        assert!(collapsed.panel.collapsed);
        let restored = collapsed.apply(HooksEvent::TogglePanel);
        assert!(!restored.panel.collapsed);
    }

    #[test]
    fn collapse_panel_collapses_without_resurrection() {
        let state = HooksState::initial(vec![]).apply(HooksEvent::CollapsePanel);
        assert!(state.panel.collapsed);
        let state = state.apply(HooksEvent::CollapsePanel);
        assert!(state.panel.collapsed);
    }

    #[test]
    fn move_panel_shifts_corner_offsets() {
        let state = HooksState::initial(vec![]).apply(HooksEvent::MovePanel {
            dx: -24.0,
            dy: -10.0,
        });
        assert_eq!(state.panel.dx, 40.0);
        assert_eq!(state.panel.dy, 26.0);
    }

    #[test]
    fn move_panel_clamps_at_zero() {
        let state = HooksState::initial(vec![]).apply(HooksEvent::MovePanel {
            dx: f32::MAX,
            dy: f32::MAX,
        });
        assert_eq!(state.panel.dx, 0.0);
        assert_eq!(state.panel.dy, 0.0);
    }
}
