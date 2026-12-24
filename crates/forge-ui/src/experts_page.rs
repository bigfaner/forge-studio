use std::collections::BTreeSet;
use std::path::Path;

use chrono::Utc;
use forge_agents::capabilities::{self, CapabilityKind};
use forge_agents::install::{AssetEnv, ExpertRef, install_expert};
use forge_agents::{AGENTS, EXPERTS, Scope, ViewStatus, agents_dir};
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IndexPath, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _,
    Render, SharedString, Styled, Subscription, TestSupportExt as _, Window, div, px,
};

use crate::catalog::{self, Entry};
use crate::common::widgets::{self, ReportLine};
use crate::pages::{NavEvent, PageSeed};
use crate::skills_page::{default_install_selection, installed_agents, pending_uninstall_agents};
use crate::skills_page::{draft_template, valid_draft_name, with_frontmatter_name};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExpertView {
    MarkdownPreview,
    AgentRender,
}

pub const VIEW_OPTIONS: [&str; 2] = ["Markdown 预览", "Agent 产物"];
pub const EDIT_VIEW_OPTIONS: [&str; 2] = ["源文", "Markdown 预览"];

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
    pub delete_pick: Option<String>,
    pub reports: Vec<ReportLine>,
    pub busy: bool,
    pub save_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExpertDraft {
    pub name: String,
    pub source: String,
    pub is_new: bool,
}

impl ExpertDraft {
    #[must_use]
    pub fn new_draft(name: &str) -> Self {
        Self {
            name: name.to_string(),
            source: draft_template(name),
            is_new: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickMode {
    Install,
    Uninstall,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InstallPick {
    pub name: String,
    pub mode: PickMode,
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

#[derive(Clone, Debug)]
pub enum WriteJob {
    InstallBuiltin {
        name: String,
        agents: Vec<usize>,
    },
    InstallCustom {
        name: String,
        agents: Vec<usize>,
    },
    Uninstall {
        name: String,
        agents: Vec<usize>,
    },
    Delete {
        name: String,
        agents: Vec<usize>,
    },
    Save {
        name: String,
        source: String,
        is_new: bool,
    },
    SetEnabled {
        name: String,
        enabled: bool,
    },
}

#[derive(Clone, Debug)]
pub enum WriteOutcome {
    Installed(Vec<ReportLine>),
    Saved { name: String },
    SaveFailed { name: String, reason: String },
    Toggled { name: String, enabled: bool },
    ToggleFailed { reason: String },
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
    SaveFailed(String),
    CancelEdit,
    SetDraftName(String),
    SetDraftSource(String),
    ToggleEnabled { name: String, enabled: bool },
    PickAgents(Vec<usize>),
    ConfirmInstall,
    BeginDelete(String),
    CancelDelete,
    ConfirmDelete,
    SetBusy(bool),
    AppendReports(Vec<ReportLine>),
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
            delete_pick: None,
            reports: Vec::new(),
            busy: false,
            save_error: None,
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
            ExpertsEvent::BeginEdit(draft) => {
                state.edit = Some(draft);
                state.save_error = None;
            }
            ExpertsEvent::UpdateDraft(draft) => {
                if editing_entry_matches(state.edit.as_ref(), &draft.name) {
                    state.edit = Some(draft);
                }
            }
            ExpertsEvent::Save | ExpertsEvent::CancelEdit => {
                state.edit = None;
                state.save_error = None;
            }
            ExpertsEvent::SaveFailed(reason) => state.save_error = Some(reason),
            ExpertsEvent::SetDraftName(name) => {
                if let Some(edit) = &mut state.edit
                    && edit.is_new
                {
                    edit.name.clone_from(&name);
                    edit.source = if edit.source.is_empty() {
                        draft_template(&name)
                    } else {
                        with_frontmatter_name(&edit.source, &name)
                    };
                }
            }
            ExpertsEvent::SetDraftSource(source) => {
                if let Some(edit) = &mut state.edit {
                    edit.source = source;
                }
            }
            ExpertsEvent::ToggleEnabled { .. } => {}
            ExpertsEvent::PickAgents(indices) => {
                if let Some(pick) = &mut state.install_pick {
                    toggle_pick(pick, &indices);
                }
            }
            ExpertsEvent::ConfirmInstall => {
                state.install_pick = None;
                state.busy = true;
            }
            ExpertsEvent::BeginDelete(name) => state.delete_pick = Some(name),
            ExpertsEvent::CancelDelete => state.delete_pick = None,
            ExpertsEvent::ConfirmDelete => {
                state.delete_pick = None;
                state.busy = true;
            }
            ExpertsEvent::SetBusy(busy) => state.busy = busy,
            ExpertsEvent::AppendReports(lines) => state.reports.extend(lines),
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
    name_input: Entity<InputState>,
    source_area: Entity<TextareaState>,
    agent_select: Entity<AgentSelectState>,
    panel_ctl: widgets::FloatingPanelCtl,
    panel_drag: Option<(f32, f32)>,
    panel_moved: f32,
    import_dialog: Option<Entity<widgets::ImportDialogState>>,
    _search_events: Subscription,
    _name_events: Subscription,
    _source_events: Subscription,
}

impl std::fmt::Debug for ExpertsPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExpertsPage")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<NavEvent> for ExpertsPage {}

impl EventEmitter<crate::shell_counts::ShellStatus> for ExpertsPage {}

pub fn build<W: 'static>(
    window: &mut Window,
    cx: &mut Context<W>,
    seed: &PageSeed,
) -> Entity<ExpertsPage> {
    let entries = catalog::experts();
    let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索专家…"));
    let name_input =
        cx.new(|cx| InputState::new(window, cx).placeholder("专家标识（小写字母、数字、连字符）"));
    let source_area = cx.new(|cx| TextareaState::new(window, cx).rows(18));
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
        let name_events = cx.subscribe(
            &name_input,
            |page, _, event: &InputEvent, cx: &mut Context<ExpertsPage>| {
                if matches!(event, InputEvent::Change) {
                    let name = page.name_input.read(cx).value().to_string();
                    page.state = page
                        .state
                        .clone()
                        .apply(ExpertsEvent::SetDraftName(name), &catalog::experts());
                    cx.notify();
                }
            },
        );
        let source_events = cx.subscribe(
            &source_area,
            |page, _, event: &InputEvent, cx: &mut Context<ExpertsPage>| {
                if matches!(event, InputEvent::Change) {
                    let source = page.source_area.read(cx).value().to_string();
                    page.state = page
                        .state
                        .clone()
                        .apply(ExpertsEvent::SetDraftSource(source), &catalog::experts());
                    cx.notify();
                }
            },
        );
        ExpertsPage {
            state,
            search,
            name_input,
            source_area,
            agent_select,
            panel_ctl: widgets::FloatingPanelCtl::default(),
            panel_drag: None,
            panel_moved: 0.0,
            import_dialog: None,
            _search_events: search_events,
            _name_events: name_events,
            _source_events: source_events,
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

#[must_use]
fn expert_render_source(name: &str, builtin: bool) -> String {
    if builtin {
        return expert_source(name).unwrap_or("").to_string();
    }
    capabilities::read_expert(&catalog::forge_home(), name).unwrap_or_default()
}

fn expert_target_file(
    definition: &forge_agents::AgentDefinition,
    scope: &Path,
    name: &str,
) -> std::path::PathBuf {
    let dir = agents_dir(definition, Scope::User, scope);
    let file = &definition.install.expert_file;
    file.nested_file.map_or_else(
        || dir.join(format!("{name}.{}", file.extension)),
        |nested| dir.join(name).join(nested),
    )
}

fn expert_agent_render_parts(
    view: &forge_agents::ExpertView,
) -> (Option<String>, Vec<(String, String)>) {
    let path = view.target_file.display().to_string();
    let artifact = match &view.status {
        ViewStatus::Unavailable(reason) => reason.clone(),
        ViewStatus::Ready => view.artifact_text.clone(),
    };
    (None, vec![(path, artifact)])
}
#[must_use]
pub fn enabled_message(enabled: bool) -> &'static str {
    if enabled { "已启用" } else { "已禁用" }
}

#[must_use]
pub fn saved_message() -> &'static str {
    "已保存"
}

fn toggle_enabled_action(
    page: Entity<ExpertsPage>,
    name: String,
) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    move |checked: &bool, window, cx: &mut App| {
        page.update(cx, |_, cx| {
            ExpertsPage::toggle_enabled(&name, *checked, window, cx);
        });
    }
}

fn pick_agent_action(
    page: &gpui_kit::WeakEntity<ExpertsPage>,
    ix: usize,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + Clone + 'static {
    let page = page.clone();
    move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
        page.update(cx, |page, cx| page.pick_agent(ix, cx)).ok();
    }
}

impl ExpertsPage {
    fn render_toolbar(&mut self, view: ExpertView, cx: &mut Context<Self>) -> AnyElement {
        let leading = (view == ExpertView::AgentRender).then(|| {
            widgets::agent_select(cx, &self.agent_select, "experts-agent-select").into_any_element()
        });
        widgets::view_toolbar(
            cx,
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
            leading,
            None,
        )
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

    pub fn select(&mut self, name: &str, cx: &mut Context<Self>) {
        self.state = self.state.clone().apply(
            ExpertsEvent::Select(Some(name.to_string())),
            &catalog::experts(),
        );
        cx.notify();
    }

    fn sync_edit_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.state.edit.clone() else {
            return;
        };
        self.name_input.update(cx, |input, cx| {
            input.set_value(edit.name.as_str(), window, cx);
        });
        self.source_area.update(cx, |area, cx| {
            area.set_value(edit.source.as_str(), window, cx);
        });
    }

    pub fn begin_edit(&mut self, draft: ExpertDraft, window: &mut Window, cx: &mut Context<Self>) {
        self.state = self
            .state
            .clone()
            .apply(ExpertsEvent::BeginEdit(draft), &catalog::experts());
        self.sync_edit_inputs(window, cx);
        cx.notify();
    }

    fn begin_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_edit(ExpertDraft::new_draft(""), window, cx);
    }

    pub fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        self.state = self
            .state
            .clone()
            .apply(ExpertsEvent::CancelEdit, &catalog::experts());
        cx.notify();
    }

    fn save_edit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.state.edit.clone() else {
            return;
        };
        Self::spawn_write(
            WriteJob::Save {
                name: edit.name,
                source: edit.source,
                is_new: edit.is_new,
            },
            cx,
        );
    }

    fn toggle_enabled(name: &str, enabled: bool, _window: &mut Window, cx: &mut Context<Self>) {
        Self::spawn_write(
            WriteJob::SetEnabled {
                name: name.to_string(),
                enabled,
            },
            cx,
        );
    }

    #[expect(
        clippy::too_many_lines,
        reason = "删除确认对话框的落点行、文案与确认动作一体成形，拆分会散落上下文"
    )]
    fn open_delete_dialog(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.busy {
            return;
        }
        let Some(entry) = catalog::experts()
            .iter()
            .find(|entry| entry.name == name)
            .cloned()
        else {
            return;
        };
        self.state = self.state.clone().apply(
            ExpertsEvent::BeginDelete(name.to_string()),
            &catalog::experts(),
        );
        cx.notify();
        let page = cx.entity().downgrade();
        let scope = catalog::user_root();
        let agents = catalog::agent_display_names();
        let installed = installed_agents(&entry);
        let count = installed.len();
        let label = if count > 0 {
            format!("删除并卸载 ({count})")
        } else {
            "删除".to_string()
        };
        let border = cx.theme().border;
        let mono = cx.theme().mono_font_family.clone();
        let muted = cx.theme().muted_foreground;
        let name = name.to_string();
        let entry_name = entry.name.clone();
        window.open_dialog(cx, move |dialog, _, cx: &mut App| {
            let rows: Vec<AnyElement> = installed
                .iter()
                .map(|&ix| {
                    let definition = AGENTS[ix].definition();
                    let path = expert_target_file(definition, &scope, &entry_name);
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_2()
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(border)
                        .child(widgets::pill(cx, widgets::PillVariant::Default, agents[ix]))
                        .child(
                            div()
                                .min_w_0()
                                .font_family(mono.clone())
                                .text_size(px(11.5))
                                .text_ellipsis()
                                .child(path.display().to_string()),
                        )
                        .into_any_element()
                })
                .collect();
            dialog
                .w(px(560.))
                .title(format!("删除「{name}」"))
                .child(
                    v_flex()
                        .p_4()
                        .gap_2()
                        .child(div().text_size(px(12.)).child("将删除正本（单文件专家）。"))
                        .when(!rows.is_empty(), |block| {
                            block
                                .child(
                                    div().text_size(px(12.)).child(
                                        "将从以下 Agent 级联卸载（只卸技能/专家资产，不动 MCP、hooks、托管块）：",
                                    ),
                                )
                                .children(rows)
                        })
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(muted)
                                .child(
                                    "删除后正本与各 Agent 落点一并移除，不可撤销；落点删除前不做备份。",
                                ),
                        ),
                )
                .footer(widgets::dialog_footer_buttons(
                    "expert-delete-cancel",
                    "expert-delete-confirm",
                    label.clone(),
                    Button::danger,
                    {
                        let page = page.clone();
                        let name = std::rc::Rc::new(name.clone());
                        let installed = std::rc::Rc::new(installed.clone());
                        move |_, _, cx| {
                            run_confirm_delete(&page, (*name).clone(), (*installed).clone(), cx);
                        }
                    },
                ))
                .on_ok({
                    let page = page.clone();
                    let name = std::rc::Rc::new(name.clone());
                    let installed = std::rc::Rc::new(installed.clone());
                    move |_, _, cx| {
                        run_confirm_delete(&page, (*name).clone(), (*installed).clone(), cx);
                        true
                    }
                })
        });
    }

    #[expect(
        clippy::too_many_lines,
        reason = "安装对话框的逐 Agent 复选行、禁用说明与确认动作一体成形，拆分会散落上下文"
    )]
    fn open_install_dialog(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.busy {
            return;
        }
        let Some(entry) = catalog::experts()
            .iter()
            .find(|entry| entry.name == name)
            .cloned()
        else {
            return;
        };
        let uninstalling = !pending_uninstall_agents(&entry).is_empty();
        let mode = if uninstalling {
            PickMode::Uninstall
        } else {
            PickMode::Install
        };
        let default_selected = if uninstalling {
            installed_agents(&entry).into_iter().collect()
        } else {
            default_install_selection(&entry)
        };
        let builtin = entry.origin == catalog::Origin::Builtin;
        let name = name.to_string();
        self.state.install_pick = Some(InstallPick {
            name: name.clone(),
            mode,
            selected: default_selected,
        });
        cx.notify();
        let page = cx.entity().downgrade();
        let agents = catalog::agent_display_names();
        let statuses: Vec<widgets::EntryStatus> =
            entry.statuses.iter().map(|&status| status.into()).collect();
        let enabled = entry.enabled || builtin || uninstalling;
        let border = cx.theme().border;
        window.open_dialog(cx, move |dialog, _, cx: &mut App| {
            let selected_count = page.upgrade().map_or(0, |page| {
                page.read(cx)
                    .state
                    .install_pick
                    .as_ref()
                    .map_or(0, |pick| pick.selected.len())
            });
            let verb = if mode == PickMode::Uninstall {
                "执行卸载"
            } else {
                "立即安装"
            };
            let label = format!("{verb} ({selected_count})");
            let ok_id = if mode == PickMode::Uninstall {
                "expert-install-uninstall"
            } else {
                "expert-install-confirm"
            };
            let mut body = v_flex().p_4().gap_2();
            if enabled {
                body = body.child(
                    div()
                        .text_size(px(12.))
                        .child(if mode == PickMode::Uninstall {
                            "勾选要卸载的目标 Agent（用户级落点）："
                        } else {
                            "勾选要安装的目标 Agent（用户级全局落点）："
                        }),
                );
            } else {
                body = body.child(widgets::warning_alert(
                    "expert-install-disabled",
                    "该条目已禁用，启用后才能安装",
                ));
            }
            for (ix, &agent) in agents.iter().enumerate() {
                let checked = page.upgrade().and_then(|page| {
                    page.read(cx)
                        .state
                        .install_pick
                        .as_ref()
                        .map(|pick| pick.selected.contains(&ix))
                });
                body = body.child(widgets::install_pick_row(
                    "expert",
                    ix,
                    agent,
                    enabled,
                    checked.unwrap_or(false),
                    statuses.get(ix).copied(),
                    border,
                    pick_agent_action(&page, ix),
                    cx,
                ));
            }
            dialog
                .w(px(560.))
                .title(format!(
                    "{}「{name}」到 Agent",
                    if mode == PickMode::Uninstall {
                        "卸载"
                    } else {
                        "安装"
                    }
                ))
                .child(body)
                .footer(widgets::dialog_footer_buttons(
                    "expert-install-cancel",
                    ok_id,
                    label.clone(),
                    move |button| {
                        button
                            .primary()
                            .label(label.clone())
                            .disabled(!enabled || selected_count == 0)
                    },
                    {
                        let page = page.clone();
                        move |_, _, cx| {
                            page.update(cx, |page, cx| page.run_install_pick(builtin, cx))
                                .ok();
                        }
                    },
                ))
                .on_ok({
                    let page = page.clone();
                    move |_, _, cx| {
                        page.update(cx, |page, cx| page.run_install_pick(builtin, cx))
                            .ok();
                        true
                    }
                })
        });
    }

    fn pick_agent(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.state = self
            .state
            .clone()
            .apply(ExpertsEvent::PickAgents(vec![ix]), &catalog::experts());
        cx.notify();
    }

    fn run_install_pick(&mut self, builtin: bool, cx: &mut Context<Self>) {
        let Some(pick) = self.state.install_pick.clone() else {
            return;
        };
        let job = match pick.mode {
            PickMode::Install => {
                if builtin {
                    WriteJob::InstallBuiltin {
                        name: pick.name,
                        agents: pick.selected.into_iter().collect(),
                    }
                } else {
                    WriteJob::InstallCustom {
                        name: pick.name,
                        agents: pick.selected.into_iter().collect(),
                    }
                }
            }
            PickMode::Uninstall => WriteJob::Uninstall {
                name: pick.name,
                agents: pick.selected.into_iter().collect(),
            },
        };
        self.run_write(job, cx);
    }

    fn confirm_delete(&mut self, name: String, agents: Vec<usize>, cx: &mut Context<Self>) {
        self.run_write(WriteJob::Delete { name, agents }, cx);
    }

    fn open_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.busy {
            return;
        }
        let options = widgets::ImportDialogOptions {
            page: widgets::ImportPage::Experts,
            id_prefix: "expert-import",
            title: "导入专家",
            hint: "专家取其中唯一的 .md 文件名",
            preview: catalog::import::preview_adapter(),
        };
        let state = widgets::ImportDialogState::new(options.clone(), window, cx);
        self.import_dialog = Some(state.clone());
        cx.notify();
        let page = cx.entity().downgrade();
        let on_confirm: widgets::ImportConfirm = std::sync::Arc::new(move |spec, _, cx| {
            page.update(cx, |page, cx| page.run_import(spec, cx)).ok();
        });
        widgets::open_import_dialog(&options, state, on_confirm, window, cx);
    }

    pub fn run_import(&mut self, spec: widgets::ImportSpec, cx: &mut Context<Self>) {
        if self.state.busy {
            return;
        }
        self.state = self
            .state
            .clone()
            .apply(ExpertsEvent::SetBusy(true), &catalog::experts());
        if let Some(dialog) = &self.import_dialog {
            dialog.update(cx, |dialog, cx| dialog.set_busy(true, cx));
        }
        cx.notify();
        let dialog = self.import_dialog.clone();
        cx.spawn(async move |page, cx| {
            let outcome = cx
                .background_spawn(async move {
                    catalog::import::run_blocking(CapabilityKind::Expert, &spec)
                })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                page.state = page
                    .state
                    .clone()
                    .apply(ExpertsEvent::SetBusy(false), &catalog::experts());
                let Some(dialog) = dialog else {
                    return;
                };
                let attempted = dialog.read(cx).preview_name();
                match outcome {
                    Ok(imported) => {
                        window.close_dialog(cx);
                        page.import_dialog = None;
                        window.push_notification(
                            Notification::success(format!("已导入专家 {}", imported.name)),
                            cx,
                        );
                    }
                    Err(error) => dialog.update(cx, |dialog, cx| {
                        dialog.set_busy(false, cx);
                        dialog.set_error(
                            Some(catalog::import::error_message(&error, attempted.as_deref())),
                            cx,
                        );
                    }),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn run_write(&mut self, job: WriteJob, cx: &mut Context<Self>) {
        let event = match &job {
            WriteJob::Delete { .. } => ExpertsEvent::ConfirmDelete,
            _ => ExpertsEvent::ConfirmInstall,
        };
        self.state = self.state.clone().apply(event, &catalog::experts());
        cx.notify();
        Self::spawn_write(job, cx);
    }

    fn spawn_write(job: WriteJob, cx: &mut Context<Self>) {
        let home = catalog::forge_home();
        let scope = catalog::user_root();
        cx.spawn(async move |page, cx| {
            let outcome = cx
                .background_spawn(async move { perform_write(&job, &home, &scope) })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                let mut events: Vec<ExpertsEvent> = Vec::new();
                let mut toast = None;
                match outcome {
                    WriteOutcome::Installed(reports) => {
                        events.push(ExpertsEvent::SetBusy(false));
                        events.push(ExpertsEvent::AppendReports(reports));
                    }
                    WriteOutcome::Saved { .. } => {
                        events.push(ExpertsEvent::Save);
                        toast = Some(Notification::success(saved_message()));
                    }
                    WriteOutcome::SaveFailed { reason, .. } => {
                        events.push(ExpertsEvent::SaveFailed(reason.clone()));
                        toast = Some(Notification::error(format!("保存专家失败：{reason}")));
                    }
                    WriteOutcome::Toggled { name, enabled } => {
                        toast = Some(Notification::success(enabled_message(enabled)));
                        events.push(ExpertsEvent::ToggleEnabled { name, enabled });
                    }
                    WriteOutcome::ToggleFailed { reason } => {
                        toast = Some(Notification::error(reason));
                    }
                }
                for event in events {
                    page.state = page.state.clone().apply(event, &catalog::experts());
                }
                if let Some(note) = toast {
                    window.push_notification(note, cx);
                }
                cx.notify();
            });
        })
        .detach();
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

    fn render_list(
        &mut self,
        entries: &[Entry],
        root: &Path,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let visible: Vec<&Entry> = self.state.visible(entries);
        let selected = self.state.selected.clone();
        let agents = catalog::agent_display_names();
        let cards: Vec<AnyElement> = visible
            .into_iter()
            .enumerate()
            .map(|(ix, entry)| {
                let name = entry.name.clone();
                let name_for_select = name.clone();
                let builtin = entry.origin == catalog::Origin::Builtin;
                let badges = if builtin {
                    widgets::install_badges(cx, &expert_badges(root, &name)).into_any_element()
                } else {
                    let statuses: Vec<widgets::EntryStatus> =
                        entry.statuses.iter().map(|&status| status.into()).collect();
                    widgets::status_badges(cx, &agents, &statuses)
                };
                let page_toggle = cx.entity();
                let enabled = entry.enabled;
                let toggle = (!builtin).then(|| {
                    let name = name.clone();
                    widgets::entry_toggle(
                        SharedString::from(format!("expert-toggle-{name}")),
                        enabled,
                        toggle_enabled_action(page_toggle, name),
                    )
                });
                let active = selected.as_deref() == Some(name.as_str());
                widgets::entry_card(
                    cx,
                    widgets::EntryCard {
                        index: ix,
                        active,
                        name: &name,
                        description: &entry.description,
                        builtin,
                        badges,
                        toggle,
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
        div()
            .id("expert-list")
            .test_support()
            .size_full()
            .child(div().overflow_y_scrollbar().py(px(6.)).children(cards))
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
                .apply(ExpertsEvent::MoveNotePanel { dx, dy }, &catalog::experts());
            page.panel_drag = Some((event.position.x.as_f32(), event.position.y.as_f32()));
            page.panel_moved += dx.abs() + dy.abs();
            cx.notify();
        });
        let on_up = Self::panel_up_listener(cx);
        container
            .on_mouse_move(on_move)
            .on_mouse_up(MouseButton::Left, on_up)
    }

    fn render_report(&self, cx: &App) -> Option<AnyElement> {
        widgets::render_report(cx, "expert-report", &self.state.reports)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "编辑态工具条、错误行与源文/预览内容区是一屏布局，拆分反而割裂布局上下文"
    )]
    fn render_edit(&mut self, draft: &ExpertDraft, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let border = theme.border;
        let mono = theme.mono_font_family.clone();
        let popover = theme.popover;
        let view = self.state.view;
        let busy = self.state.busy;
        let save_error = self.state.save_error.clone();
        let name_valid = !draft.is_new || valid_draft_name(&draft.name);
        let name_error =
            (draft.is_new && !name_valid).then(|| "名称只能用小写字母、数字与连字符".to_string());
        let toolbar = h_flex()
            .flex_shrink_0()
            .px(px(16.))
            .py(px(8.))
            .gap_2()
            .items_center()
            .border_b_1()
            .border_color(border)
            .child(
                Input::new(&self.name_input)
                    .id("expert-edit-name")
                    .small()
                    .w(px(240.)),
            )
            .child(widgets::segmented(
                "expert-edit-seg",
                &EDIT_VIEW_OPTIONS,
                view_index(view).min(1),
                cx.listener(|page, index: &usize, _, cx| {
                    page.state = page
                        .state
                        .clone()
                        .apply(ExpertsEvent::SetView(view_of(*index)), &catalog::experts());
                    cx.notify();
                }),
            ))
            .child(
                h_flex()
                    .ml_auto()
                    .gap_2()
                    .child(
                        Button::new("expert-save")
                            .small()
                            .primary()
                            .label("保存")
                            .disabled(busy || !name_valid)
                            .on_click(cx.listener(|page, _, window, cx| {
                                page.save_edit(window, cx);
                            })),
                    )
                    .child(
                        Button::new("expert-cancel")
                            .small()
                            .ghost()
                            .label("取消")
                            .on_click(cx.listener(|page, _, _, cx| page.cancel_edit(cx))),
                    ),
            );
        let error_row = v_flex()
            .flex_shrink_0()
            .px(px(16.))
            .py(px(4.))
            .gap_1()
            .when_some(name_error.clone(), |row, reason| {
                row.child(widgets::warning_alert("expert-name-error", reason))
            })
            .when_some(save_error.clone(), |row, reason| {
                row.child(widgets::danger_alert(
                    "expert-save-error",
                    format!("保存失败：{reason}"),
                ))
            });
        let content: AnyElement = match view {
            ExpertView::MarkdownPreview => div()
                .id("expert-edit-source")
                .test_support()
                .size_full()
                .min_h_0()
                .bg(popover)
                .font_family(mono)
                .text_size(px(12.5))
                .child(Textarea::new(&self.source_area).bordered(false).h_full())
                .into_any_element(),
            ExpertView::AgentRender => {
                widgets::markdown_block(cx, &draft.source).into_any_element()
            }
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(toolbar)
            .child(error_row)
            .child(
                div()
                    .id("expert-edit-source")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scrollbar()
                    .child(content),
            )
            .into_any_element()
    }

    #[expect(
        clippy::too_many_lines,
        reason = "详情区按编辑态与只读态分叉渲染，拆分会割裂两条分支的布局骨架"
    )]
    fn render_detail(
        &mut self,
        entries: &[Entry],
        root: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Option<AnyElement>) {
        let theme = cx.theme().clone();
        let border = theme.border;
        let empty = || {
            v_flex()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .child(widgets::empty_state(
                    "请选择一个专家",
                    None::<&str>,
                    None::<AnyElement>,
                ))
                .into_any_element()
        };
        if let Some(draft) = self.state.edit.clone() {
            let report = self.render_report(cx);
            let detail = self.render_edit(&draft, cx);
            let mut container = v_flex().flex_1().min_h_0().min_w_0().child(detail);
            if let Some(report) = report {
                container = container.child(report);
            }
            return (
                Self::with_panel_tracking(container, cx).into_any_element(),
                None,
            );
        }
        let Some(name) = self.state.selected.clone() else {
            return (empty(), None);
        };
        let Some(entry) = entries.iter().find(|entry| entry.name == name).cloned() else {
            return (empty(), None);
        };
        let builtin = entry.origin == catalog::Origin::Builtin;
        let busy = self.state.busy;
        let page = cx.entity().downgrade();
        let page_edit = page.clone();
        let open_edit: std::rc::Rc<widgets::DetailAction> =
            std::rc::Rc::new(move |entry: &Entry, window, cx| {
                let _ = page_edit.upgrade().map(|page| {
                    page.update(cx, |page, cx| {
                        let source = expert_render_source(&entry.name, false);
                        page.begin_edit(
                            ExpertDraft {
                                name: entry.name.clone(),
                                source,
                                is_new: false,
                            },
                            window,
                            cx,
                        );
                    });
                });
            });
        let page_delete = page.clone();
        let open_delete: std::rc::Rc<widgets::DetailAction> =
            std::rc::Rc::new(move |entry: &Entry, window, cx| {
                let _ = page_delete.upgrade().map(|page| {
                    page.update(cx, |page, cx| {
                        page.open_delete_dialog(&entry.name, window, cx);
                    });
                });
            });
        let open_install: std::rc::Rc<widgets::DetailAction> =
            std::rc::Rc::new(move |entry: &Entry, window, cx| {
                let _ = page.upgrade().map(|page| {
                    page.update(cx, |page, cx| {
                        page.open_install_dialog(&entry.name, window, cx);
                    });
                });
            });
        let statuses: Vec<widgets::EntryStatus> =
            entry.statuses.iter().map(|&status| status.into()).collect();
        let badges =
            widgets::detail_badges(cx, builtin, || expert_badges(root, &entry.name), &statuses);
        let head = widgets::detail_head(
            cx,
            "expert",
            &entry,
            busy,
            !pending_uninstall_agents(&entry).is_empty(),
            badges,
            Some(open_edit),
            Some(open_delete),
            open_install,
        );
        let view = self.state.view;
        let preview_agent_ix = self.state.preview_agent_ix;
        let toolbar = self.render_toolbar(view, cx);
        let source = expert_render_source(&name, builtin);
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut panel = None;
        match view {
            ExpertView::MarkdownPreview => {
                rows.push(widgets::markdown_block(cx, &source).into_any_element());
            }
            ExpertView::AgentRender => {
                let definition = AGENTS[preview_agent_ix].definition();
                let expert_view = forge_agents::expert_view(definition, root, &name, &source);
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
                rows.push(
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
                                .overflow_y_scrollbar()
                                .id("expert-content")
                                .child({
                                    let (unavailable, files) =
                                        expert_agent_render_parts(&expert_view);
                                    widgets::agent_render_block(cx, unavailable, &files)
                                }),
                        )
                        .into_any_element(),
                );
            }
        }
        let detail = v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(head)
            .child(toolbar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scrollbar()
                    .id("expert-content")
                    .border_b_1()
                    .border_color(border)
                    .children(rows),
            );
        let detail = if let Some(report) = self.render_report(cx) {
            detail.child(report)
        } else {
            detail
        };
        (
            Self::with_panel_tracking(detail, cx).into_any_element(),
            panel,
        )
    }
}

fn run_confirm_delete(
    page: &gpui_kit::WeakEntity<ExpertsPage>,
    name: String,
    installed: Vec<usize>,
    cx: &mut App,
) {
    let _ = page.update(cx, |page, cx| page.confirm_delete(name, installed, cx));
}

fn perform_write(job: &WriteJob, home: &Path, scope: &Path) -> WriteOutcome {
    let env = AssetEnv {
        scope: Scope::User,
        home_root: scope,
        project_root: scope,
        now_utc: Utc::now(),
    };
    let mut lines: Vec<ReportLine> = Vec::new();
    // 报告按 Agent 逐行收口：一个勾选 Agent 恰一行 `{Agent 名} {结果}`，
    // 安装例程内部的备份等细节行不进报告（报告行数 = 勾选 Agent 数）。
    let mut emit = |_: bool, _: &str| {};
    let record = |lines: &mut Vec<ReportLine>, display: &str, ok: bool, detail: String| {
        lines.push(ReportLine {
            ok,
            text: format!("{display} {detail}"),
        });
    };
    let agents_of = |indices: &[usize]| -> Vec<forge_agents::Agent> {
        indices
            .iter()
            .filter_map(|&ix| AGENTS.get(ix).copied())
            .collect()
    };
    match job {
        WriteJob::InstallBuiltin { name, agents } => {
            for agent in agents_of(agents) {
                let display = agent.definition().identity.display_name;
                if let Err(error) =
                    install_expert(agent, &env, &ExpertRef::Builtin { name }, &mut emit)
                {
                    record(&mut lines, display, false, error.to_string());
                } else {
                    record(&mut lines, display, true, format!("已安装专家 {name}"));
                }
            }
        }
        WriteJob::InstallCustom { name, agents } => {
            for agent in agents_of(agents) {
                let display = agent.definition().identity.display_name;
                match capabilities::install_custom_expert(home, agent, &env, name, &mut emit) {
                    Ok(()) => {
                        record(&mut lines, display, true, format!("已安装专家 {name}"));
                    }
                    Err(error) => record(&mut lines, display, false, error.to_string()),
                }
            }
        }
        WriteJob::Uninstall { name, agents } => {
            for agent in agents_of(agents) {
                let display = agent.definition().identity.display_name;
                match capabilities::uninstall_custom_expert(home, agent, &env, name, &mut emit) {
                    Ok(()) => record(&mut lines, display, true, format!("已卸载专家 {name}")),
                    Err(error) => record(&mut lines, display, false, error.to_string()),
                }
            }
        }
        WriteJob::Delete { name, agents } => {
            let mut failed = false;
            for agent in agents_of(agents) {
                let display = agent.definition().identity.display_name;
                match capabilities::uninstall_custom_expert(home, agent, &env, name, &mut emit) {
                    Ok(()) => record(&mut lines, display, true, format!("已卸载专家 {name}")),
                    Err(error) => {
                        failed = true;
                        record(&mut lines, display, false, error.to_string());
                    }
                }
            }
            if failed {
                lines.push(ReportLine {
                    ok: false,
                    text: "存在卸载失败，正本保留未删".to_string(),
                });
            } else {
                match capabilities::delete(home, CapabilityKind::Expert, name) {
                    Ok(()) => lines.push(ReportLine {
                        ok: true,
                        text: format!("已删除专家 {name}"),
                    }),
                    Err(error) => lines.push(ReportLine {
                        ok: false,
                        text: error.to_string(),
                    }),
                }
            }
        }
        WriteJob::Save {
            name,
            source,
            is_new,
        } => return perform_save(home, name, source, *is_new),
        WriteJob::SetEnabled { name, enabled } => return perform_set_enabled(home, name, *enabled),
    }
    WriteOutcome::Installed(lines)
}

fn perform_save(home: &Path, name: &str, source: &str, is_new: bool) -> WriteOutcome {
    let outcome = (|| {
        if is_new {
            capabilities::create_expert(home, name)?;
        }
        capabilities::save_expert(home, name, source)
    })();
    match outcome {
        Ok(()) => WriteOutcome::Saved {
            name: name.to_owned(),
        },
        Err(error) => WriteOutcome::SaveFailed {
            name: name.to_owned(),
            reason: error.to_string(),
        },
    }
}

fn perform_set_enabled(home: &Path, name: &str, enabled: bool) -> WriteOutcome {
    match capabilities::set_enabled(home, CapabilityKind::Expert, name, enabled) {
        Ok(()) => WriteOutcome::Toggled {
            name: name.to_owned(),
            enabled,
        },
        Err(error) => WriteOutcome::ToggleFailed {
            reason: error.to_string(),
        },
    }
}

impl Render for ExpertsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let entries = catalog::experts();
        let count = format!("{} 位", self.state.visible(&entries).len());
        let root = catalog::user_root();
        let busy = self.state.busy;
        let editing = self.state.edit.is_some();
        let list = self.render_list(&entries, &root, cx);
        let (detail, panel) = self.render_detail(&entries, &root, window, cx);
        let search = widgets::search_input(&self.search, 160.);
        let header = widgets::page_header(
            cx,
            "专家团",
            &count,
            h_flex()
                .gap_2()
                .child(search.into_any_element())
                .child(
                    Button::new("expert-import")
                        .small()
                        .label("导入")
                        .disabled(busy || editing)
                        .on_click(cx.listener(|page, _, window, cx| {
                            page.open_import(window, cx);
                        })),
                )
                .child(
                    Button::new("expert-new")
                        .small()
                        .primary()
                        .label("＋ 新建专家")
                        .disabled(busy || editing)
                        .on_click(cx.listener(|page, _, window, cx| {
                            page.begin_new(window, cx);
                        })),
                )
                .into_any_element(),
        );
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(header)
            .child(
                div().relative().flex_1().min_h_0().child(
                    h_resizable("experts-split")
                        .child(
                            resizable_panel()
                                .size(px(340.))
                                .flex_none()
                                .self_stretch()
                                .child(list),
                        )
                        .child(resizable_panel().self_stretch().child(detail)),
                ),
            )
            .children(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::{NavTarget, SelectionKind};
    use gpui_kit::test::TestWindowExt as _;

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
        assert_eq!(state.edit, None);
        assert_eq!(state.install_pick, None);
        assert_eq!(state.delete_pick, None);
        assert!(!state.busy);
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
    fn set_preview_agent_records_index_and_clamps_beyond_agents() {
        let state = ExpertsState::initial(&[]).apply(ExpertsEvent::SetPreviewAgent(1), &[]);
        assert_eq!(state.preview_agent_ix, 1);
        let state = state.apply(ExpertsEvent::SetPreviewAgent(99), &[]);
        assert_eq!(state.preview_agent_ix, AGENTS.len() - 1);
    }

    #[test]
    fn note_panel_visible_tracks_view_and_fields() {
        let fields = vec![widgets::NoteField {
            name: "sandbox_mode".into(),
            text: "追加".into(),
        }];
        assert!(note_panel_visible(ExpertView::AgentRender, &fields));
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
        assert_eq!(state.save_error, None);
    }

    #[test]
    fn new_draft_template_carries_frontmatter() {
        let draft = ExpertDraft::new_draft("my-expert");
        assert!(draft.is_new);
        assert_eq!(draft.source, "---\nname: my-expert\ndescription: \n---\n\n");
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
    fn save_failed_keeps_draft_and_reason() {
        let state =
            ExpertsState::initial(&[]).apply(ExpertsEvent::BeginEdit(draft("my-expert")), &[]);
        let state = state.apply(ExpertsEvent::SaveFailed("frontmatter".into()), &[]);
        assert_eq!(
            state.save_error.as_deref(),
            Some("frontmatter"),
            "失败时草稿保留且报错原因在编辑态可见"
        );
        assert!(state.edit.as_ref().is_some_and(|d| d.name == "my-expert"));
    }

    #[test]
    fn set_draft_name_rewrites_frontmatter_only_for_new() {
        let state = ExpertsState::initial(&[])
            .apply(ExpertsEvent::BeginEdit(ExpertDraft::new_draft("")), &[]);
        let state = state.apply(ExpertsEvent::SetDraftName("my-expert".into()), &[]);
        let edit = state.edit.expect("edit state");
        assert_eq!(edit.name, "my-expert");
        assert_eq!(edit.source, "---\nname: my-expert\ndescription: \n---\n\n");

        let state = ExpertsState::initial(&[]).apply(ExpertsEvent::BeginEdit(draft("old")), &[]);
        let state = state.apply(ExpertsEvent::SetDraftName("new".into()), &[]);
        let edit = state.edit.expect("edit state");
        assert_eq!(edit.name, "old", "既有条目名称不可改");
        assert_eq!(edit.source, "---\nname: old\ndescription: \n---\n\n");
    }

    #[test]
    fn set_draft_source_replaces_buffer() {
        let state =
            ExpertsState::initial(&[]).apply(ExpertsEvent::BeginEdit(draft("my-expert")), &[]);
        let state = state.apply(ExpertsEvent::SetDraftSource("# 新内容".into()), &[]);
        assert_eq!(state.edit.expect("edit state").source, "# 新内容");
    }

    #[test]
    fn valid_draft_name_enforces_slug_rule() {
        assert!(valid_draft_name("my-expert-2"));
        assert!(!valid_draft_name(""));
        assert!(!valid_draft_name("My-Expert"));
        assert!(!valid_draft_name("有中文"));
    }

    #[test]
    fn toggle_enabled_reports_via_toast_not_report_lines() {
        let state = ExpertsState::initial(&[]).apply(
            ExpertsEvent::ToggleEnabled {
                name: "my-expert".into(),
                enabled: false,
            },
            &[],
        );
        assert_eq!(state.reports.len(), 0, "结果应走 toast，不落报告行");
        assert_eq!(enabled_message(false), "已禁用");
        assert_eq!(enabled_message(true), "已启用");
    }

    fn custom_entry(installed: usize) -> Entry {
        let mut statuses = vec![forge_agents::EntryStatus::Missing; AGENTS.len()];
        for status in statuses.iter_mut().take(installed) {
            *status = forge_agents::EntryStatus::Installed;
        }
        Entry {
            name: "my-expert".to_string(),
            description: String::new(),
            origin: catalog::Origin::Custom,
            enabled: true,
            canonical: Some("0123456789abcdef".to_string()),
            statuses,
        }
    }

    #[test]
    fn installed_agents_lists_every_non_missing_index() {
        assert_eq!(installed_agents(&custom_entry(2)), vec![0, 1]);
    }

    #[test]
    fn pending_uninstall_agents_only_lists_disabled_installed() {
        let mut entry = custom_entry(2);
        entry.enabled = false;
        entry.statuses = vec![
            forge_agents::EntryStatus::PendingUninstall,
            forge_agents::EntryStatus::Missing,
        ];
        assert_eq!(pending_uninstall_agents(&entry), vec![0]);
    }

    #[test]
    fn default_install_selection_prefers_missing_stale_unknown() {
        let mut entry = custom_entry(AGENTS.len());
        entry.statuses = vec![
            forge_agents::EntryStatus::Installed,
            forge_agents::EntryStatus::Stale,
            forge_agents::EntryStatus::Unknown,
            forge_agents::EntryStatus::Foreign,
        ];
        assert_eq!(
            default_install_selection(&entry),
            BTreeSet::from([1, 2]),
            "已装与被手改默认不勾"
        );
    }

    #[test]
    fn pick_agents_toggles_set_membership() {
        let pick = InstallPick {
            name: "my-expert".into(),
            mode: PickMode::Install,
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
    fn confirm_install_closes_pick_dialog_and_sets_busy() {
        let pick = InstallPick {
            name: "my-expert".into(),
            mode: PickMode::Install,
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
        assert!(state.busy);
        let state = state.apply(ExpertsEvent::SetBusy(false), &[]);
        assert!(!state.busy);
        let state = state.apply(ExpertsEvent::DismissReports, &[]);
        assert_eq!(state.reports, Vec::new());
    }

    #[test]
    fn delete_pick_opens_and_confirm_or_cancel_closes() {
        let state =
            ExpertsState::initial(&[]).apply(ExpertsEvent::BeginDelete("my-expert".into()), &[]);
        assert_eq!(state.delete_pick.as_deref(), Some("my-expert"));
        let state = state.apply(ExpertsEvent::CancelDelete, &[]);
        assert_eq!(state.delete_pick, None);
        let state =
            ExpertsState::initial(&[]).apply(ExpertsEvent::BeginDelete("my-expert".into()), &[]);
        let state = state.apply(ExpertsEvent::ConfirmDelete, &[]);
        assert_eq!(state.delete_pick, None);
        assert!(state.busy);
    }

    #[test]
    fn append_reports_extends_lines() {
        let state = ExpertsState::initial(&[]).apply(
            ExpertsEvent::AppendReports(vec![ReportLine {
                ok: true,
                text: "已安装专家 a".into(),
            }]),
            &[],
        );
        assert_eq!(state.reports.len(), 1);
    }

    #[test]
    fn expert_target_file_follows_agent_expert_file_shape() {
        let (name, _) = EXPERTS[0];
        let root = std::env::temp_dir();
        for agent in AGENTS {
            let def = agent.definition();
            let file = expert_target_file(def, &root, name);
            let dir = agents_dir(def, Scope::User, &root);
            let nested = def.install.expert_file.nested_file;
            if let Some(nested) = nested {
                assert_eq!(file, dir.join(name).join(nested));
            } else {
                let extension = def.install.expert_file.extension;
                assert_eq!(file, dir.join(format!("{name}.{extension}")));
            }
        }
    }

    #[test]
    fn selection_kind_targets_this_page() {
        let event = NavEvent {
            target: NavTarget::Selection(SelectionKind::Expert),
            selection: Some("reviewer".into()),
        };
        assert_eq!(event.target, NavTarget::Selection(SelectionKind::Expert));
    }

    const ROUTING_MARKER: &str = "FORGE_ROUTING_ISOLATED";

    fn require_isolated() -> bool {
        std::env::var_os(ROUTING_MARKER).is_some()
    }

    struct WallClock;

    impl forge_infra::ports::Clock for WallClock {
        fn now(&self) -> chrono::DateTime<Utc> {
            Utc::now()
        }
    }

    fn temp_forge_home() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("home tempdir");
        std::fs::create_dir_all(dir.path().join("db").join("forge")).expect("创建临时库目录");
        forge_compose::open_forge_db(dir.path(), &WallClock).expect("临时 FORGE_HOME 建库失败");
        dir
    }

    const ROUTING_TESTS: [&str; 5] = [
        "experts_page::tests::detail_head_edit_callback_routes_to_page_edit",
        "experts_page::tests::install_pick_row_callback_routes_to_page_pick",
        "experts_page::tests::entry_toggle_callback_routes_to_page_toggle",
        "experts_page::tests::agent_render_block_maps_page_view_into_render",
        "experts_page::tests::toolbar_never_shows_target_dir_hint",
    ];

    #[test]
    fn routing_callbacks_run_in_isolated_process() {
        let home = temp_forge_home();
        let exe = std::env::current_exe().expect("定位测试可执行文件");
        for name in ROUTING_TESTS {
            let status = std::process::Command::new(&exe)
                .arg("--exact")
                .arg(name)
                .arg("--nocapture")
                .env(ROUTING_MARKER, "1")
                .env("FORGE_HOME", home.path())
                .env("USERPROFILE", home.path())
                .env("HOME", home.path())
                .status()
                .expect("启动隔离子进程");
            assert!(status.success(), "路由单测 {name} 在隔离进程内失败");
        }
    }

    fn open_page_window<V: Render + 'static>(
        cx: &mut gpui_kit::TestAppContext,
        seed: &PageSeed,
        make_probe: impl FnOnce(&Entity<ExpertsPage>) -> V,
    ) -> (
        gpui_kit::WindowHandle<gpui_kit::component::Root>,
        Entity<ExpertsPage>,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut page = None;
        let window = cx.add_window(|window, cx| {
            let page_entity = build(window, cx, seed);
            let view = make_probe(&page_entity);
            let view = cx.new(|_| view);
            page = Some(page_entity);
            gpui_kit::component::Root::new(view, window, cx)
        });
        let page = page.expect("页面实体应在开窗时构造");
        (window, page)
    }

    fn click_in_window(
        window: gpui_kit::WindowHandle<gpui_kit::component::Root>,
        id: impl Into<gpui_kit::ElementId>,
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .expect("窗口内点击失败");
    }

    struct HeadProbe {
        page: Entity<ExpertsPage>,
        entry: Entry,
    }

    fn page_edit_action(
        page: &gpui_kit::WeakEntity<ExpertsPage>,
    ) -> std::rc::Rc<widgets::DetailAction> {
        let page = page.clone();
        std::rc::Rc::new(move |entry: &Entry, window, cx| {
            let _ = page.upgrade().map(|page| {
                page.update(cx, |page, cx| {
                    let source = expert_render_source(&entry.name, false);
                    page.begin_edit(
                        ExpertDraft {
                            name: entry.name.clone(),
                            source,
                            is_new: false,
                        },
                        window,
                        cx,
                    );
                });
            });
        })
    }

    fn page_install_action(
        page: &gpui_kit::WeakEntity<ExpertsPage>,
    ) -> std::rc::Rc<widgets::DetailAction> {
        let page = page.clone();
        std::rc::Rc::new(move |entry: &Entry, window, cx| {
            let _ = page.upgrade().map(|page| {
                page.update(cx, |page, cx| {
                    page.open_install_dialog(&entry.name, window, cx);
                });
            });
        })
    }

    impl Render for HeadProbe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let on_edit = page_edit_action(&self.page.downgrade());
            let on_install = page_install_action(&self.page.downgrade());
            let badges = div().into_any_element();
            widgets::detail_head(
                cx,
                "expert",
                &self.entry,
                false,
                false,
                badges,
                Some(on_edit),
                None,
                on_install,
            )
        }
    }

    #[gpui_kit::test]
    fn detail_head_edit_callback_routes_to_page_edit(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let _home = temp_forge_home();
        let entry = Entry {
            name: "route-expert".to_string(),
            description: "路由".to_string(),
            origin: catalog::Origin::Custom,
            enabled: true,
            canonical: None,
            statuses: Vec::new(),
        };
        let (window, page) = open_page_window(cx, &PageSeed::default(), |page| HeadProbe {
            page: page.clone(),
            entry: entry.clone(),
        });
        click_in_window(window, SharedString::from("expert-edit-route-expert"), cx);
        let edit = page
            .read_with(cx, |page, _| page.state.edit.clone())
            .expect("点击编辑按钮应进入编辑态");
        assert!(!edit.is_new);
        assert_eq!(edit.name, "route-expert");
    }

    struct PickProbe {
        page: Entity<ExpertsPage>,
    }

    impl Render for PickProbe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let border = cx.theme().border;
            let agents = catalog::agent_display_names();
            let mut body = v_flex();
            for (ix, agent) in agents.iter().copied().enumerate().take(2) {
                let checked = self
                    .page
                    .read(cx)
                    .state
                    .install_pick
                    .as_ref()
                    .is_some_and(|pick| pick.selected.contains(&ix));
                let page = self.page.downgrade();
                body = body.child(widgets::install_pick_row(
                    "expert",
                    ix,
                    agent,
                    true,
                    checked,
                    None,
                    border,
                    move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                        page.update(cx, |page, cx| page.pick_agent(ix, cx)).ok();
                    },
                    cx,
                ));
            }
            body
        }
    }

    #[gpui_kit::test]
    fn install_pick_row_callback_routes_to_page_pick(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let _home = temp_forge_home();
        let (window, page) = open_page_window(cx, &PageSeed::default(), |page| PickProbe {
            page: page.clone(),
        });
        page.update(cx, |page, _| {
            page.state.install_pick = Some(InstallPick {
                name: "probe".into(),
                mode: PickMode::Install,
                selected: BTreeSet::new(),
            });
        });
        click_in_window(window, "expert-install-row-0", cx);
        let selected = page.read_with(cx, |page, _| {
            page.state
                .install_pick
                .as_ref()
                .expect("pick")
                .selected
                .clone()
        });
        assert_eq!(selected, BTreeSet::from([0]));
        click_in_window(window, "expert-install-row-1", cx);
        let selected = page.read_with(cx, |page, _| {
            page.state
                .install_pick
                .as_ref()
                .expect("pick")
                .selected
                .clone()
        });
        assert_eq!(selected, BTreeSet::from([0, 1]));
    }

    struct ToggleProbe {
        page: Entity<ExpertsPage>,
        name: String,
    }

    impl Render for ToggleProbe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let page = self.page.clone();
            let name = self.name.clone();
            widgets::entry_toggle(
                SharedString::from(format!("expert-toggle-{name}")),
                true,
                move |checked: &bool, window, cx: &mut App| {
                    page.update(cx, |_, cx| {
                        ExpertsPage::toggle_enabled(&name, *checked, window, cx);
                    });
                },
            )
        }
    }

    #[gpui_kit::test]
    fn entry_toggle_callback_routes_to_page_toggle(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let home = catalog::forge_home();
        let name = "toggle-expert";
        capabilities::create_expert(&home, name).expect("create expert");
        let (window, _page) = open_page_window(cx, &PageSeed::default(), |page| ToggleProbe {
            page: page.clone(),
            name: name.to_string(),
        });
        click_in_window(
            window,
            SharedString::from(format!("expert-toggle-{name}")),
            cx,
        );
        cx.run_until_parked();
        let entries = catalog::experts();
        let entry = entries
            .iter()
            .find(|entry| entry.name == name)
            .expect("条目应在册");
        assert!(!entry.enabled, "开关回调应把条目归约为禁用");
        assert!(
            entries
                .iter()
                .filter(|entry| entry.name != name)
                .all(|entry| entry.enabled),
            "开关回调不得波及其他条目"
        );
    }

    struct RenderProbe {
        view: forge_agents::ExpertView,
    }

    impl Render for RenderProbe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let (unavailable, files) = expert_agent_render_parts(&self.view);
            div().child(widgets::agent_render_block(cx, unavailable, &files))
        }
    }

    #[gpui_kit::test]
    fn agent_render_block_maps_page_view_into_render(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let _home = temp_forge_home();
        let ready = forge_agents::ExpertView {
            artifact_kind: "AGENTS.md",
            artifact_text: "渲染正文".into(),
            target_file: std::path::PathBuf::from("AGENTS.md"),
            extra_fields: &[],
            sandbox_mode: None,
            mcp_tool_note: None,
            status: ViewStatus::Ready,
        };
        let (unavailable, files) = expert_agent_render_parts(&ready);
        assert_eq!(unavailable, None);
        assert_eq!(
            files,
            vec![("AGENTS.md".to_string(), "渲染正文".to_string())]
        );
        let broken = forge_agents::ExpertView {
            artifact_kind: "AGENTS.md",
            artifact_text: String::new(),
            target_file: std::path::PathBuf::from("AGENTS.md"),
            extra_fields: &[],
            sandbox_mode: None,
            mcp_tool_note: None,
            status: ViewStatus::Unavailable("正本缺失".into()),
        };
        let (unavailable, files) = expert_agent_render_parts(&broken);
        assert_eq!(unavailable, None);
        assert_eq!(
            files,
            vec![("AGENTS.md".to_string(), "正本缺失".to_string())]
        );

        let (window, _) =
            open_page_window(cx, &PageSeed::default(), |_| RenderProbe { view: ready });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("就绪态渲染失败");
        let (window, _) =
            open_page_window(cx, &PageSeed::default(), |_| RenderProbe { view: broken });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("不可用态渲染失败");
    }

    struct FullPageProbe {
        page: Entity<ExpertsPage>,
    }

    impl Render for FullPageProbe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.page.clone()
        }
    }

    fn toolbar_contains(
        window: gpui_kit::WindowHandle<gpui_kit::component::Root>,
        id: &'static str,
        cx: &mut gpui_kit::TestAppContext,
    ) -> bool {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .expect("窗口内查询失败")
    }

    #[gpui_kit::test]
    fn toolbar_never_shows_target_dir_hint(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let home = catalog::forge_home();
        let name = "hint-expert";
        capabilities::create_expert(&home, name).expect("create expert");
        let (window, page) = open_page_window(
            cx,
            &PageSeed {
                selection: Some(name.to_string()),
                ..PageSeed::default()
            },
            |page| FullPageProbe { page: page.clone() },
        );
        page.update(cx, |page, _| {
            page.state = page.state.clone().apply(
                ExpertsEvent::SetView(ExpertView::AgentRender),
                &catalog::experts(),
            );
        });
        assert!(
            !toolbar_contains(window, "expert-toolbar-dir", cx),
            "experts 工具条不得出现目标目录提示"
        );
    }
}
