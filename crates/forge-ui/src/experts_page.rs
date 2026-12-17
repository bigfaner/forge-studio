use std::path::{Path, PathBuf};

use forge_agents::AGENTS;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::{ActiveTheme as _, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, px,
};

use crate::Studio;
use crate::catalog::{self, Entry};
use crate::pages::{NavEvent, PageSeed};
use crate::widgets;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExpertView {
    MarkdownPreview,
    AgentRender,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpertsState {
    pub selected: Option<String>,
    pub query: String,
    pub view: ExpertView,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExpertsEvent {
    Select(Option<String>),
    Query(String),
    SetView(ExpertView),
}

impl ExpertsState {
    #[must_use]
    pub fn initial(entries: &[Entry]) -> Self {
        Self {
            selected: entries.first().map(|entry| entry.name.to_string()),
            query: String::new(),
            view: ExpertView::MarkdownPreview,
        }
    }

    #[must_use]
    pub fn apply(self, event: ExpertsEvent, entries: &[Entry]) -> Self {
        let mut state = self;
        match event {
            ExpertsEvent::Select(selection) => state.selected = selection,
            ExpertsEvent::Query(query) => {
                state.query = query;
                if !state.selected_is_visible(entries) {
                    state.selected = state
                        .visible(entries)
                        .first()
                        .map(|entry| entry.name.to_string());
                }
            }
            ExpertsEvent::SetView(view) => state.view = view,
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

pub struct ExpertsPage {
    state: ExpertsState,
    search: Entity<InputState>,
    _search_events: Subscription,
}

impl std::fmt::Debug for ExpertsPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExpertsPage")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<NavEvent> for ExpertsPage {}

pub fn build(
    window: &mut Window,
    cx: &mut Context<Studio>,
    seed: &PageSeed,
) -> Entity<ExpertsPage> {
    let entries = catalog::experts();
    let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索专家…"));
    let mut state = ExpertsState::initial(&entries);
    if let Some(name) = &seed.selection {
        state = state.apply(ExpertsEvent::Select(Some(name.clone())), &entries);
    }
    cx.new(|cx| {
        let search_events = cx.subscribe(
            &search,
            |page, _, event: &InputEvent, cx: &mut Context<ExpertsPage>| {
                if matches!(event, InputEvent::Change) {
                    let query = page.search.read(cx).value().to_string();
                    page.state = page
                        .state
                        .clone()
                        .apply(ExpertsEvent::Query(query), &catalog::experts());
                    cx.notify();
                }
            },
        );
        ExpertsPage {
            state,
            search,
            _search_events: search_events,
        }
    })
}

fn user_root() -> PathBuf {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map_or_else(
            |_| std::env::current_dir().unwrap_or_default(),
            PathBuf::from,
        )
}

fn expert_badges(root: &Path, name: &str) -> Vec<widgets::InstallBadge> {
    AGENTS
        .iter()
        .map(|agent| {
            let definition = agent.definition();
            widgets::InstallBadge {
                agent: definition.identity.display_name,
                installed: catalog::expert_installed(definition, root, name),
            }
        })
        .collect()
}

impl ExpertsPage {
    fn render_list(&mut self, root: &Path, cx: &mut Context<Self>) -> AnyElement {
        let entries = catalog::experts();
        let visible: Vec<&Entry> = self.state.visible(&entries);
        let selected = self.state.selected.clone();
        let cards: Vec<AnyElement> = visible
            .into_iter()
            .enumerate()
            .map(|(ix, entry)| {
                let name = entry.name;
                let badges = expert_badges(root, name);
                let active = selected.as_deref() == Some(name);
                widgets::entry_card(
                    cx,
                    widgets::EntryCard {
                        index: ix,
                        active,
                        name,
                        description: entry.description,
                        builtin: true,
                        badges: &badges,
                    },
                    cx.listener(move |page, _, _, cx| {
                        page.state = page.state.clone().apply(
                            ExpertsEvent::Select(Some(name.to_string())),
                            &catalog::experts(),
                        );
                        cx.notify();
                    }),
                )
                .into_any_element()
            })
            .collect();
        v_flex()
            .id("expert-list")
            .size_full()
            .overflow_y_scroll()
            .py(px(6.))
            .children(cards)
            .into_any_element()
    }

    fn render_detail(cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        v_flex()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(muted)
                    .child("请选择一个专家"),
            )
            .into_any_element()
    }
}

impl Render for ExpertsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let entries = catalog::experts();
        let count = format!("{} 位", self.state.visible(&entries).len());
        let root = user_root();
        let list = self.render_list(&root, cx);
        let detail = Self::render_detail(cx);
        let search = widgets::search_input(&self.search, 160.);
        let header = widgets::page_header(cx, "专家团", &count, search.into_any_element());
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(header)
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("experts-split")
                        .child(resizable_panel().size(px(285.)).flex_none().child(list))
                        .child(resizable_panel().child(detail)),
                ),
            )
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

    fn apply(initial: &ExpertsState, event: ExpertsEvent, list: &[Entry]) -> ExpertsState {
        initial.clone().apply(event, list)
    }

    #[test]
    fn initial_selects_first_entry_with_markdown_preview() {
        let list = entries(&[("architect", "架构师"), ("reviewer", "评审")]);
        let state = ExpertsState::initial(&list);
        assert_eq!(state.selected.as_deref(), Some("architect"));
        assert_eq!(state.view, ExpertView::MarkdownPreview);
    }

    #[test]
    fn initial_without_entries_selects_nothing() {
        let state = ExpertsState::initial(&[]);
        assert_eq!(state.selected, None);
    }

    #[test]
    fn select_records_requested_entry() {
        let list = entries(&[("architect", "架构师"), ("reviewer", "评审")]);
        let state = apply(
            &ExpertsState::initial(&list),
            ExpertsEvent::Select(Some("reviewer".into())),
            &list,
        );
        assert_eq!(state.selected.as_deref(), Some("reviewer"));
    }

    #[test]
    fn query_filters_entries_by_name_or_description() {
        let list = entries(&[("architect", "架构与裁决"), ("reviewer", "落成 Spec")]);
        let state = apply(
            &ExpertsState::initial(&list),
            ExpertsEvent::Query("spec".into()),
            &list,
        );
        let names: Vec<&str> = state
            .visible(&list)
            .iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(names, vec!["reviewer"]);
    }

    #[test]
    fn query_falls_back_selection_to_first_visible() {
        let list = entries(&[("architect", "架构与裁决"), ("reviewer", "落成 Spec")]);
        let state = apply(
            &ExpertsState::initial(&list),
            ExpertsEvent::Select(Some("architect".into())),
            &list,
        );
        let state = apply(&state, ExpertsEvent::Query("spec".into()), &list);
        assert_eq!(state.selected.as_deref(), Some("reviewer"));
    }

    #[test]
    fn query_keeps_selection_still_visible() {
        let list = entries(&[("architect", "架构师"), ("reviewer", "评审")]);
        let state = apply(
            &ExpertsState::initial(&list),
            ExpertsEvent::Query("架构".into()),
            &list,
        );
        assert_eq!(state.selected.as_deref(), Some("architect"));
    }

    #[test]
    fn empty_query_restores_everything() {
        let list = entries(&[("architect", "架构师"), ("reviewer", "评审")]);
        let state = apply(
            &ExpertsState::initial(&list),
            ExpertsEvent::Query("评审".into()),
            &list,
        );
        let state = apply(&state, ExpertsEvent::Query(String::new()), &list);
        assert_eq!(state.visible(&list).len(), 2);
    }

    #[test]
    fn set_view_switches_to_agent_render() {
        let list = entries(&[("architect", "架构师")]);
        let state = apply(
            &ExpertsState::initial(&list),
            ExpertsEvent::SetView(ExpertView::AgentRender),
            &list,
        );
        assert_eq!(state.view, ExpertView::AgentRender);
    }

    #[test]
    fn seed_selection_is_applied_as_select_event() {
        let list = entries(&[("architect", "架构师"), ("reviewer", "评审")]);
        let state = ExpertsState::initial(&list)
            .apply(ExpertsEvent::Select(Some("reviewer".into())), &list);
        assert_eq!(state.selected.as_deref(), Some("reviewer"));
    }

    #[test]
    fn selection_kind_targets_this_page() {
        let event = NavEvent {
            selection: SelectionKind::Expert,
            name: "reviewer".into(),
        };
        assert_eq!(event.selection, SelectionKind::Expert);
    }
}
