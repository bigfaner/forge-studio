use std::path::Path;

use forge_agents::install::McpRegistered;
use forge_agents::{McpFormat, McpView};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div, px,
};

use crate::Studio;
use crate::catalog;
use crate::pages::{NavEvent, PageSeed};
use crate::widgets;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpStatus {
    Ready,
    Registered,
    Absent,
    Invalid,
    RegistryForm,
}

#[derive(Clone, Debug, PartialEq)]
pub struct McpAgentCard {
    pub display_name: &'static str,
    pub format_label: &'static str,
    pub status: McpStatus,
}

#[derive(Clone, Debug, PartialEq)]
pub struct McpState {
    pub selected: Option<&'static str>,
    pub agents: Vec<McpAgentCard>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpEvent {
    SelectAgent(Option<String>),
}

#[must_use]
pub fn format_label(format: McpFormat) -> &'static str {
    match format {
        McpFormat::Registry => "注册表",
        McpFormat::JsonEntry => "JSON 条目",
        McpFormat::JsonEntryWithEagerTools => "JSON 条目（含 eager 清单）",
        McpFormat::Toml => "TOML 表",
    }
}

#[must_use]
pub fn card_status(view: &McpView) -> McpStatus {
    match &view.registered {
        Ok(McpRegistered::Registered) => McpStatus::Ready,
        Ok(McpRegistered::Absent) => McpStatus::Absent,
        Ok(McpRegistered::RegistryForm) => McpStatus::RegistryForm,
        Ok(McpRegistered::Invalid(_)) | Err(_) => McpStatus::Invalid,
    }
}

#[must_use]
pub fn agent_card(display_name: &'static str, view: &McpView) -> McpAgentCard {
    McpAgentCard {
        display_name,
        format_label: format_label(view.registration.format),
        status: card_status(view),
    }
}

impl McpState {
    #[must_use]
    pub fn initial(views: &[McpView]) -> Self {
        let agents = catalog::agent_display_names()
            .iter()
            .zip(views)
            .map(|(name, view)| agent_card(name, view))
            .collect();
        Self {
            selected: None,
            agents,
        }
    }

    #[must_use]
    pub fn load(root: &Path) -> Self {
        let agent_count = catalog::agent_display_names().len();
        let views: Vec<McpView> = (0..agent_count)
            .map(|ix| catalog::mcp_view(ix, root))
            .collect();
        Self::initial(&views)
    }

    #[must_use]
    pub fn apply(self, event: McpEvent) -> Self {
        let mut state = self;
        match event {
            McpEvent::SelectAgent(selection) => {
                state.selected = selection.and_then(|name| {
                    state
                        .agents
                        .iter()
                        .find(|card| card.display_name == name)
                        .map(|card| card.display_name)
                });
            }
        }
        state
    }
}

pub struct McpPage {
    state: McpState,
}

impl std::fmt::Debug for McpPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpPage")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<NavEvent> for McpPage {}

#[must_use]
pub fn user_root() -> std::path::PathBuf {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map_or_else(
            |_| std::env::current_dir().unwrap_or_default(),
            std::path::PathBuf::from,
        )
}

pub fn build(_window: &mut Window, cx: &mut Context<Studio>, _seed: &PageSeed) -> Entity<McpPage> {
    let root = user_root();
    let state = McpState::load(&root);
    cx.new(|_| McpPage { state })
}

impl Render for McpPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let count = format!("{} 项", self.state.agents.len());
        let header = widgets::page_header(cx, "MCP", &count, div().into_any_element());
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(header)
            .child(h_flex().flex_1().min_h_0().text_size(px(13.)))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use forge_agents::install::{McpManualCommands, McpRegistration, McpTarget};
    use forge_agents::{DuplicatePolicy, ViewStatus};

    use super::*;

    fn registration(format: McpFormat) -> McpRegistration {
        McpRegistration {
            format,
            target: McpTarget::File(PathBuf::from("C:\\agents\\config.json")),
            duplicate: DuplicatePolicy::Skip,
            entry_text: None,
            manual: None,
            hints: Vec::new(),
        }
    }

    fn view(format: McpFormat, registered: Result<McpRegistered, String>) -> McpView {
        let status = if registered.is_ok() {
            ViewStatus::Ready
        } else {
            ViewStatus::Unavailable("config.json: 无法解析".to_string())
        };
        McpView {
            registration: registration(format),
            registered,
            status,
        }
    }

    fn initial_state() -> McpState {
        let views = vec![
            view(McpFormat::JsonEntry, Ok(McpRegistered::Registered)),
            view(McpFormat::Toml, Ok(McpRegistered::Absent)),
            view(McpFormat::Registry, Ok(McpRegistered::RegistryForm)),
        ];
        McpState::initial(&views)
    }

    #[test]
    fn initial_state_has_no_selection() {
        let state = initial_state();
        assert_eq!(state.selected, None);
        assert_eq!(state.agents.len(), 3);
    }

    #[test]
    fn select_agent_updates_selected_display_name() {
        let state = initial_state();
        let selected = state
            .agents
            .get(1)
            .expect("agent card")
            .display_name
            .to_string();
        let state = state.apply(McpEvent::SelectAgent(Some(selected)));
        assert_eq!(state.selected, Some(state.agents[1].display_name));
    }

    #[test]
    fn select_agent_none_clears_selection() {
        let state = initial_state();
        let name = state.agents[0].display_name.to_string();
        let state = state.apply(McpEvent::SelectAgent(Some(name)));
        assert_eq!(state.selected, Some(state.agents[0].display_name));
        let state = state.apply(McpEvent::SelectAgent(None));
        assert_eq!(state.selected, None);
    }

    #[test]
    fn select_agent_unknown_name_is_rejected() {
        let state = initial_state();
        let state = state.apply(McpEvent::SelectAgent(Some("不存在的 Agent".to_string())));
        assert_eq!(state.selected, None);
    }

    #[test]
    fn state_is_cloneable_and_comparable() {
        let state = initial_state();
        let clone = state.clone();
        assert_eq!(state, clone);
        let name = clone.agents[0].display_name.to_string();
        let changed = clone.apply(McpEvent::SelectAgent(Some(name)));
        assert_ne!(state, changed);
    }

    #[test]
    fn status_maps_registered_read_to_ready() {
        assert_eq!(
            card_status(&view(McpFormat::JsonEntry, Ok(McpRegistered::Registered))),
            McpStatus::Ready
        );
        assert_eq!(
            card_status(&view(McpFormat::JsonEntry, Ok(McpRegistered::Absent))),
            McpStatus::Absent
        );
        assert_eq!(
            card_status(&view(McpFormat::Registry, Ok(McpRegistered::RegistryForm))),
            McpStatus::RegistryForm
        );
    }

    #[test]
    fn status_maps_read_and_parse_failures_to_invalid() {
        assert_eq!(
            card_status(&view(
                McpFormat::Toml,
                Ok(McpRegistered::Invalid("config.toml: 无法解析".to_string()))
            )),
            McpStatus::Invalid
        );
        assert_eq!(
            card_status(&view(
                McpFormat::Toml,
                Err("config.toml: 无法读取".to_string())
            )),
            McpStatus::Invalid
        );
    }

    #[test]
    fn format_labels_follow_view_format() {
        assert_eq!(format_label(McpFormat::Registry), "注册表");
        assert_eq!(format_label(McpFormat::JsonEntry), "JSON 条目");
        assert_eq!(
            format_label(McpFormat::JsonEntryWithEagerTools),
            "JSON 条目（含 eager 清单）"
        );
        assert_eq!(format_label(McpFormat::Toml), "TOML 表");
    }

    #[test]
    fn cards_carry_format_label_and_status_from_view() {
        let card = agent_card("显示名", &view(McpFormat::Toml, Ok(McpRegistered::Absent)));
        assert_eq!(card.display_name, "显示名");
        assert_eq!(card.format_label, "TOML 表");
        assert_eq!(card.status, McpStatus::Absent);
    }

    #[test]
    fn registry_form_carries_manual_commands() {
        let registration = McpRegistration {
            manual: Some(McpManualCommands {
                register: "claude mcp add".to_string(),
                remove: "claude mcp remove".to_string(),
            }),
            ..registration(McpFormat::Registry)
        };
        let registered = McpView {
            registration,
            registered: Ok(McpRegistered::RegistryForm),
            status: ViewStatus::Ready,
        };
        let card = agent_card("Claude Code", &registered);
        assert_eq!(card.status, McpStatus::RegistryForm);
    }

    #[test]
    fn initial_state_zips_agent_names_with_views_in_order() {
        let names = catalog::agent_display_names();
        let views: Vec<McpView> = (0..names.len())
            .map(|_ix| view(McpFormat::JsonEntry, Ok(McpRegistered::Registered)))
            .collect();
        let state = McpState::initial(&views);
        let card_names: Vec<&str> = state.agents.iter().map(|card| card.display_name).collect();
        assert_eq!(card_names, names);
    }

    #[test]
    fn status_variants_are_copy_and_comparable() {
        assert_ne!(McpStatus::Ready, McpStatus::Registered);
        assert_ne!(McpStatus::Absent, McpStatus::Invalid);
        assert_eq!(McpStatus::RegistryForm, McpStatus::RegistryForm);
    }
}
