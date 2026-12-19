use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use forge_agents::{AGENTS, SKILLS, ViewStatus};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{ActiveTheme as _, IndexPath, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, TestSupportExt as _, Window, div, px,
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

pub const VIEW_OPTIONS: [&str; 3] = ["源文", "Markdown 预览", "Agent 渲染"];

type AgentSelectState = SelectState<Vec<&'static str>>;

#[must_use]
pub fn view_index(view: SkillView) -> usize {
    match view {
        SkillView::Source => 0,
        SkillView::MarkdownPreview => 1,
        SkillView::AgentRender => 2,
    }
}

#[must_use]
pub fn view_of(index: usize) -> SkillView {
    match index {
        1 => SkillView::MarkdownPreview,
        2 => SkillView::AgentRender,
        _ => SkillView::Source,
    }
}

#[must_use]
pub fn note_panel_visible(view: SkillView, note_fields: &[widgets::NoteField]) -> bool {
    view == SkillView::AgentRender && !note_fields.is_empty()
}

#[derive(Clone, Debug, PartialEq)]
pub struct SkillsState {
    pub selected: Option<String>,
    pub query: String,
    pub view: SkillView,
    pub preview_agent_ix: usize,
    pub panel: widgets::FloatingPanelState,
    pub edit: Option<EditDraft>,
    pub install_pick: Option<InstallPick>,
    pub reports: Vec<ReportLine>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EditDraft {
    pub name: String,
    pub files: BTreeMap<PathBuf, String>,
    pub is_new: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InstallPick {
    pub name: String,
    pub selected: BTreeSet<usize>,
}

fn editing_entry_matches(edit: Option<&EditDraft>, name: &str) -> bool {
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
pub enum SkillsEvent {
    Select(Option<String>),
    Query(String),
    SetView(SkillView),
    SetPreviewAgent(usize),
    ToggleNotePanel,
    MoveNotePanel { dx: f32, dy: f32 },
    BeginEdit(EditDraft),
    UpdateDraft(EditDraft),
    Save,
    CancelEdit,
    ToggleEnabled { name: String, enabled: bool },
    PickAgents(Vec<usize>),
    ConfirmInstall,
    DismissReports,
}

impl SkillsState {
    #[must_use]
    pub fn initial(entries: &[Entry]) -> Self {
        Self {
            selected: entries.first().map(|entry| entry.name.clone()),
            query: String::new(),
            view: SkillView::Source,
            preview_agent_ix: 0,
            panel: widgets::FloatingPanelState::docked(),
            edit: None,
            install_pick: None,
            reports: Vec::new(),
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
                        .map(|entry| entry.name.clone());
                }
            }
            SkillsEvent::SetView(view) => state.view = view,
            SkillsEvent::SetPreviewAgent(index) => {
                state.preview_agent_ix = index.min(AGENTS.len().saturating_sub(1));
            }
            SkillsEvent::ToggleNotePanel => state.panel.collapsed = !state.panel.collapsed,
            SkillsEvent::MoveNotePanel { dx, dy } => {
                state.panel.dx = (state.panel.dx - dx).max(0.0);
                state.panel.dy = (state.panel.dy - dy).max(0.0);
            }
            SkillsEvent::BeginEdit(draft) => state.edit = Some(draft),
            SkillsEvent::UpdateDraft(draft) => {
                if editing_entry_matches(state.edit.as_ref(), &draft.name) {
                    state.edit = Some(draft);
                }
            }
            SkillsEvent::Save | SkillsEvent::CancelEdit => state.edit = None,
            SkillsEvent::ToggleEnabled { name, enabled } => {
                state.reports.push(ReportLine {
                    ok: true,
                    text: if enabled {
                        format!("已启用技能 {name}")
                    } else {
                        format!("已禁用技能 {name}")
                    },
                });
            }
            SkillsEvent::PickAgents(indices) => {
                if let Some(pick) = &mut state.install_pick {
                    toggle_pick(pick, &indices);
                }
            }
            SkillsEvent::ConfirmInstall => state.install_pick = None,
            SkillsEvent::DismissReports => state.reports.clear(),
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

pub struct SkillsPage {
    state: SkillsState,
    search: Entity<InputState>,
    agent_select: Entity<AgentSelectState>,
    panel_ctl: widgets::FloatingPanelCtl,
    panel_drag: Option<(f32, f32)>,
    panel_moved: f32,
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
        let agent_select = cx.new(|cx| {
            SelectState::new(
                catalog::agent_display_names(),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        cx.subscribe_in(&agent_select, window, SkillsPage::on_agent_confirmed)
            .detach();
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
            agent_select,
            panel_ctl: widgets::FloatingPanelCtl::default(),
            panel_drag: None,
            panel_moved: 0.0,
            _search_events: search_events,
        }
    })
}

fn skill_badges(root: &Path, name: &str) -> Vec<widgets::InstallBadge> {
    AGENTS
        .iter()
        .map(|agent| {
            let definition = agent.definition();
            widgets::InstallBadge {
                agent: definition.identity.display_name,
                installed: catalog::skill_installed(definition, root, name),
            }
        })
        .collect()
}

fn skill_source(name: &str) -> Option<&'static str> {
    SKILLS
        .iter()
        .find(|(skill, _)| *skill == name)
        .map(|(_, source)| *source)
}

fn agent_render_block(cx: &App, view: &forge_agents::SkillView) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    match &view.status {
        ViewStatus::Unavailable(reason) => widgets::mono_text_block(cx, reason).into_any_element(),
        ViewStatus::Ready => v_flex()
            .children(view.files.iter().map(|file| {
                v_flex()
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_size(px(11.5))
                            .text_color(muted)
                            .px(px(16.))
                            .py(px(6.))
                            .child(file.rel_path.clone()),
                    )
                    .child(widgets::mono_text_lines(cx, &file.text))
            }))
            .into_any_element(),
    }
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
        .child(widgets::pill(cx, widgets::PillVariant::Default, "内置"))
        .into_any_element()
}

impl SkillsPage {
    fn render_toolbar(
        &mut self,
        view: SkillView,
        target_dir: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let border = theme.border;
        let mono = theme.mono_font_family.clone();
        let muted = theme.muted_foreground;
        let segments = h_flex()
            .gap_2()
            .child(
                widgets::segmented(
                    "skills-view-seg",
                    &VIEW_OPTIONS,
                    view_index(view),
                    cx.listener(|page, index: &usize, _, cx| {
                        page.state = page
                            .state
                            .clone()
                            .apply(SkillsEvent::SetView(view_of(*index)), &catalog::skills());
                        cx.notify();
                    }),
                )
                .into_any_element(),
            )
            .when(view == SkillView::AgentRender, |row| {
                row.child(
                    Select::new(&self.agent_select)
                        .id("skills-agent-select")
                        .small(),
                )
            });
        h_flex()
            .flex_shrink_0()
            .px(px(16.))
            .py(px(8.))
            .gap_2()
            .justify_between()
            .border_b_1()
            .border_color(border)
            .child(segments.flex_shrink_0())
            .when_some(target_dir, |row, dir| {
                row.child(
                    div()
                        .min_w_0()
                        .flex_shrink_1()
                        .font_family(mono)
                        .text_size(px(11.5))
                        .text_color(muted)
                        .text_ellipsis()
                        .child(dir),
                )
            })
            .into_any_element()
    }

    #[must_use]
    pub fn state(&self) -> &SkillsState {
        &self.state
    }

    #[must_use]
    pub fn note_panel_visible(&self) -> bool {
        note_panel_visible(self.state.view, &self.note_fields())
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
                .apply(SkillsEvent::SetPreviewAgent(ix), &catalog::skills());
            cx.notify();
        }
    }

    pub fn select(&mut self, name: &str, cx: &mut Context<Self>) {
        self.state = self.state.clone().apply(
            SkillsEvent::Select(Some(name.to_string())),
            &catalog::skills(),
        );
        cx.notify();
    }

    fn panel_down_listener(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
                .apply(SkillsEvent::MoveNotePanel { dx, dy }, &catalog::skills());
            page.panel_drag = Some((event.position.x.as_f32(), event.position.y.as_f32()));
            page.panel_moved += dx.abs() + dy.abs();
            cx.notify();
        });
        let on_up = Self::panel_up_listener(cx);
        widgets::floating_note_panel(
            cx,
            window.viewport_size().width,
            "落盘差异说明",
            &self.note_fields(),
            self.state.panel,
            &self.panel_ctl,
            widgets::FloatingPanelHandlers {
                on_down: Box::new(on_down),
                on_move: Box::new(on_move),
                on_up: Box::new(on_up),
            },
        )
    }

    fn note_fields(&self) -> Vec<widgets::NoteField> {
        let Some(name) = self.state.selected.as_deref() else {
            return Vec::new();
        };
        let view = catalog::skill_view(self.state.preview_agent_ix, &catalog::user_root(), name);
        catalog::skill_note_fields(&view)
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
                    .apply(SkillsEvent::ToggleNotePanel, &catalog::skills());
            }
            cx.notify();
        })
    }

    fn render_list(&mut self, root: &Path, cx: &mut Context<Self>) -> AnyElement {
        let entries = catalog::skills();
        let visible: Vec<&Entry> = self.state.visible(&entries);
        let selected = self.state.selected.clone();
        let cards: Vec<AnyElement> = visible
            .into_iter()
            .enumerate()
            .map(|(ix, entry)| {
                let name = entry.name.clone();
                let name_for_select = name.clone();
                let badges = skill_badges(root, &name);
                let active = selected.as_deref() == Some(name.as_str());
                widgets::entry_card(
                    cx,
                    widgets::EntryCard {
                        index: ix,
                        active,
                        name: &name,
                        description: &entry.description,
                        builtin: entry.origin == catalog::Origin::Builtin,
                        badges: &badges,
                    },
                    cx.listener(move |page, _, _, cx| {
                        page.state = page.state.clone().apply(
                            SkillsEvent::Select(Some(name_for_select.clone())),
                            &catalog::skills(),
                        );
                        cx.notify();
                    }),
                )
                .into_any_element()
            })
            .collect();
        v_flex()
            .id("skill-list")
            .size_full()
            .overflow_y_scroll()
            .py(px(6.))
            .children(cards)
            .into_any_element()
    }

    fn with_panel_tracking(container: Div, cx: &mut Context<Self>) -> Div {
        let on_move = cx.listener(|page, event: &MouseMoveEvent, _, cx| {
            let Some((last_x, last_y)) = page.panel_drag else {
                return;
            };
            let dx = event.position.x.as_f32() - last_x;
            let dy = event.position.y.as_f32() - last_y;
            page.state = page
                .state
                .clone()
                .apply(SkillsEvent::MoveNotePanel { dx, dy }, &catalog::skills());
            page.panel_drag = Some((event.position.x.as_f32(), event.position.y.as_f32()));
            page.panel_moved += dx.abs() + dy.abs();
            cx.notify();
        });
        let on_up = Self::panel_up_listener(cx);
        container
            .on_mouse_move(on_move)
            .on_mouse_up(MouseButton::Left, on_up)
    }

    fn render_detail(
        &mut self,
        root: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Option<AnyElement>) {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let border = theme.border;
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
                            .child("请选择一个技能"),
                    )
                    .into_any_element(),
                None,
            );
        };
        let badges = skill_badges(root, &name);
        let head = detail_head(cx, &name, &badges);
        let files = vec![widgets::FileNode {
            name: "SKILL.md",
            depth: 0,
        }];
        let view = self.state.view;
        let preview_agent_ix = self.state.preview_agent_ix;
        let skill_view = catalog::skill_view(preview_agent_ix, root, &name);
        let target_dir =
            (view == SkillView::AgentRender).then(|| skill_view.target_dir.display().to_string());
        let toolbar = self.render_toolbar(view, target_dir, cx);
        let tree = widgets::file_list(cx, "", &files, Some("SKILL.md"), |_, _, _| {});
        let source = skill_source(&name).unwrap_or("");
        let note_fields = catalog::skill_note_fields(&skill_view);
        let show_panel = note_panel_visible(view, &note_fields);
        let content = match view {
            SkillView::Source => widgets::mono_text_block(cx, source).into_any_element(),
            SkillView::MarkdownPreview => widgets::markdown_block(cx, source),
            SkillView::AgentRender => agent_render_block(cx, &skill_view),
        };
        let detail = v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(head)
            .child(toolbar)
            .child(
                div().relative().flex_1().min_h_0().child(
                    h_resizable("skills-tree-split")
                        .child(
                            resizable_panel()
                                .size(px(150.))
                                .size_range(px(100.)..px(f32::MAX))
                                .self_stretch()
                                .child(
                                    v_flex()
                                        .id("skill-tree")
                                        .test_support()
                                        .size_full()
                                        .overflow_y_scroll()
                                        .px_2()
                                        .py_1()
                                        .border_r_1()
                                        .border_color(border)
                                        .child(tree),
                                ),
                        )
                        .child(
                            resizable_panel().self_stretch().child(
                                div()
                                    .id("skill-content")
                                    .test_support()
                                    .size_full()
                                    .min_w_0()
                                    .overflow_y_scroll()
                                    .child(content),
                            ),
                        ),
                ),
            );
        let panel = show_panel.then(|| self.panel_down_listener(window, cx));
        (
            Self::with_panel_tracking(detail, cx).into_any_element(),
            panel,
        )
    }
}

impl Render for SkillsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let entries = catalog::skills();
        let count = format!("{} 项", self.state.visible(&entries).len());
        let root = catalog::user_root();
        let list = self.render_list(&root, cx);
        let (detail, panel) = self.render_detail(&root, window, cx);
        let search = widgets::search_input(&self.search, 170.);
        let header = widgets::page_header(cx, "技能", &count, search.into_any_element());
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(header)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div().flex_1().min_h_0().child(
                            h_resizable("skills-split")
                                .child(
                                    resizable_panel()
                                        .size(px(285.))
                                        .flex_none()
                                        .self_stretch()
                                        .child(list),
                                )
                                .child(resizable_panel().self_stretch().child(detail)),
                        ),
                    )
                    .children(panel),
            )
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
    fn initial_docks_note_panel_expanded_at_corner() {
        let state = SkillsState::initial(&[]);
        assert!(!state.panel.collapsed);
        assert_eq!(state.panel.dx, 16.0);
        assert_eq!(state.panel.dy, 16.0);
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
            .map(|entry| entry.name.as_str())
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
    fn initial_preview_agent_is_first() {
        let state = SkillsState::initial(&entries(&[("a", "甲")]));
        assert_eq!(state.preview_agent_ix, 0);
    }

    #[test]
    fn set_preview_agent_records_index() {
        let state = SkillsState::initial(&[]).apply(SkillsEvent::SetPreviewAgent(1), &[]);
        assert_eq!(state.preview_agent_ix, 1);
    }

    #[test]
    fn set_preview_agent_clamps_beyond_agents() {
        let state = SkillsState::initial(&[]).apply(SkillsEvent::SetPreviewAgent(99), &[]);
        assert_eq!(state.preview_agent_ix, AGENTS.len() - 1);
    }

    #[test]
    fn toggle_note_panel_flips_collapsed() {
        let state = SkillsState::initial(&[]);
        let state = apply(&state, SkillsEvent::ToggleNotePanel, &[]);
        assert!(state.panel.collapsed);
        let state = apply(&state, SkillsEvent::ToggleNotePanel, &[]);
        assert!(!state.panel.collapsed);
    }

    #[test]
    fn move_note_panel_shifts_corner_offsets() {
        let state = SkillsState::initial(&[]).apply(
            SkillsEvent::MoveNotePanel {
                dx: -24.0,
                dy: -10.0,
            },
            &[],
        );
        assert_eq!(state.panel.dx, 40.0);
        assert_eq!(state.panel.dy, 26.0);
    }

    #[test]
    fn move_note_panel_clamps_at_zero() {
        let state = SkillsState::initial(&[]).apply(
            SkillsEvent::MoveNotePanel {
                dx: f32::MAX,
                dy: f32::MAX,
            },
            &[],
        );
        assert_eq!(state.panel.dx, 0.0);
        assert_eq!(state.panel.dy, 0.0);
    }

    #[test]
    fn note_panel_visible_tracks_view_and_fields() {
        let fields = vec![widgets::NoteField {
            name: "agents/openai.yaml".into(),
            text: "追加".into(),
        }];
        assert!(note_panel_visible(SkillView::AgentRender, &fields));
        assert!(!note_panel_visible(SkillView::AgentRender, &[]));
        assert!(!note_panel_visible(SkillView::Source, &fields));
        assert!(!note_panel_visible(SkillView::MarkdownPreview, &fields));
    }

    #[test]
    fn view_index_and_of_roundtrip() {
        for (view, index) in [
            (SkillView::Source, 0),
            (SkillView::MarkdownPreview, 1),
            (SkillView::AgentRender, 2),
        ] {
            assert_eq!(view_index(view), index);
            assert_eq!(view_of(index), view);
        }
        assert_eq!(view_of(3), SkillView::Source);
    }

    #[test]
    fn seed_selection_is_applied_as_select_event() {
        let list = entries(&[("a", "甲"), ("b", "乙")]);
        let state = SkillsState::initial(&list).apply(SkillsEvent::Select(Some("b".into())), &list);
        assert_eq!(state.selected.as_deref(), Some("b"));
    }

    fn draft(name: &str) -> EditDraft {
        let mut files = BTreeMap::new();
        files.insert(
            PathBuf::from("SKILL.md"),
            format!("---\nname: {name}\n---\n"),
        );
        EditDraft {
            name: name.to_string(),
            files,
            is_new: false,
        }
    }

    #[test]
    fn begin_edit_enters_edit_state_with_buffer() {
        let state = SkillsState::initial(&[]).apply(SkillsEvent::BeginEdit(draft("my-skill")), &[]);
        let editing = state.edit.expect("edit state");
        assert_eq!(editing.name, "my-skill");
        assert!(editing.files.contains_key(Path::new("SKILL.md")));
        assert!(!editing.is_new);
    }

    #[test]
    fn update_draft_edits_buffer_of_the_same_entry() {
        let state = SkillsState::initial(&[]).apply(SkillsEvent::BeginEdit(draft("my-skill")), &[]);
        let mut changed = draft("my-skill");
        changed
            .files
            .insert(PathBuf::from("refs/notes.md"), "# 补充".into());
        let state = state.apply(SkillsEvent::UpdateDraft(changed), &[]);
        let editing = state.edit.expect("edit state");
        assert!(editing.files.contains_key(Path::new("refs/notes.md")));
    }

    #[test]
    fn update_draft_ignores_other_entries_buffer() {
        let state = SkillsState::initial(&[]).apply(SkillsEvent::BeginEdit(draft("my-skill")), &[]);
        let state = state.apply(SkillsEvent::UpdateDraft(draft("other")), &[]);
        assert_eq!(state.edit.expect("edit state").name, "my-skill");
    }

    #[test]
    fn save_and_cancel_edit_leave_edit_state() {
        let state = SkillsState::initial(&[]).apply(SkillsEvent::BeginEdit(draft("my-skill")), &[]);
        assert!(state.edit.as_ref().is_some_and(|d| d.name == "my-skill"));
        let state = state.apply(SkillsEvent::Save, &[]);
        assert_eq!(state.edit, None);
        let state = SkillsState::initial(&[]).apply(SkillsEvent::BeginEdit(draft("my-skill")), &[]);
        let state = state.apply(SkillsEvent::CancelEdit, &[]);
        assert_eq!(state.edit, None);
    }

    #[test]
    fn toggle_enabled_flips_the_report_word() {
        let state = SkillsState::initial(&[]).apply(
            SkillsEvent::ToggleEnabled {
                name: "my-skill".into(),
                enabled: false,
            },
            &[],
        );
        assert_eq!(state.reports.len(), 1);
        assert_eq!(state.reports[0].text, "已禁用技能 my-skill");
        let state = state.apply(
            SkillsEvent::ToggleEnabled {
                name: "my-skill".into(),
                enabled: true,
            },
            &[],
        );
        assert_eq!(
            state.reports.last().expect("report").text,
            "已启用技能 my-skill"
        );
    }

    #[test]
    fn pick_agents_toggles_set_membership() {
        let pick = InstallPick {
            name: "my-skill".into(),
            selected: BTreeSet::from([0]),
        };
        let state = SkillsState::initial(&[]).apply(SkillsEvent::BeginEdit(draft("my-skill")), &[]);
        let state = SkillsState {
            install_pick: Some(pick),
            ..state
        };
        let state = state.apply(SkillsEvent::PickAgents(vec![1, 0]), &[]);
        let pick = state.install_pick.as_ref().expect("pick");
        assert_eq!(pick.selected, BTreeSet::from([1]));
        let state = state.apply(SkillsEvent::PickAgents(vec![2, 2]), &[]);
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
            name: "my-skill".into(),
            selected: BTreeSet::from([0]),
        };
        let state = SkillsState {
            install_pick: Some(pick),
            reports: vec![ReportLine {
                ok: true,
                text: "已安装".into(),
            }],
            ..SkillsState::initial(&[])
        };
        let state = state.apply(SkillsEvent::ConfirmInstall, &[]);
        assert_eq!(state.install_pick, None);
        let state = state.apply(SkillsEvent::DismissReports, &[]);
        assert_eq!(state.reports, Vec::new());
    }

    #[test]
    fn skill_source_returns_canonical_source_by_name() {
        let (name, source) = SKILLS[0];
        assert_eq!(skill_source(name), Some(source));
        assert_eq!(skill_source("不存在的技能"), None);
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
