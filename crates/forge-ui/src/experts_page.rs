use std::collections::BTreeSet;
use std::path::Path;

use forge_agents::{AGENTS, EXPERTS, ViewStatus};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{ActiveTheme as _, IndexPath, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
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

pub const VIEW_OPTIONS: [&str; 2] = ["Markdown 预览", "Agent 产物"];

type AgentSelectState = SelectState<Vec<&'static str>>;

#[must_use]
pub fn view_index(view: ExpertView) -> usize {
    match view {
        ExpertView::MarkdownPreview => 0,
        ExpertView::AgentRender => 1,
    }
}

#[must_use]
pub fn view_of(index: usize) -> ExpertView {
    match index {
        1 => ExpertView::AgentRender,
        _ => ExpertView::MarkdownPreview,
    }
}

#[must_use]
pub fn note_panel_visible(view: ExpertView, note_fields: &[widgets::NoteField]) -> bool {
    view == ExpertView::AgentRender && !note_fields.is_empty()
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExpertsState {
    pub selected: Option<String>,
    pub query: String,
    pub view: ExpertView,
    pub preview_agent_ix: usize,
    pub panel: widgets::FloatingPanelState,
    pub edit: Option<ExpertDraft>,
    pub install_pick: Option<InstallPick>,
    pub reports: Vec<ReportLine>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExpertDraft {
    pub name: String,
    pub source: String,
    pub is_new: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InstallPick {
    pub name: String,
    pub selected: BTreeSet<usize>,
}

fn editing_entry_matches(edit: Option<&ExpertDraft>, name: &str) -> bool {
    edit.is_some_and(|editing| editing.name == *name)
}

fn toggle_pick(pick: &mut InstallPick, indices: &[usize]) {
    for index in indices {
        if !pick.selected.remove(index) {
            pick.selected.insert(*index);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReportLine {
    pub ok: bool,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExpertsEvent {
    Select(Option<String>),
    Query(String),
    SetView(ExpertView),
    SetPreviewAgent(usize),
    ToggleNotePanel,
    MoveNotePanel { dx: f32, dy: f32 },
    BeginEdit(ExpertDraft),
    UpdateDraft(ExpertDraft),
    Save,
    CancelEdit,
    ToggleEnabled { name: String, enabled: bool },
    PickAgents(Vec<usize>),
    ConfirmInstall,
    DismissReports,
}

impl ExpertsState {
    #[must_use]
    pub fn initial(entries: &[Entry]) -> Self {
        Self {
            selected: entries.first().map(|entry| entry.name.clone()),
            query: String::new(),
            view: ExpertView::MarkdownPreview,
            preview_agent_ix: 0,
            panel: widgets::FloatingPanelState::docked(),
            edit: None,
            install_pick: None,
            reports: Vec::new(),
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
                        .map(|entry| entry.name.clone());
                }
            }
            ExpertsEvent::SetView(view) => state.view = view,
            ExpertsEvent::SetPreviewAgent(index) => {
                state.preview_agent_ix = index.min(AGENTS.len().saturating_sub(1));
            }
            ExpertsEvent::ToggleNotePanel => state.panel.collapsed = !state.panel.collapsed,
            ExpertsEvent::MoveNotePanel { dx, dy } => {
                state.panel.dx = (state.panel.dx - dx).max(0.0);
                state.panel.dy = (state.panel.dy - dy).max(0.0);
            }
            ExpertsEvent::BeginEdit(draft) => state.edit = Some(draft),
            ExpertsEvent::UpdateDraft(draft) => {
                if editing_entry_matches(state.edit.as_ref(), &draft.name) {
                    state.edit = Some(draft);
                }
            }
            ExpertsEvent::Save | ExpertsEvent::CancelEdit => state.edit = None,
            ExpertsEvent::ToggleEnabled { name, enabled } => {
                state.reports.push(ReportLine {
                    ok: true,
                    text: if enabled {
                        format!("已启用专家 {name}")
                    } else {
                        format!("已禁用专家 {name}")
                    },
                });
            }
            ExpertsEvent::PickAgents(indices) => {
                if let Some(pick) = &mut state.install_pick {
                    toggle_pick(pick, &indices);
                }
            }
            ExpertsEvent::ConfirmInstall => state.install_pick = None,
            ExpertsEvent::DismissReports => state.reports.clear(),
        }
        state
    }

    #[must_use]
    pub fn visible<'a>(&self, entries: &'a [Entry]) -> Vec<&'a Entry> {
        entries
            .iter()
            .filter(|entry| catalog::matches(&self.query, &entry.name, &entry.description))
            .collect()
    }

    fn selected_is_visible(&self, entries: &[Entry]) -> bool {
        self.selected.as_ref().is_none_or(|selected| {
            self.visible(entries)
                .iter()
                .any(|entry| entry.name.as_str() == selected)
        })
    }
}

pub struct ExpertsPage {
    state: ExpertsState,
    search: Entity<InputState>,
    agent_select: Entity<AgentSelectState>,
    panel_ctl: widgets::FloatingPanelCtl,
    panel_drag: Option<(f32, f32)>,
    panel_moved: f32,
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
        let agent_select = cx.new(|cx| {
            SelectState::new(
                catalog::agent_display_names(),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        cx.subscribe_in(&agent_select, window, ExpertsPage::on_agent_confirmed)
            .detach();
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
            agent_select,
            panel_ctl: widgets::FloatingPanelCtl::default(),
            panel_drag: None,
            panel_moved: 0.0,
            _search_events: search_events,
        }
    })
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

fn expert_source(name: &str) -> Option<&'static str> {
    EXPERTS
        .iter()
        .find(|(expert, _)| *expert == name)
        .map(|(_, source)| *source)
}

fn agent_render_block(cx: &App, view: &forge_agents::ExpertView) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let path_label = view.target_file.display().to_string();
    let artifact = match &view.status {
        ViewStatus::Unavailable(reason) => reason.clone(),
        ViewStatus::Ready => view.artifact_text.clone(),
    };
    v_flex()
        .child(
            div()
                .font_family(mono)
                .text_size(px(11.5))
                .text_color(muted)
                .px(px(16.))
                .py(px(6.))
                .child(path_label),
        )
        .child(widgets::mono_text_lines(cx, &artifact))
        .into_any_element()
}

fn detail_head(cx: &App, name: &str, badges: &[widgets::InstallBadge]) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let popover = theme.popover;
    let border = theme.border;
    h_flex()
        .flex_shrink_0()
        .px(px(16.))
        .py(px(12.))
        .gap_2()
        .bg(popover)
        .border_b_1()
        .border_color(border)
        .child(
            div()
                .font_family(mono)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(15.))
                .child(name.to_string()),
        )
        .child(widgets::install_badges(cx, badges))
        .into_any_element()
}

impl ExpertsPage {
    fn render_toolbar(&mut self, view: ExpertView, cx: &mut Context<Self>) -> AnyElement {
        let border = cx.theme().border;
        h_flex()
            .flex_shrink_0()
            .px(px(16.))
            .py(px(8.))
            .gap_2()
            .border_b_1()
            .border_color(border)
            .child(
                widgets::segmented(
                    "experts-view-seg",
                    &VIEW_OPTIONS,
                    view_index(view),
                    cx.listener(|page, index: &usize, _, cx| {
                        page.state = page
                            .state
                            .clone()
                            .apply(ExpertsEvent::SetView(view_of(*index)), &catalog::experts());
                        cx.notify();
                    }),
                )
                .into_any_element(),
            )
            .when(view == ExpertView::AgentRender, |row| {
                row.child(
                    Select::new(&self.agent_select)
                        .id("experts-agent-select")
                        .small(),
                )
            })
            .into_any_element()
    }

    fn on_agent_confirmed(
        &mut self,
        _: &Entity<AgentSelectState>,
        event: &SelectEvent<Vec<&'static str>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(value) = event;
        let Some(name) = value.as_deref() else {
            return;
        };
        if let Some(ix) = catalog::agent_display_names()
            .iter()
            .position(|agent| *agent == name)
        {
            self.state = self
                .state
                .clone()
                .apply(ExpertsEvent::SetPreviewAgent(ix), &catalog::experts());
            cx.notify();
        }
    }

    #[must_use]
    pub fn state(&self) -> &ExpertsState {
        &self.state
    }

    fn panel_down_listener(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        fields: &[widgets::NoteField],
    ) -> AnyElement {
        let on_down = cx.listener(|page, event: &MouseDownEvent, _, _| {
            page.panel_drag = Some((event.position.x.as_f32(), event.position.y.as_f32()));
            page.panel_moved = 0.0;
        });
        let on_move = cx.listener(|page, event: &MouseMoveEvent, _, cx| {
            let Some((last_x, last_y)) = page.panel_drag else {
                return;
            };
            let dx = event.position.x.as_f32() - last_x;
            let dy = event.position.y.as_f32() - last_y;
            page.state = page
                .state
                .clone()
                .apply(ExpertsEvent::MoveNotePanel { dx, dy }, &catalog::experts());
            page.panel_drag = Some((event.position.x.as_f32(), event.position.y.as_f32()));
            page.panel_moved += dx.abs() + dy.abs();
            cx.notify();
        });
        let on_up = Self::panel_up_listener(cx);
        widgets::floating_note_panel(
            cx,
            window.viewport_size().width,
            "落盘差异说明",
            fields,
            self.state.panel,
            &self.panel_ctl,
            widgets::FloatingPanelHandlers {
                on_down: Box::new(on_down),
                on_move: Box::new(on_move),
                on_up: Box::new(on_up),
            },
        )
    }

    fn panel_up_listener(
        cx: &mut Context<Self>,
    ) -> impl Fn(&MouseUpEvent, &mut Window, &mut App) + 'static {
        cx.listener(|page, _: &MouseUpEvent, _, cx| {
            let clicked = page.panel_drag.is_some() && page.panel_moved < 4.0;
            page.panel_drag = None;
            if clicked {
                page.state = page
                    .state
                    .clone()
                    .apply(ExpertsEvent::ToggleNotePanel, &catalog::experts());
            }
            cx.notify();
        })
    }

    fn render_list(&mut self, root: &Path, cx: &mut Context<Self>) -> AnyElement {
        let entries = catalog::experts();
        let visible: Vec<&Entry> = self.state.visible(&entries);
        let selected = self.state.selected.clone();
        let cards: Vec<AnyElement> = visible
            .into_iter()
            .enumerate()
            .map(|(ix, entry)| {
                let name = entry.name.clone();
                let name_for_select = name.clone();
                let badges = expert_badges(root, &name);
                let active = selected.as_deref() == Some(name.as_str());
                widgets::entry_card(
                    cx,
                    widgets::EntryCard {
                        index: ix,
                        active,
                        name: &name,
                        description: &entry.description,
                        builtin: entry.origin == catalog::Origin::Builtin,
                        badges: widgets::install_badges(cx, &badges).into_any_element(),
                        toggle: None,
                    },
                    cx.listener(move |page, _, _, cx| {
                        page.state = page.state.clone().apply(
                            ExpertsEvent::Select(Some(name_for_select.clone())),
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

    fn render_detail(
        &mut self,
        root: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Option<AnyElement>) {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let Some(name) = self.state.selected.clone() else {
            return (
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
                    .into_any_element(),
                None,
            );
        };
        let badges = expert_badges(root, &name);
        let head = detail_head(cx, &name, &badges);
        let view = self.state.view;
        let preview_agent_ix = self.state.preview_agent_ix;
        let toolbar = self.render_toolbar(view, cx);
        let source = expert_source(&name).unwrap_or("");
        let mut panel = None;
        let rows: Vec<AnyElement> = match view {
            ExpertView::MarkdownPreview => {
                vec![widgets::markdown_block(cx, source).into_any_element()]
            }
            ExpertView::AgentRender => {
                let expert_view = catalog::expert_view(preview_agent_ix, root, &name);
                let note_fields = catalog::expert_note_fields(&expert_view);
                let on_panel_move = cx.listener(|page, event: &MouseMoveEvent, _, cx| {
                    let Some((last_x, last_y)) = page.panel_drag else {
                        return;
                    };
                    let dx = event.position.x.as_f32() - last_x;
                    let dy = event.position.y.as_f32() - last_y;
                    page.state = page
                        .state
                        .clone()
                        .apply(ExpertsEvent::MoveNotePanel { dx, dy }, &catalog::experts());
                    page.panel_drag = Some((event.position.x.as_f32(), event.position.y.as_f32()));
                    page.panel_moved += dx.abs() + dy.abs();
                    cx.notify();
                });
                let on_panel_up = Self::panel_up_listener(cx);
                panel = note_panel_visible(view, &note_fields)
                    .then(|| self.panel_down_listener(window, cx, &note_fields));
                vec![
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .on_mouse_move(on_panel_move)
                        .on_mouse_up(MouseButton::Left, on_panel_up)
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .id("expert-content")
                                .overflow_y_scroll()
                                .child(agent_render_block(cx, &expert_view)),
                        )
                        .into_any_element(),
                ]
            }
        };
        (
            v_flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(head)
                .child(toolbar)
                .children(rows)
                .into_any_element(),
            panel,
        )
    }
}

impl Render for ExpertsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let entries = catalog::experts();
        let count = format!("{} 位", self.state.visible(&entries).len());
        let root = catalog::user_root();
        let list = self.render_list(&root, cx);
        let (detail, panel) = self.render_detail(&root, window, cx);
        let search = widgets::search_input(&self.search, 160.);
        let header = widgets::page_header(cx, "专家团", &count, search.into_any_element());
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(header)
            .child(
                div().relative().flex_1().min_h_0().child(
                    div().flex_1().min_h_0().child(
                        h_resizable("experts-split")
                            .child(
                                resizable_panel()
                                    .size(px(285.))
                                    .flex_none()
                                    .self_stretch()
                                    .child(list),
                            )
                            .child(resizable_panel().self_stretch().child(detail)),
                    ),
                ),
            )
            .children(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::SelectionKind;

    fn entry(name: &str, description: &str) -> Entry {
        Entry {
            name: name.to_string(),
            description: description.to_string(),
            origin: catalog::Origin::Builtin,
            enabled: true,
            canonical: None,
            statuses: Vec::new(),
        }
    }

    fn entries(names: &[(&str, &str)]) -> Vec<Entry> {
        names
            .iter()
            .map(|(name, description)| entry(name, description))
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
        assert_eq!(state.preview_agent_ix, 0);
    }

    #[test]
    fn initial_without_entries_selects_nothing() {
        let state = ExpertsState::initial(&[]);
        assert_eq!(state.selected, None);
    }

    #[test]
    fn initial_docks_note_panel_expanded_at_corner() {
        let state = ExpertsState::initial(&[]);
        assert!(!state.panel.collapsed);
        assert_eq!(state.panel.dx, 16.0);
        assert_eq!(state.panel.dy, 16.0);
    }

    #[test]
    fn toggle_note_panel_flips_collapsed() {
        let state = ExpertsState::initial(&[]);
        let state = apply(&state, ExpertsEvent::ToggleNotePanel, &[]);
        assert!(state.panel.collapsed);
        let state = apply(&state, ExpertsEvent::ToggleNotePanel, &[]);
        assert!(!state.panel.collapsed);
    }

    #[test]
    fn move_note_panel_shifts_corner_offsets_and_clamps_at_zero() {
        let state = ExpertsState::initial(&[]).apply(
            ExpertsEvent::MoveNotePanel {
                dx: -8.0,
                dy: -30.0,
            },
            &[],
        );
        assert_eq!(state.panel.dx, 24.0);
        assert_eq!(state.panel.dy, 46.0);
        let state = state.apply(
            ExpertsEvent::MoveNotePanel {
                dx: f32::MAX,
                dy: f32::MAX,
            },
            &[],
        );
        assert_eq!(state.panel.dx, 0.0);
        assert_eq!(state.panel.dy, 0.0);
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
            .map(|entry| entry.name.as_str())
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
    fn set_preview_agent_records_index() {
        let state = ExpertsState::initial(&[]).apply(ExpertsEvent::SetPreviewAgent(1), &[]);
        assert_eq!(state.preview_agent_ix, 1);
    }

    #[test]
    fn set_preview_agent_clamps_beyond_agents() {
        let state = ExpertsState::initial(&[]).apply(ExpertsEvent::SetPreviewAgent(99), &[]);
        assert_eq!(state.preview_agent_ix, AGENTS.len() - 1);
    }

    #[test]
    fn note_panel_visible_tracks_view_and_fields() {
        let fields = vec![widgets::NoteField {
            name: "sandbox_mode".into(),
            text: "追加".into(),
        }];
        assert!(note_panel_visible(ExpertView::AgentRender, &fields));
        assert!(!note_panel_visible(ExpertView::AgentRender, &[]));
        assert!(!note_panel_visible(ExpertView::MarkdownPreview, &fields));
    }

    #[test]
    fn view_index_and_of_roundtrip() {
        for (view, index) in [
            (ExpertView::MarkdownPreview, 0),
            (ExpertView::AgentRender, 1),
        ] {
            assert_eq!(view_index(view), index);
            assert_eq!(view_of(index), view);
        }
        assert_eq!(view_of(2), ExpertView::MarkdownPreview);
    }

    #[test]
    fn expert_source_returns_canonical_source_by_name() {
        let (name, source) = EXPERTS[0];
        assert_eq!(expert_source(name), Some(source));
        assert_eq!(expert_source("不存在的专家"), None);
    }

    #[test]
    fn expert_view_target_file_follows_agent_expert_file_shape() {
        use forge_agents::{Scope, agents_dir};

        let (name, _) = EXPERTS[0];
        let root = std::env::temp_dir();
        for (ix, agent) in AGENTS.iter().enumerate() {
            let def = agent.definition();
            let view = catalog::expert_view(ix, &root, name);
            let dir = agents_dir(def, Scope::User, &root);
            let nested = def.install.expert_file.nested_file;
            if let Some(nested) = nested {
                assert_eq!(view.target_file, dir.join(name).join(nested));
            } else {
                let extension = def.install.expert_file.extension;
                assert_eq!(view.target_file, dir.join(format!("{name}.{extension}")));
            }
        }
    }

    #[test]
    fn seed_selection_is_applied_as_select_event() {
        let list = entries(&[("architect", "架构师"), ("reviewer", "评审")]);
        let state = ExpertsState::initial(&list)
            .apply(ExpertsEvent::Select(Some("reviewer".into())), &list);
        assert_eq!(state.selected.as_deref(), Some("reviewer"));
    }

    fn draft(name: &str) -> ExpertDraft {
        ExpertDraft {
            name: name.to_string(),
            source: format!("---\nname: {name}\ndescription: \n---\n\n"),
            is_new: false,
        }
    }

    #[test]
    fn begin_edit_enters_edit_state_with_source_buffer() {
        let state =
            ExpertsState::initial(&[]).apply(ExpertsEvent::BeginEdit(draft("my-expert")), &[]);
        let editing = state.edit.expect("edit state");
        assert_eq!(editing.name, "my-expert");
        assert!(editing.source.contains("name: my-expert"));
        assert!(!editing.is_new);
    }

    #[test]
    fn update_draft_edits_source_of_the_same_entry() {
        let state =
            ExpertsState::initial(&[]).apply(ExpertsEvent::BeginEdit(draft("my-expert")), &[]);
        let mut changed = draft("my-expert");
        changed.source.push_str("# 正文");
        let state = state.apply(ExpertsEvent::UpdateDraft(changed), &[]);
        assert!(state.edit.expect("edit state").source.ends_with("# 正文"));
    }

    #[test]
    fn update_draft_ignores_other_entries_buffer() {
        let state =
            ExpertsState::initial(&[]).apply(ExpertsEvent::BeginEdit(draft("my-expert")), &[]);
        let state = state.apply(ExpertsEvent::UpdateDraft(draft("other")), &[]);
        assert_eq!(state.edit.expect("edit state").name, "my-expert");
    }

    #[test]
    fn save_and_cancel_edit_leave_edit_state() {
        let state =
            ExpertsState::initial(&[]).apply(ExpertsEvent::BeginEdit(draft("my-expert")), &[]);
        assert!(state.edit.as_ref().is_some_and(|d| d.name == "my-expert"));
        let state = state.apply(ExpertsEvent::Save, &[]);
        assert_eq!(state.edit, None);
        let state =
            ExpertsState::initial(&[]).apply(ExpertsEvent::BeginEdit(draft("my-expert")), &[]);
        let state = state.apply(ExpertsEvent::CancelEdit, &[]);
        assert_eq!(state.edit, None);
    }

    #[test]
    fn toggle_enabled_flips_the_report_word() {
        let state = ExpertsState::initial(&[]).apply(
            ExpertsEvent::ToggleEnabled {
                name: "my-expert".into(),
                enabled: false,
            },
            &[],
        );
        assert_eq!(state.reports[0].text, "已禁用专家 my-expert");
        let state = state.apply(
            ExpertsEvent::ToggleEnabled {
                name: "my-expert".into(),
                enabled: true,
            },
            &[],
        );
        assert_eq!(
            state.reports.last().expect("report").text,
            "已启用专家 my-expert"
        );
    }

    #[test]
    fn pick_agents_toggles_set_membership() {
        let pick = InstallPick {
            name: "my-expert".into(),
            selected: BTreeSet::from([0]),
        };
        let state = ExpertsState {
            install_pick: Some(pick),
            ..ExpertsState::initial(&[])
        };
        let state = state.apply(ExpertsEvent::PickAgents(vec![1, 0]), &[]);
        let pick = state.install_pick.as_ref().expect("pick");
        assert_eq!(pick.selected, BTreeSet::from([1]));
        let state = state.apply(ExpertsEvent::PickAgents(vec![2, 2]), &[]);
        let pick = state.install_pick.as_ref().expect("pick");
        assert_eq!(
            pick.selected,
            BTreeSet::from([1]),
            "重复勾选同一个下标视为取消"
        );
    }

    #[test]
    fn confirm_install_closes_pick_dialog_and_dismiss_reports_clears() {
        let pick = InstallPick {
            name: "my-expert".into(),
            selected: BTreeSet::from([0]),
        };
        let state = ExpertsState {
            install_pick: Some(pick),
            reports: vec![ReportLine {
                ok: true,
                text: "已安装".into(),
            }],
            ..ExpertsState::initial(&[])
        };
        let state = state.apply(ExpertsEvent::ConfirmInstall, &[]);
        assert_eq!(state.install_pick, None);
        let state = state.apply(ExpertsEvent::DismissReports, &[]);
        assert_eq!(state.reports, Vec::new());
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
