use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::{ActiveTheme as _, IndexPath, Sizable as _, h_flex};
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div, px,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentPickerOption {
    pub display_name: String,
    pub root_hint: String,
}

impl SearchableListItem for AgentPickerOption {
    type Value = String;

    fn title(&self) -> SharedString {
        SharedString::from(self.display_name.clone())
    }

    fn value(&self) -> &Self::Value {
        &self.display_name
    }

    fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        self.display_name.to_lowercase().contains(&q) || self.root_hint.to_lowercase().contains(&q)
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(theme.foreground)
                    .child(self.display_name.clone()),
            )
            .child(
                div()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(11.))
                    .text_color(theme.muted_foreground)
                    .child(self.root_hint.clone()),
            )
    }
}

pub type AgentPickerState = SelectState<SearchableVec<AgentPickerOption>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentPickerVariant {
    Full,
    Compact,
}

#[must_use]
pub fn selected_agent_index(
    options: &[AgentPickerOption],
    selected: Option<&str>,
) -> Option<IndexPath> {
    if options.is_empty() {
        return None;
    }
    let ix = selected
        .and_then(|name| options.iter().position(|opt| opt.display_name == name))
        .unwrap_or(0);
    Some(IndexPath::new(ix))
}

#[must_use]
pub fn build_agent_picker_state(
    options: Vec<AgentPickerOption>,
    selected: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<AgentPickerState> {
    let index = selected_agent_index(&options, selected);
    cx.new(|cx| SelectState::new(SearchableVec::new(options), index, window, cx).searchable(true))
}

pub fn sync_agent_picker_selection(
    state: &Entity<AgentPickerState>,
    selected: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(name) = selected else {
        return;
    };
    if state.read(cx).selected_value().map(String::as_str) == Some(name) {
        return;
    }
    let value = name.to_string();
    state.update(cx, |select, cx| {
        select.set_selected_value(&value, window, cx);
    });
}

#[must_use]
pub fn agent_picker(
    _cx: &App,
    state: &Entity<AgentPickerState>,
    id: &'static str,
    variant: AgentPickerVariant,
) -> AnyElement {
    let (width, menu_width) = match variant {
        AgentPickerVariant::Full => (px(220.), px(280.)),
        AgentPickerVariant::Compact => (px(156.), px(260.)),
    };
    div()
        .w(width)
        .flex_shrink_0()
        .child(
            Select::new(state)
                .id(id)
                .small()
                .w_full()
                .menu_width(menu_width),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_matches_name_and_root_hint_case_insensitively() {
        let opt = AgentPickerOption {
            display_name: "Claude Code".to_string(),
            root_hint: "~/.claude".to_string(),
        };
        assert!(opt.matches(""));
        assert!(opt.matches("claude"));
        assert!(opt.matches(".CLAUDE"));
        assert!(!opt.matches("codex"));
    }

    #[test]
    fn selected_agent_index_resolves_or_falls_back_to_first() {
        let options = vec![
            AgentPickerOption {
                display_name: "Claude Code".to_string(),
                root_hint: "~/.claude".to_string(),
            },
            AgentPickerOption {
                display_name: "Codex".to_string(),
                root_hint: "~/.codex".to_string(),
            },
        ];
        assert_eq!(
            selected_agent_index(&options, Some("Codex")),
            Some(IndexPath::new(1))
        );
        assert_eq!(
            selected_agent_index(&options, Some("Unknown")),
            Some(IndexPath::new(0))
        );
        assert_eq!(selected_agent_index(&[], Some("Codex")), None);
    }
}
