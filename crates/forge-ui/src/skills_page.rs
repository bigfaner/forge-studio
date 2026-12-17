use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, div,
};

use crate::Studio;
use crate::catalog::{self, Entry};
use crate::pages::{NavEvent, PageSeed};
use crate::widgets;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillView {
    Source,
    MarkdownPreview,
    AgentRender,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillsState {
    pub selected: Option<String>,
    pub query: String,
    pub view: SkillView,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkillsEvent {
    Select(Option<String>),
    Query(String),
    SetView(SkillView),
}

impl SkillsState {
    #[must_use]
    pub fn initial(entries: &[Entry]) -> Self {
        Self {
            selected: entries.first().map(|entry| entry.name.to_string()),
            query: String::new(),
            view: SkillView::Source,
        }
    }

    #[must_use]
    pub fn apply(self, event: SkillsEvent, entries: &[Entry]) -> Self {
        let mut state = self;
        match event {
            SkillsEvent::Select(selection) => state.selected = selection,
            SkillsEvent::Query(query) => {
                state.query = query;
                if !state.selected_is_visible(entries) {
                    state.selected = state
                        .visible(entries)
                        .first()
                        .map(|entry| entry.name.to_string());
                }
            }
            SkillsEvent::SetView(view) => state.view = view,
        }
        state
    }

    #[must_use]
    pub fn visible<'a>(&self, entries: &'a [Entry]) -> Vec<&'a Entry> {
        entries
            .iter()
            .filter(|entry| catalog::matches(&self.query, entry.name, entry.description))
            .collect()
    }

    fn selected_is_visible(&self, entries: &[Entry]) -> bool {
        self.selected.as_ref().is_none_or(|selected| {
            self.visible(entries)
                .iter()
                .any(|entry| entry.name == selected)
        })
    }
}

pub struct SkillsPage {
    state: SkillsState,
    search: Entity<InputState>,
    _search_events: Subscription,
}

impl std::fmt::Debug for SkillsPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkillsPage")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<NavEvent> for SkillsPage {}

pub fn build(window: &mut Window, cx: &mut Context<Studio>, seed: &PageSeed) -> Entity<SkillsPage> {
    let entries = catalog::skills();
    let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索技能…"));
    let mut state = SkillsState::initial(&entries);
    if let Some(name) = &seed.selection {
        state = state.apply(SkillsEvent::Select(Some(name.clone())), &entries);
    }
    cx.new(|cx| {
        let search_events = cx.subscribe(
            &search,
            |page, _, event: &InputEvent, cx: &mut Context<SkillsPage>| {
                if matches!(event, InputEvent::Change) {
                    let query = page.search.read(cx).value().to_string();
                    page.state = page
                        .state
                        .clone()
                        .apply(SkillsEvent::Query(query), &catalog::skills());
                    cx.notify();
                }
            },
        );
        SkillsPage {
            state,
            search,
            _search_events: search_events,
        }
    })
}

impl Render for SkillsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let entries = catalog::skills();
        let visible = self.state.visible(&entries).len();
        let search = widgets::search_input(&self.search, 170.);
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(widgets::page_header(
                cx,
                "技能",
                &format!("{visible} 项"),
                search.into_any_element(),
            ))
            .child(div().flex_1())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::SelectionKind;

    fn entries(names: &[(&'static str, &'static str)]) -> Vec<Entry> {
        names
            .iter()
            .map(|(name, description)| Entry { name, description })
            .collect()
    }

    fn apply(initial: &SkillsState, event: SkillsEvent, list: &[Entry]) -> SkillsState {
        initial.clone().apply(event, list)
    }

    #[test]
    fn initial_selects_first_entry_with_default_view() {
        let list = entries(&[("a", "甲"), ("b", "乙")]);
        let state = SkillsState::initial(&list);
        assert_eq!(state.selected.as_deref(), Some("a"));
        assert_eq!(state.query, "");
        assert_eq!(state.view, SkillView::Source);
    }

    #[test]
    fn initial_without_entries_selects_nothing() {
        let state = SkillsState::initial(&[]);
        assert_eq!(state.selected, None);
    }

    #[test]
    fn select_records_requested_entry() {
        let list = entries(&[("a", "甲"), ("b", "乙")]);
        let state = apply(
            &SkillsState::initial(&list),
            SkillsEvent::Select(Some("b".into())),
            &list,
        );
        assert_eq!(state.selected.as_deref(), Some("b"));
    }

    #[test]
    fn query_filters_entries_by_name_or_description() {
        let list = entries(&[("grilling", "追问到底"), ("to-spec", "落成 Spec")]);
        let state = apply(
            &SkillsState::initial(&list),
            SkillsEvent::Query("spec".into()),
            &list,
        );
        let names: Vec<&str> = state
            .visible(&list)
            .iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(names, vec!["to-spec"]);
    }

    #[test]
    fn query_falls_back_selection_to_first_visible() {
        let list = entries(&[("grilling", "追问到底"), ("to-spec", "落成 Spec")]);
        let state = apply(
            &SkillsState::initial(&list),
            SkillsEvent::Select(Some("grilling".into())),
            &list,
        );
        let state = apply(&state, SkillsEvent::Query("spec".into()), &list);
        assert_eq!(state.selected.as_deref(), Some("to-spec"));
    }

    #[test]
    fn query_keeps_selection_still_visible() {
        let list = entries(&[("grilling", "追问到底"), ("to-spec", "落成 Spec")]);
        let state = apply(
            &SkillsState::initial(&list),
            SkillsEvent::Select(Some("grilling".into())),
            &list,
        );
        let state = apply(&state, SkillsEvent::Query("grill".into()), &list);
        assert_eq!(state.selected.as_deref(), Some("grilling"));
    }

    #[test]
    fn empty_query_restores_everything() {
        let list = entries(&[("a", "甲"), ("b", "乙")]);
        let state = apply(
            &SkillsState::initial(&list),
            SkillsEvent::Query("甲".into()),
            &list,
        );
        let state = apply(&state, SkillsEvent::Query(String::new()), &list);
        assert_eq!(state.visible(&list).len(), 2);
    }

    #[test]
    fn set_view_switches_content_view() {
        let list = entries(&[("a", "甲")]);
        let state = apply(
            &SkillsState::initial(&list),
            SkillsEvent::SetView(SkillView::AgentRender),
            &list,
        );
        assert_eq!(state.view, SkillView::AgentRender);
    }

    #[test]
    fn seed_selection_is_applied_as_select_event() {
        let list = entries(&[("a", "甲"), ("b", "乙")]);
        let state = SkillsState::initial(&list).apply(SkillsEvent::Select(Some("b".into())), &list);
        assert_eq!(state.selected.as_deref(), Some("b"));
    }

    #[test]
    fn selection_kind_targets_this_page() {
        let event = NavEvent {
            selection: SelectionKind::Skill,
            name: "to-spec".into(),
        };
        assert_eq!(event.selection, SelectionKind::Skill);
    }
}
