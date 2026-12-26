use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use forge_agents::install::{InstallError, InstallRequest};
use forge_agents::{
    AGENTS, Agent, AgentDefinition, CapabilityKind, EXPERTS, EntryStatus, SKILLS, Scope,
    builtin_status,
};
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputGroup, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IndexPath, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, WeakEntity,
    Window, div, px,
};

use crate::Studio;
use crate::catalog::{self, CellState, IntegrationKind, IntegrationRow, ScopeCell, StatusFilter};
use crate::common::widgets;
use crate::pages::{NavEvent, NavTarget, PageId, PageSeed, SelectionKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunAction {
    Install,
    Uninstall,
}

impl RunAction {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            RunAction::Install => "安装",
            RunAction::Uninstall => "卸载",
        }
    }

    #[must_use]
    pub fn of(uninstall: bool) -> Self {
        if uninstall {
            RunAction::Uninstall
        } else {
            RunAction::Install
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunOutcome {
    pub action: RunAction,
    pub error: Option<String>,
    /// 该 Agent 的 emit 流（stdout, 行文本），供 toast 细节派生。
    pub lines: Vec<(bool, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstallEnv {
    pub home_root: PathBuf,
    pub base_dir: PathBuf,
    pub path_entries: Vec<PathBuf>,
}

impl InstallEnv {
    #[must_use]
    pub fn collect() -> Self {
        Self {
            home_root: catalog::user_root(),
            base_dir: std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(Path::to_path_buf))
                .unwrap_or_default(),
            path_entries: std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                .collect(),
        }
    }
}

#[must_use]
pub fn forge_exe(env: &InstallEnv) -> Option<PathBuf> {
    catalog::locate_forge(&env.base_dir, &env.path_entries)
}

#[must_use]
pub fn claude_command(path_entries: &[PathBuf]) -> Option<PathBuf> {
    let executable = format!("claude{}", std::env::consts::EXE_SUFFIX);
    path_entries
        .iter()
        .map(|dir| dir.join(&executable))
        .find(|candidate| candidate.is_file())
}

pub fn perform(
    agent_ix: usize,
    uninstall: bool,
    scope: Scope,
    project_root: &Path,
    env: &InstallEnv,
    exe: &Path,
    claude_command: Option<&str>,
) -> (Result<(), InstallError>, Vec<(bool, String)>) {
    let Some(agent) = AGENTS.get(agent_ix) else {
        let text = format!("未知的 Agent 序号 {agent_ix}");
        return (Err(InstallError::Io(io::Error::other(text))), Vec::new());
    };
    let mut lines = Vec::new();
    let mut request = InstallRequest::system(
        scope,
        &env.home_root,
        project_root,
        exe,
        claude_command,
        chrono::Utc::now(),
        &forge_mcp::TOOL_NAMES,
    );
    request.uninstall = uninstall;
    let result = {
        let mut emit = |stdout: bool, text: &str| {
            lines.push((stdout, text.to_owned()));
        };
        forge_agents::install::run(*agent, &request, &mut emit)
    };
    if let Err(error) = &result {
        lines.push((false, error.to_string()));
    }
    (result, lines)
}

/// toast 可跳转判定纯函数：落点为项目级且所选项目 ≠ 壳当前项目时整条 toast 可点。
#[must_use]
pub fn toast_switchable(
    scope: Scope,
    project_key: Option<&str>,
    current_key: Option<&str>,
) -> bool {
    scope == Scope::Project && project_key.is_some() && project_key != current_key
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntegrationState {
    pub selected_agent: Option<String>,
    pub pending: Option<RunAction>,
    pub busy: bool,
    pub target: Option<catalog::InstallTargetPick>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntegrationEvent {
    SelectAgent(Option<String>),
    OpenConfirm(RunAction),
    SetTarget(catalog::InstallTargetPick),
    CancelConfirm,
    BeginRun(RunAction),
    FinishRun(RunOutcome),
}

impl IntegrationState {
    #[must_use]
    pub fn initial(agent_names: &[&str]) -> Self {
        Self {
            selected_agent: agent_names.first().map(|name| (*name).to_string()),
            pending: None,
            busy: false,
            target: None,
        }
    }

    #[must_use]
    pub fn apply(self, event: IntegrationEvent) -> Self {
        let mut state = self;
        match event {
            IntegrationEvent::SelectAgent(agent) => state.selected_agent = agent,
            IntegrationEvent::OpenConfirm(action) => {
                if !state.busy {
                    state.pending = Some(action);
                }
            }
            IntegrationEvent::SetTarget(pick) => state.target = Some(pick),
            IntegrationEvent::CancelConfirm => {
                state.pending = None;
                state.target = None;
            }
            IntegrationEvent::BeginRun(_) => {
                state.busy = true;
                state.pending = None;
                state.target = None;
            }
            IntegrationEvent::FinishRun(_) => {
                state.busy = false;
                state.pending = None;
            }
        }
        state
    }

    #[must_use]
    pub fn install_enabled(&self, forge_found: bool) -> bool {
        !self.busy && self.pending.is_none() && forge_found
    }

    #[must_use]
    pub fn uninstall_enabled(&self) -> bool {
        !self.busy && self.pending.is_none()
    }
}

fn selection_of(kind: IntegrationKind) -> Option<SelectionKind> {
    match kind {
        IntegrationKind::Skill => Some(SelectionKind::Skill),
        IntegrationKind::Expert => Some(SelectionKind::Expert),
        IntegrationKind::Hook | IntegrationKind::Mcp => None,
    }
}

fn nav_event_of(row: &IntegrationRow) -> Option<NavEvent> {
    if !row.can_open_canonical() {
        return None;
    }
    let selection = selection_of(row.kind)?;
    Some(NavEvent {
        target: NavTarget::Selection(selection),
        selection: Some(row.name.clone()),
    })
}

#[must_use]
pub fn agent_definition(display_name: &str) -> Option<&'static AgentDefinition> {
    AGENTS
        .iter()
        .map(|agent| agent.definition())
        .find(|definition| definition.identity.display_name == display_name)
}

#[must_use]
pub fn agent_ix_of(display_name: &str) -> Option<usize> {
    AGENTS
        .iter()
        .position(|agent| agent.definition().identity.display_name == display_name)
}

#[must_use]
pub fn user_base_dir(definition: &AgentDefinition, root: &Path) -> PathBuf {
    let skill_dir = Path::new(definition.install.user.skill_dir.0);
    let top_dir = skill_dir
        .components()
        .next()
        .map_or_else(PathBuf::new, |component| {
            PathBuf::from(component.as_os_str())
        });
    root.join(top_dir)
}

#[must_use]
pub fn missing_count(definition: &AgentDefinition, root: &Path) -> usize {
    let skill_missing = SKILLS
        .iter()
        .filter(|(name, _)| {
            builtin_status(definition, CapabilityKind::Skill, Scope::User, root, name)
                != EntryStatus::Installed
        })
        .count();
    let expert_missing = EXPERTS
        .iter()
        .filter(|(name, _)| {
            builtin_status(definition, CapabilityKind::Expert, Scope::User, root, name)
                != EntryStatus::Installed
        })
        .count();
    skill_missing + expert_missing
}

#[derive(Clone, Debug)]
pub struct AgentCard {
    pub display_name: &'static str,
    pub base_dir: PathBuf,
    pub missing: usize,
}

#[must_use]
pub fn agent_cards(root: &Path) -> Vec<AgentCard> {
    AGENTS
        .iter()
        .map(|agent| {
            let definition = agent.definition();
            AgentCard {
                display_name: definition.identity.display_name,
                base_dir: user_base_dir(definition, root),
                missing: missing_count(definition, root),
            }
        })
        .collect()
}

struct IntegrationDelegate {
    rows: Vec<IntegrationRow>,
    highlighted_entry: Option<String>,
    project_name: Option<String>,
    has_project: bool,
    entry_width: Pixels,
    scope_width: Pixels,
    page: WeakEntity<IntegrationPage>,
}

const FIXED_ACTION_WIDTH: f32 = 84.;
const ENTRY_MIN_WIDTH: f32 = 180.;
const SCOPE_MIN_WIDTH: f32 = 160.;
const ENTRY_DEFAULT_WIDTH: f32 = 240.;
const SCOPE_DEFAULT_WIDTH: f32 = 220.;

#[must_use]
fn table_column_widths(viewport: Pixels) -> (Pixels, Pixels) {
    let remaining =
        (viewport - px(FIXED_ACTION_WIDTH)).max(px(ENTRY_MIN_WIDTH + 2. * SCOPE_MIN_WIDTH));
    let entry_width = (remaining * 0.34).max(px(ENTRY_MIN_WIDTH));
    let scope_width = ((remaining - entry_width) * 0.5).max(px(SCOPE_MIN_WIDTH));
    (entry_width, scope_width)
}

fn render_cell_with_path(
    id_prefix: &str,
    pill: AnyElement,
    cell: &ScopeCell,
    mono: SharedString,
    muted: gpui_kit::Hsla,
) -> AnyElement {
    let mut box_el = v_flex().gap(px(2.)).min_w_0().child(h_flex().child(pill));
    if let Some(rel) = &cell.rel_path {
        let full_path = cell
            .path
            .as_ref()
            .map_or_else(|| rel.clone(), |p| p.display().to_string());
        let rel_text = rel.clone();
        box_el = box_el.child(
            div()
                .id(SharedString::from(format!("{id_prefix}-path")))
                .test_support()
                .font_family(mono)
                .text_size(px(10.5))
                .text_color(muted)
                .text_ellipsis()
                .child(rel_text)
                .tooltip(move |window, cx| Tooltip::new(full_path.clone()).build(window, cx)),
        );
    }
    box_el.into_any_element()
}

fn render_scope_cell(row_ix: usize, col_tag: &str, cell: &ScopeCell, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let id_prefix = format!("integration-row-{row_ix}-{col_tag}");
    match cell.state {
        CellState::NoProject => div()
            .id(SharedString::from(format!("{id_prefix}-no-project")))
            .test_support()
            .test_text("选项目后可用")
            .text_size(px(11.5))
            .text_color(muted)
            .opacity(0.6)
            .child("选项目后可用")
            .into_any_element(),
        CellState::Absent => div()
            .id(SharedString::from(format!("{id_prefix}-absent")))
            .test_support()
            .text_size(px(11.5))
            .text_color(muted)
            .child("—")
            .into_any_element(),
        CellState::External => {
            let pill = widgets::pill(cx, widgets::PillVariant::Gray, "外部");
            render_cell_with_path(&id_prefix, pill, cell, mono, muted)
        }
        CellState::Disabled => {
            let pill = widgets::pill(cx, widgets::PillVariant::Gray, "已禁用");
            render_cell_with_path(&id_prefix, pill, cell, mono, muted)
        }
        CellState::Unsupported => widgets::pill(cx, widgets::PillVariant::Gray, "不支持"),
        CellState::Registry => {
            let pill = widgets::pill(cx, widgets::PillVariant::Gray, "注册表（需手工核对）");
            render_cell_with_path(&id_prefix, pill, cell, mono, muted)
        }
        CellState::Status(status) => {
            let ui_status = catalog::entry_status(status);
            let pill = widgets::pill(
                cx,
                widgets::status_pill_variant(ui_status),
                widgets::status_word(ui_status),
            );
            if status == EntryStatus::Missing {
                pill
            } else {
                render_cell_with_path(&id_prefix, pill, cell, mono, muted)
            }
        }
    }
}

impl TableDelegate for IntegrationDelegate {
    fn columns_count(&self, _: &App) -> usize {
        4
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let highlighted = self
            .rows
            .get(row_ix)
            .zip(self.highlighted_entry.as_deref())
            .is_some_and(|(row, name)| row.name == name);
        let row = div().id(("row", row_ix));
        if highlighted {
            row.bg(cx.theme().list_active)
        } else {
            row
        }
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        match col_ix {
            0 => Column::new("entry", "条目")
                .width(self.entry_width)
                .min_width(px(ENTRY_MIN_WIDTH)),
            1 => Column::new("user_scope", "用户级")
                .width(self.scope_width)
                .min_width(px(SCOPE_MIN_WIDTH)),
            2 => {
                let title = match (self.has_project, self.project_name.as_deref()) {
                    (true, Some(name)) if !name.is_empty() => format!("项目级（{name}）"),
                    (true, _) => "项目级".to_owned(),
                    (false, _) => "项目级（未选项目）".to_owned(),
                };
                Column::new("project_scope", title)
                    .width(self.scope_width)
                    .min_width(px(SCOPE_MIN_WIDTH))
            }
            _ => Column::new("action", "操作")
                .width(px(FIXED_ACTION_WIDTH))
                .fixed_right(),
        }
    }

    #[expect(
        clippy::indexing_slicing,
        reason = "row_ix / col_ix 由 TableState 以 rows_count / columns_count 约束"
    )]
    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let row = self.rows[row_ix].clone();
        let mono = theme.mono_font_family.clone();
        let muted = theme.muted_foreground;
        match col_ix {
            0 => {
                let meta = if row.summary.is_empty()
                    || matches!(row.kind, IntegrationKind::Skill | IntegrationKind::Expert)
                {
                    format!("{} · {}", row.kind.label(), row.origin.label())
                } else {
                    format!(
                        "{} · {} · {}",
                        row.kind.label(),
                        row.origin.label(),
                        row.summary
                    )
                };
                v_flex()
                    .id(SharedString::from(format!(
                        "integration-row-{row_ix}-entry"
                    )))
                    .test_support()
                    .test_text(format!("{}|{}", row.name, meta))
                    .gap(px(2.))
                    .min_w_0()
                    .child(
                        div()
                            .font_family(mono)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(12.))
                            .text_ellipsis()
                            .child(row.name),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(muted)
                            .text_ellipsis()
                            .child(meta),
                    )
                    .into_any_element()
            }
            1 => render_scope_cell(row_ix, "user", &row.user, cx),
            2 => render_scope_cell(row_ix, "project", &row.project, cx),
            _ => div()
                .id(SharedString::from(format!(
                    "integration-row-{row_ix}-action"
                )))
                .test_support()
                .when_some(nav_event_of(&row), |cell, event| {
                    let page = self.page.clone();
                    cell.child(
                        Button::new(SharedString::from(format!("goto-{row_ix}")))
                            .ghost()
                            .small()
                            .label("正本 ↗")
                            .on_click(move |_, _, cx| {
                                let _ = page.update(cx, |_, cx: &mut Context<IntegrationPage>| {
                                    cx.emit(event.clone());
                                });
                            }),
                    )
                })
                .when(row.can_adopt(), |cell| {
                    let page = self.page.clone();
                    let row_for_adopt = row.clone();
                    cell.child(
                        Button::new(SharedString::from(format!("adopt-{row_ix}")))
                            .ghost()
                            .small()
                            .label("纳管")
                            .on_click(move |_, window, cx| {
                                let target = row_for_adopt.clone();
                                let _ = page.update(cx, |page, cx| {
                                    page.open_adopt_dialog(&target, window, cx);
                                });
                            }),
                    )
                })
                .into_any_element(),
        }
    }
}

struct AdoptDialogState {
    kind: CapabilityKind,
    agent: Agent,
    scope: Scope,
    scope_root: PathBuf,
    source_name: String,
    source_path: PathBuf,
    name_input: Entity<InputState>,
    sync_install: bool,
    existing_custom: BTreeSet<String>,
    busy: bool,
    submit_error: Option<String>,
    _name_events: Subscription,
}

impl AdoptDialogState {
    fn current_name(&self, cx: &App) -> String {
        self.name_input.read(cx).value().to_string()
    }

    fn validation_error(&self, cx: &App) -> Option<String> {
        let name = self.current_name(cx);
        catalog::import::validate_adopt_name(&self.existing_custom, &name).err()
    }
}

pub struct IntegrationPage {
    state: IntegrationState,
    forge_home: PathBuf,
    root: PathBuf,
    env: InstallEnv,
    exe: Option<PathBuf>,
    claude_command: Option<PathBuf>,
    rows_agent: Option<String>,
    rows_project_root: Option<PathBuf>,
    all_rows: Vec<IntegrationRow>,
    custom_error: Option<String>,
    status_filter: StatusFilter,
    highlighted_entry: Option<String>,
    search_input: Entity<InputState>,
    search_query: String,
    table: Entity<TableState<IntegrationDelegate>>,
    projects: Vec<crate::project_list::ProjectRow>,
    project_key: Option<String>,
    project_name: Option<String>,
    project_root: Option<PathBuf>,
    studio: Option<WeakEntity<Studio>>,
    project_select: Entity<widgets::ProjectSelectState>,
    agent_picker: Entity<widgets::AgentPickerState>,
    adopt_dialog: Option<Entity<AdoptDialogState>>,
    _project_events: Subscription,
    _agent_events: Subscription,
    _search_events: Subscription,
}

impl std::fmt::Debug for IntegrationPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IntegrationPage")
            .field("state", &self.state)
            .field("root", &self.root)
            .field("rows_agent", &self.rows_agent)
            .field("status_filter", &self.status_filter)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<NavEvent> for IntegrationPage {}

impl EventEmitter<crate::shell_counts::ShellStatus> for IntegrationPage {}

fn subscribe_agent_picker(
    agent_picker: &Entity<widgets::AgentPickerState>,
    window: &mut Window,
    cx: &mut Context<IntegrationPage>,
) -> Subscription {
    cx.subscribe_in(
        agent_picker,
        window,
        |page: &mut IntegrationPage,
         _,
         event: &SelectEvent<
            gpui_kit::component::searchable_list::SearchableVec<widgets::AgentPickerOption>,
        >,
         _,
         cx| {
            let SelectEvent::Confirm(value) = event;
            let Some(name) = value.clone() else {
                return;
            };
            page.state = page
                .state
                .clone()
                .apply(IntegrationEvent::SelectAgent(Some(name.clone())));
            page.sync_rows(cx);
            cx.emit(crate::shell_counts::ShellStatus::SelectAgent(name));
            cx.notify();
        },
    )
}

pub fn build(
    window: &mut Window,
    cx: &mut Context<Studio>,
    seed: &PageSeed,
) -> Entity<IntegrationPage> {
    let mut state = IntegrationState::initial(&catalog::agent_display_names());
    if let Some(agent) = seed.selected_agent.as_ref().or(seed.selection.as_ref()) {
        state = state.apply(IntegrationEvent::SelectAgent(Some(agent.clone())));
    }
    let forge_home = catalog::forge_home();
    let root = catalog::user_root();
    let env = InstallEnv::collect();
    let exe = forge_exe(&env);
    let claude_command = claude_command(&env.path_entries);
    let rows_agent = state.selected_agent.clone();
    let snapshot = rows_agent
        .as_deref()
        .and_then(agent_ix_of)
        .map_or_else(catalog::IntegrationSnapshot::default, |ix| {
            catalog::scan_integration_rows(ix, &forge_home, &root, seed.project_root.as_deref())
        });
    let all_rows = snapshot.rows;
    let custom_error = snapshot.custom_error;
    let initial_rows = catalog::filter_integration_rows(&all_rows, StatusFilter::All, "");
    let highlight = match seed.nav.as_ref() {
        Some(NavTarget::AgentIntegration { highlight }) => highlight.clone(),
        _ => None,
    };
    let highlight_row_ix = highlight
        .as_deref()
        .and_then(|name| initial_rows.iter().position(|row| row.name == name));
    let studio = cx.entity().downgrade();
    cx.new(|cx| {
        let projects = seed.projects.clone();
        let initial_project = projects
            .iter()
            .position(|row| Some(&row.key) == seed.project_key.as_ref())
            .map(IndexPath::new);
        let project_select = cx.new(|cx| {
            SelectState::new(
                widgets::project_option_labels(&projects),
                initial_project,
                window,
                cx,
            )
        });
        let project_events = subscribe_project_select(&project_select, window, cx);
        let agent_picker = widgets::build_agent_picker_state(
            catalog::agent_picker_options(),
            state.selected_agent.as_deref(),
            window,
            cx,
        );
        let agent_events = subscribe_agent_picker(&agent_picker, window, cx);
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索条目…"));
        let search_events = subscribe_search_input(&search_input, cx);
        let page = cx.entity();
        let delegate = IntegrationDelegate {
            rows: initial_rows,
            highlighted_entry: highlight.clone(),
            project_name: seed.project_name.clone(),
            has_project: seed.project_root.is_some(),
            entry_width: px(ENTRY_DEFAULT_WIDTH),
            scope_width: px(SCOPE_DEFAULT_WIDTH),
            page: page.downgrade(),
        };
        let table = cx.new(|cx| TableState::new(delegate, window, cx));
        if let Some(row_ix) = highlight_row_ix {
            table.update(cx, |table, cx| {
                table.set_selected_row(row_ix, cx);
                table.scroll_to_row(row_ix, cx);
            });
        }
        IntegrationPage {
            state,
            forge_home,
            root,
            env,
            exe,
            claude_command,
            rows_agent,
            rows_project_root: seed.project_root.clone(),
            all_rows,
            custom_error,
            status_filter: StatusFilter::All,
            highlighted_entry: highlight,
            search_input,
            search_query: String::new(),
            table,
            projects,
            project_key: seed.project_key.clone(),
            project_name: seed.project_name.clone(),
            project_root: seed.project_root.clone(),
            studio: Some(studio),
            project_select,
            agent_picker,
            adopt_dialog: None,
            _project_events: project_events,
            _agent_events: agent_events,
            _search_events: search_events,
        }
    })
}

fn subscribe_project_select(
    project_select: &Entity<widgets::ProjectSelectState>,
    window: &mut Window,
    cx: &mut Context<IntegrationPage>,
) -> Subscription {
    cx.subscribe_in(
        project_select,
        window,
        |page,
         _,
         event: &SelectEvent<Vec<String>>,
         _: &mut Window,
         cx: &mut Context<IntegrationPage>| {
            let SelectEvent::Confirm(value) = event;
            let Some(label) = value else {
                return;
            };
            if let Some(ix) = widgets::project_option_labels(&page.projects)
                .iter()
                .position(|option| option == label)
                && let Some(pick) = &mut page.state.target
            {
                pick.project_key = Some(page.projects[ix].key.clone());
            }
            cx.notify();
        },
    )
}

fn subscribe_search_input(
    search_input: &Entity<InputState>,
    cx: &mut Context<IntegrationPage>,
) -> Subscription {
    cx.subscribe(
        search_input,
        |page, input, event: &InputEvent, cx: &mut Context<IntegrationPage>| {
            if matches!(event, InputEvent::Change) {
                page.search_query = input.read(cx).value().to_string();
                page.apply_filters(cx);
                cx.notify();
            }
        },
    )
}

impl IntegrationPage {
    #[must_use]
    pub fn state(&self) -> &IntegrationState {
        &self.state
    }

    fn selected_agent_ix(&self) -> Option<usize> {
        let name = self.state.selected_agent.as_deref()?;
        AGENTS
            .iter()
            .position(|agent| agent.definition().identity.display_name == name)
    }

    fn sync_path_column(&mut self, cx: &mut Context<Self>) {
        let viewport = self
            .table
            .read(cx)
            .horizontal_scroll_handle
            .bounds()
            .size
            .width;
        if viewport <= px(0.) {
            return;
        }
        let (entry_width, scope_width) = table_column_widths(viewport);
        self.table.update(cx, |table, cx| {
            let d = table.delegate_mut();
            if d.entry_width != entry_width || d.scope_width != scope_width {
                d.entry_width = entry_width;
                d.scope_width = scope_width;
                table.refresh(cx);
            }
        });
    }

    fn apply_filters(&mut self, cx: &mut Context<Self>) {
        let filtered = catalog::filter_integration_rows(
            &self.all_rows,
            self.status_filter,
            &self.search_query,
        );
        let project_name = self.project_name.clone();
        let has_project = self.project_root.is_some();
        let highlighted = self.highlighted_entry.clone();
        let highlight_ix = highlighted
            .as_deref()
            .and_then(|name| filtered.iter().position(|row| row.name == name));
        self.table.update(cx, |table, cx| {
            let d = table.delegate_mut();
            d.rows = filtered;
            d.highlighted_entry = highlighted;
            d.project_name = project_name;
            d.has_project = has_project;
            table.refresh(cx);
            if let Some(row_ix) = highlight_ix {
                table.set_selected_row(row_ix, cx);
            }
        });
    }

    fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.status_filter = StatusFilter::All;
        self.search_query.clear();
        self.search_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.apply_filters(cx);
        cx.notify();
    }

    fn sync_rows(&mut self, cx: &mut Context<Self>) {
        let Some(agent) = self.state.selected_agent.clone() else {
            return;
        };
        if self.rows_agent.as_deref() == Some(agent.as_str())
            && self.rows_project_root == self.project_root
        {
            return;
        }
        self.rows_agent = Some(agent);
        self.rows_project_root = self.project_root.clone();
        self.rescan(cx);
    }

    fn rescan(&mut self, cx: &mut Context<Self>) {
        let Some(agent_ix) = self.selected_agent_ix() else {
            return;
        };
        let snapshot = catalog::scan_integration_rows(
            agent_ix,
            &self.forge_home,
            &self.root,
            self.project_root.as_deref(),
        );
        self.all_rows = snapshot.rows;
        self.custom_error = snapshot.custom_error;
        self.apply_filters(cx);
    }

    fn rescan_with_toast(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rescan(cx);
        let agent = self.state.selected_agent.clone().unwrap_or_default();
        window.push_notification(Notification::info(format!("已完成 {agent} 磁盘扫描")), cx);
    }

    fn project_row(&self, key: Option<&str>) -> Option<crate::project_list::ProjectRow> {
        key.and_then(|key| self.projects.iter().find(|row| row.key == key).cloned())
    }

    /// 对话框所选项目 key → 项目根；无 key、清单未命中或夹具项目行路径为空
    /// 时不给根——项目级安装 fail-closed，绝不回落 cwd / 其他写径。
    fn install_root(&self, pick: &catalog::InstallTargetPick) -> Option<PathBuf> {
        match pick.scope {
            Scope::User => Some(self.env.home_root.clone()),
            Scope::Project => self
                .project_row(pick.project_key.as_deref())
                .map(|row| PathBuf::from(row.path))
                .or_else(|| self.project_root.clone())
                .filter(|root| !root.as_os_str().is_empty()),
        }
    }

    fn install_project_name(&self, pick: &catalog::InstallTargetPick) -> Option<String> {
        match pick.scope {
            Scope::User => None,
            Scope::Project => Some(
                self.project_row(pick.project_key.as_deref())
                    .map(|row| row.title)
                    .or_else(|| self.project_name.clone())
                    .unwrap_or_default(),
            ),
        }
    }

    #[expect(
        clippy::excessive_nesting,
        reason = "对话框闭包按渲染序装配：落点单选、项目下拉、落点路径列表同屏一体"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "对话框闭包按渲染序装配：落点单选、项目下拉、落点路径与标题一体成形"
    )]
    fn open_confirm(&mut self, action: RunAction, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.busy {
            return;
        }
        let pick = catalog::InstallTargetPick {
            scope: Scope::User,
            project_key: self.project_key.clone(),
        };
        self.state = self
            .state
            .clone()
            .apply(IntegrationEvent::OpenConfirm(action))
            .apply(IntegrationEvent::SetTarget(pick));
        cx.notify();
        let page = cx.entity().downgrade();
        let uninstall = action == RunAction::Uninstall;
        window.open_dialog(cx, move |dialog, _, cx: &mut App| {
            let Some(page_entity) = page.upgrade() else {
                return dialog.w(px(660.)).title("").child(v_flex());
            };
            let page_read = page_entity.read(cx);
            let display = page_read.state.selected_agent.clone().unwrap_or_default();
            let agent = page_read
                .state
                .selected_agent
                .as_deref()
                .and_then(agent_definition);
            let count = agent.map_or(0, |_| SKILLS.len() + EXPERTS.len());
            let Some(pick) = page_read.state.target.clone() else {
                return dialog.w(px(660.)).title("").child(v_flex());
            };
            let has_project = page_read
                .project_root
                .as_deref()
                .is_some_and(|root| !root.as_os_str().is_empty());
            let root = page_read.install_root(&pick);
            let project_name = page_read.install_project_name(&pick);
            let ok_label = if uninstall {
                format!("执行卸载 ({count})")
            } else {
                format!("执行安装 ({count})")
            };
            let ok_id = if uninstall {
                "confirm-uninstall"
            } else {
                "confirm-install"
            };
            let busy_note = if uninstall {
                "将从所选落点移除全部 Forge 托管的技能与专家档案，外部自建内容不受影响。"
            } else {
                "将把全部 Forge 托管的技能与专家写入所选落点，外部自建内容不受影响。"
            };
            let title = match pick.scope {
                Scope::Project => format!(
                    "将 全部技能与专家 安装到项目 {}，供 {display} 使用",
                    project_name.unwrap_or_default()
                ),
                Scope::User => {
                    format!("将 全部技能与专家 安装到用户目录，供 {display} 在所有项目使用")
                }
            };
            let scope_choice = match pick.scope {
                Scope::Project => widgets::ScopeChoice::Project,
                Scope::User => widgets::ScopeChoice::User,
            };
            let agent_ix = page_read.selected_agent_ix();
            let mut body = v_flex().p_4().gap_2();
            body = body.child(div().text_size(px(12.)).child(busy_note));
            body = body.child(widgets::scope_choice_row(cx, scope_choice, has_project, {
                let page = page.clone();
                move |choice: widgets::ScopeChoice, _: &mut Window, cx: &mut App| {
                    page.update(cx, |page, cx| {
                        if let Some(pick) = &mut page.state.target {
                            pick.scope = match choice {
                                widgets::ScopeChoice::Project => Scope::Project,
                                widgets::ScopeChoice::User => Scope::User,
                            };
                        }
                        cx.notify();
                    })
                    .ok();
                }
            }));
            if scope_choice == widgets::ScopeChoice::Project {
                body = body.child(widgets::project_select(
                    &page_read.project_select.clone(),
                    "integration-project-select",
                ));
                if root.is_none() {
                    // 夹具/登记项目无根：项目级安装 fail-closed，绝不回落 cwd。
                    body = body.child(widgets::warning_alert(
                        "integration-no-project-root",
                        "该项目没有工作目录根：请先为项目绑定工作目录，或改选用户级",
                    ));
                }
            }
            let rows: Vec<(String, PathBuf)> = match agent_ix.zip(root.as_ref()) {
                Some((ix, root)) => vec![
                    (
                        format!("{display} 技能"),
                        catalog::install_target_path(CapabilityKind::Skill, ix, pick.scope, root),
                    ),
                    (
                        format!("{display} 专家"),
                        catalog::install_target_path(CapabilityKind::Expert, ix, pick.scope, root),
                    ),
                ],
                None => Vec::new(),
            };
            body = body.child(widgets::target_path_rows(cx, "integration-targets", &rows));
            let ok_enabled = pick.scope == Scope::User || root.is_some();
            let page_ok = page.clone();
            dialog
                .w(px(660.))
                .title(title)
                .child(body)
                .footer(widgets::dialog_footer_buttons(
                    "dialog-cancel",
                    ok_id,
                    ok_label,
                    move |button| button.primary().disabled(!ok_enabled),
                    move |_, window, cx| {
                        page_ok
                            .update(cx, |page, cx| {
                                page.begin_run(agent_ix, uninstall, window, cx);
                            })
                            .ok();
                    },
                ))
                .on_ok({
                    let page = page.clone();
                    move |_, window, cx| {
                        page.update(cx, |page, cx| {
                            page.begin_run(agent_ix, uninstall, window, cx);
                        })
                        .ok();
                        true
                    }
                })
                .on_cancel({
                    let page = page.clone();
                    move |_, _, cx| {
                        let _ = page.update(cx, IntegrationPage::cancel_confirm);
                        true
                    }
                })
        });
    }

    fn cancel_confirm(&mut self, cx: &mut Context<Self>) {
        self.state = self.state.clone().apply(IntegrationEvent::CancelConfirm);
        cx.notify();
    }

    fn close_adopt_dialog(&mut self, cx: &mut Context<Self>) {
        self.adopt_dialog = None;
        cx.notify();
    }

    #[expect(
        clippy::too_many_lines,
        reason = "纳管确认框按渲染序装配名称校验、同步托管复选框与提交态"
    )]
    fn open_adopt_dialog(
        &mut self,
        row: &IntegrationRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(agent_ix) = self.selected_agent_ix() else {
            return;
        };
        let Some(agent) = AGENTS.get(agent_ix).copied() else {
            return;
        };
        let Some(scope) = row.adopt_scope() else {
            return;
        };
        let kind = match row.kind {
            IntegrationKind::Skill => CapabilityKind::Skill,
            IntegrationKind::Expert => CapabilityKind::Expert,
            IntegrationKind::Hook | IntegrationKind::Mcp => return,
        };
        let scope_root = match scope {
            Scope::User => self.root.clone(),
            Scope::Project => match &self.project_root {
                Some(root) if !root.as_os_str().is_empty() => root.clone(),
                _ => return,
            },
        };
        let source_path = match scope {
            Scope::User => row.user.path.clone(),
            Scope::Project => row.project.path.clone(),
        }
        .unwrap_or_default();
        let existing_custom = catalog::import::custom_names_in(&self.forge_home, kind);
        let initial_name = row.name.clone();
        let name_input = cx.new(|cx| {
            let mut input =
                InputState::new(window, cx).placeholder("输入正本名称（小写字母、数字、连字符）");
            input.set_value(&initial_name, window, cx);
            input
        });
        let page_weak = cx.entity().downgrade();
        let dialog_state = cx.new(|cx| {
            let name_events = cx.subscribe(
                &name_input,
                move |state: &mut AdoptDialogState, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        state.submit_error = None;
                        cx.notify();
                        let _ = page_weak.update(cx, |_, cx| cx.notify());
                    }
                },
            );
            AdoptDialogState {
                kind,
                agent,
                scope,
                scope_root,
                source_name: row.name.clone(),
                source_path,
                name_input,
                sync_install: true,
                existing_custom,
                busy: false,
                submit_error: None,
                _name_events: name_events,
            }
        });
        self.adopt_dialog = Some(dialog_state.clone());
        cx.notify();

        let page = cx.entity().downgrade();
        let kind_label = row.kind.label();
        let source_display = row.name.clone();
        window.open_dialog(cx, move |dialog, _, cx: &mut App| {
            let state_read = dialog_state.read(cx);
            let name_input = state_read.name_input.clone();
            let sync_install = state_read.sync_install;
            let busy = state_read.busy;
            let name_error = state_read.validation_error(cx);
            let submit_error = state_read.submit_error.clone();
            let source_path_text = state_read.source_path.display().to_string();
            let scope_label = match state_read.scope {
                Scope::User => "用户级",
                Scope::Project => "项目级",
            };
            let can_confirm = !busy && name_error.is_none();

            let mut body = v_flex()
                .id("adopt-dialog-body")
                .test_support()
                .p_4()
                .gap_3()
                .child(widgets::kv_row(
                    cx,
                    "来源位置",
                    div()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(px(11.5))
                        .text_ellipsis()
                        .child(format!("{scope_label} · {source_path_text}")),
                ))
                .child(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(cx.theme().muted_foreground)
                                .child("正本名称"),
                        )
                        .child(
                            InputGroup::new("adopt-name-group")
                                .input(Input::new(&name_input).w_full())
                                .disabled(busy)
                                .invalid(name_error.is_some()),
                        ),
                );
            if let Some(msg) = name_error {
                body = body.child(widgets::warning_alert("adopt-name-warning", msg));
            }
            let state_for_check = dialog_state.clone();
            body = body.child(
                Checkbox::new("adopt-sync-install")
                    .checked(sync_install)
                    .disabled(busy)
                    .label("同时同步托管落盘")
                    .on_click(move |checked, _, cx| {
                        state_for_check.update(cx, |s, cx| {
                            s.sync_install = *checked;
                            cx.notify();
                        });
                    }),
            );
            if busy {
                body = body.child(
                    h_flex()
                        .id("adopt-busy")
                        .test_support()
                        .items_center()
                        .gap_2()
                        .child(Spinner::new().small())
                        .child(div().text_size(px(12.)).child("正在纳管…")),
                );
            }
            if let Some(err) = submit_error {
                body = body.child(widgets::danger_alert("adopt-submit-error", err));
            }

            let page_confirm = page.clone();
            let page_ok = page.clone();
            let page_cancel = page.clone();
            let page_cancel_btn = page.clone();
            let footer = DialogFooter::new()
                .gap_2()
                .child(
                    Button::new("adopt-cancel")
                        .small()
                        .label("取消")
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            let _ = page_cancel_btn.update(cx, IntegrationPage::close_adopt_dialog);
                            window.close_dialog(cx);
                        }),
                )
                .child(
                    Button::new("adopt-confirm")
                        .primary()
                        .small()
                        .label("确认纳管")
                        .disabled(!can_confirm)
                        .on_click(move |_, window, cx| {
                            let _ = page_confirm.update(cx, |page, cx| {
                                page.submit_adopt(window, cx);
                            });
                        }),
                );

            dialog
                .w(px(560.))
                .title(format!("纳管外部{kind_label}「{source_display}」"))
                .child(body)
                .footer(footer)
                .on_ok(move |_, window, cx| {
                    let _ = page_ok.update(cx, |page, cx| {
                        page.submit_adopt(window, cx);
                    });
                    false
                })
                .on_cancel(move |_, _, cx| {
                    let _ = page_cancel.update(cx, IntegrationPage::close_adopt_dialog);
                    true
                })
        });
    }

    fn submit_adopt(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog_entity) = self.adopt_dialog.clone() else {
            return;
        };
        let (kind, agent, scope, scope_root, source_name, target_name, sync_install) = {
            let state = dialog_entity.read(cx);
            if state.busy || state.validation_error(cx).is_some() {
                return;
            }
            (
                state.kind,
                state.agent,
                state.scope,
                state.scope_root.clone(),
                state.source_name.clone(),
                state.current_name(cx),
                state.sync_install,
            )
        };
        let Some(agent_ix) = self.selected_agent_ix() else {
            return;
        };
        dialog_entity.update(cx, |state, cx| {
            state.busy = true;
            state.submit_error = None;
            cx.notify();
        });

        let forge_home = self.forge_home.clone();
        let user_root = self.root.clone();
        let project_root = self.project_root.clone();
        let kind_label = match kind {
            CapabilityKind::Skill => "技能",
            CapabilityKind::Expert => "专家",
        };
        let target_for_bg = target_name.clone();
        cx.spawn(async move |page, cx| {
            let result = cx
                .background_spawn(async move {
                    let outcome = catalog::import::adopt_external(
                        &forge_home,
                        agent,
                        scope,
                        &scope_root,
                        kind,
                        &source_name,
                        &target_for_bg,
                        sync_install,
                    )?;
                    let snapshot = catalog::scan_integration_rows(
                        agent_ix,
                        &forge_home,
                        &user_root,
                        project_root.as_deref(),
                    );
                    Ok::<_, forge_agents::ImportError>((outcome, snapshot))
                })
                .await;

            let _ = page.update_in(cx, |page, window, cx| match result {
                Ok((outcome, snapshot)) => {
                    page.all_rows = snapshot.rows;
                    page.custom_error = snapshot.custom_error;
                    page.apply_filters(cx);
                    page.adopt_dialog = None;
                    window.close_dialog(cx);
                    let message = if sync_install {
                        format!("已纳管{kind_label}「{}」并同步托管落盘", outcome.name)
                    } else {
                        format!(
                            "已纳管{kind_label}「{}」为正本（原文件未改动）",
                            outcome.name
                        )
                    };
                    window.push_notification(Notification::success(message), cx);
                    cx.notify();
                }
                Err(error) => {
                    let msg = catalog::import::error_message(&error, Some(&target_name));
                    dialog_entity.update(cx, |state, cx| {
                        state.busy = false;
                        state.submit_error = Some(msg);
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }

    fn begin_run(
        &mut self,
        agent_ix: Option<usize>,
        uninstall: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(agent_ix) = agent_ix else {
            return;
        };
        let Some(pick) = self.state.target.clone() else {
            return;
        };
        let scope = pick.scope;
        let target_key = pick.project_key.clone();
        let target_name = self.install_project_name(&pick);
        let Some(root) = self.install_root(&pick) else {
            // fail-closed：项目无根不落任何写径。
            window.push_notification(
                Notification::error("该项目没有工作目录根，项目级安装未执行"),
                cx,
            );
            return;
        };
        self.state = self
            .state
            .clone()
            .apply(IntegrationEvent::BeginRun(RunAction::of(uninstall)));
        cx.notify();
        let env = self.env.clone();
        let exe = self.exe.clone();
        let claude_command = self
            .claude_command
            .as_ref()
            .map(|command| command.to_string_lossy().into_owned());
        let studio = self.studio.clone();
        let current_key = self.project_key.clone();
        cx.spawn(async move |page, cx| {
            let outcome = cx
                .background_spawn(async move {
                    match exe {
                        Some(exe) => {
                            let (result, lines) = perform(
                                agent_ix,
                                uninstall,
                                scope,
                                &root,
                                &env,
                                &exe,
                                claude_command.as_deref(),
                            );
                            RunOutcome {
                                action: RunAction::of(uninstall),
                                error: result.err().map(|error| error.to_string()),
                                lines,
                            }
                        }
                        None => RunOutcome {
                            action: RunAction::of(uninstall),
                            error: Some("未找到 forge 可执行文件，安装未执行".into()),
                            lines: Vec::new(),
                        },
                    }
                })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                Self::push_run_toasts(
                    agent_ix,
                    uninstall,
                    scope,
                    target_key.clone(),
                    target_name.as_deref(),
                    current_key.as_deref(),
                    studio.clone(),
                    &outcome,
                    window,
                    cx,
                );
                page.rescan(cx);
                page.state = page
                    .state
                    .clone()
                    .apply(IntegrationEvent::FinishRun(outcome));
                cx.notify();
            });
        })
        .detach();
    }

    /// 写径回流：该 Agent 恰一条 toast（挂窗口不挂页面），失败不影响其余 Agent。
    #[expect(
        clippy::too_many_arguments,
        reason = "toast 取数面逐项传入，收拢成结构只是换个地方堆参数"
    )]
    fn push_run_toasts(
        agent_ix: usize,
        uninstall: bool,
        scope: Scope,
        target_key: Option<String>,
        target_name: Option<&str>,
        current_key: Option<&str>,
        studio: Option<WeakEntity<Studio>>,
        outcome: &RunOutcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let agent = AGENTS
            .get(agent_ix)
            .map_or("", |agent| agent.definition().identity.display_name);
        let hints = AGENTS
            .get(agent_ix)
            .map_or(&[] as &[(forge_agents::HintScope, &'static str)], |agent| {
                agent.definition().install.hints
            });
        let failure = outcome.error.as_deref();
        let switchable =
            toast_switchable(scope, target_key.as_deref(), current_key) && studio.is_some();
        let text = catalog::toast_copy(&catalog::ToastCopy {
            capability: "全部技能与专家",
            agent,
            scope,
            project_name: target_name,
            uninstall,
            failure,
            backed_up: catalog::emit_has_prefix(&outcome.lines, catalog::EMIT_BACKUP_PREFIX),
            host_hint: failure.is_none() && catalog::emit_host_hint(&outcome.lines, hints, scope),
            mcp_skipped: catalog::emit_has_prefix(&outcome.lines, catalog::EMIT_MCP_SKIP_PREFIX),
            switch_hint: switchable && failure.is_none(),
        });
        let note = if failure.is_some() {
            Notification::error(text)
        } else {
            Notification::success(text)
        };
        let note = if switchable && failure.is_none() {
            match (studio, target_key) {
                (Some(studio), Some(key)) => note.on_click(move |_, _, cx| {
                    studio
                        .update(cx, |studio, cx| {
                            studio.jump_for_toast(&key, PageId::Integration, cx);
                        })
                        .ok();
                }),
                _ => note,
            }
        } else {
            note
        };
        window.push_notification(note, cx);
    }

    fn render_toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let forge_found = self.exe.is_some();
        let filter_ix = self.status_filter.index();
        h_flex()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px(px(12.))
            .py(px(8.))
            .border_b_1()
            .border_color(theme.border)
            .child(
                Button::new("install-to-agent")
                    .primary()
                    .small()
                    .label("安装到此 Agent")
                    .disabled(!self.state.install_enabled(forge_found))
                    .on_click(cx.listener(|page, _, window, cx| {
                        page.open_confirm(RunAction::Install, window, cx);
                    })),
            )
            .child(
                Button::new("uninstall-from-agent")
                    .outline()
                    .small()
                    .label("从此 Agent 卸载")
                    .disabled(!self.state.uninstall_enabled())
                    .on_click(cx.listener(|page, _, window, cx| {
                        page.open_confirm(RunAction::Uninstall, window, cx);
                    })),
            )
            .child(
                div()
                    .id("integration-filter-bar")
                    .test_support()
                    .child(widgets::segmented(
                        "integration-filter",
                        &StatusFilter::LABELS,
                        filter_ix,
                        cx.listener(|page, ix: &usize, _, cx| {
                            page.status_filter = StatusFilter::from_index(*ix);
                            page.apply_filters(cx);
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .id("integration-search-bar")
                    .test_support()
                    .child(widgets::search_input(
                        &self.search_input,
                        180.,
                        "integration-search-input",
                    )),
            )
            .when(!forge_found, |row| {
                row.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(muted)
                        .child("未找到 forge 可执行文件（同目录与 PATH），无法执行安装"),
                )
            })
            .child(
                div()
                    .flex_1()
                    .child(
                        Button::new("rescan-disk")
                            .ghost()
                            .small()
                            .label("↻ 重新扫描磁盘")
                            .on_click(cx.listener(|page, _, window, cx| {
                                page.rescan_with_toast(window, cx);
                                cx.notify();
                            })),
                    )
                    .flex()
                    .justify_end(),
            )
    }

    fn render_agent_cards(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.state.selected_agent.clone();
        let cards = agent_cards(&self.root);
        if cards.is_empty() {
            // 空态（ui-shape §0.5）：磁盘上没有接入的 Agent——给重新扫描入口。
            let rescan = cx.listener(|page, _, window, cx| {
                page.rescan_with_toast(window, cx);
                cx.notify();
            });
            return v_flex()
                .id("agent-list")
                .test_support()
                .flex_shrink_0()
                .self_stretch()
                .child(widgets::empty_next(
                    cx,
                    "agent-list-empty",
                    "还没有接入的 agent",
                    Some(
                        widgets::next_step_button("agent-list-rescan", "重新扫描磁盘")
                            .on_click(rescan)
                            .into_any_element(),
                    ),
                ));
        }
        div()
            .id("agent-list")
            .test_support()
            .flex_shrink_0()
            .self_stretch()
            .child(
                v_flex()
                    .w(crate::common::pager::LEFT_RAIL_WIDTH)
                    .overflow_y_scrollbar()
                    .id("agent-list-scroll")
                    .py(px(6.))
                    .px(px(6.))
                    .children(cards.into_iter().enumerate().map(move |(ix, card)| {
                        let display_name = card.display_name;
                        let is_active = selected.as_deref() == Some(display_name);
                        let badge = if card.missing == 0 {
                            widgets::pill(cx, widgets::PillVariant::Green, "全部已装")
                                .into_any_element()
                        } else {
                            widgets::pill(
                                cx,
                                widgets::PillVariant::Default,
                                format!("未装 {} 项", card.missing),
                            )
                            .into_any_element()
                        };
                        let base_dir = card.base_dir.display().to_string();
                        let on_select = cx.listener(move |page, _, window, cx| {
                            page.state = page.state.clone().apply(IntegrationEvent::SelectAgent(
                                Some(display_name.to_string()),
                            ));
                            widgets::sync_agent_picker_selection(
                                &page.agent_picker,
                                Some(display_name),
                                window,
                                cx,
                            );
                            cx.emit(crate::shell_counts::ShellStatus::SelectAgent(
                                display_name.to_string(),
                            ));
                            cx.notify();
                        });
                        widgets::entry_card(
                            cx,
                            widgets::EntryCard {
                                index: ix,
                                active: is_active,
                                name: display_name,
                                description: &base_dir,
                                builtin: false,
                                badges: badge,
                                toggle: None,
                            },
                            on_select,
                        )
                    })),
            )
    }
}

impl Render for IntegrationPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_path_column(cx);
        self.sync_rows(cx);
        let theme = cx.theme().clone();
        let filtered_empty = self.table.read(cx).delegate().rows.is_empty();
        let has_active_filter =
            self.status_filter != StatusFilter::All || !self.search_query.trim().is_empty();
        let right_pane = v_flex()
            .flex_1()
            .self_stretch()
            .min_w_0()
            .min_h_0()
            .border_l_1()
            .border_color(theme.border)
            .when_some(self.custom_error.as_deref(), |col, err| {
                col.child(
                    div()
                        .px(px(12.))
                        .pt(px(8.))
                        .child(widgets::warning_alert("integration-scan-warning", err)),
                )
            })
            .child(if filtered_empty {
                let clear = has_active_filter.then(|| {
                    widgets::next_step_button("integration-clear-filter", "清除筛选")
                        .on_click(cx.listener(|page, _, window, cx| {
                            page.clear_filters(window, cx);
                        }))
                        .into_any_element()
                });
                let message = if has_active_filter {
                    "当前筛选无匹配"
                } else {
                    "暂无条目"
                };
                div()
                    .id("integration-table-empty")
                    .test_support()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(widgets::empty_next(
                        cx,
                        "integration-empty-state",
                        message,
                        clear,
                    ))
                    .into_any_element()
            } else {
                let _ = window;
                DataTable::new(&self.table).into_any_element()
            });

        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(widgets::page_header(
                cx,
                "集成总览",
                "查看各 Agent 实际安装了什么",
                widgets::agent_picker(
                    cx,
                    &self.agent_picker,
                    "integration-agent-picker",
                    widgets::AgentPickerVariant::Full,
                ),
            ))
            .child(self.render_toolbar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_agent_cards(cx))
                    .child(right_pane),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use forge_agents::EXPERTS;
    use tempfile::tempdir;

    use super::*;
    use crate::catalog::IntegrationOrigin;

    fn registry_agent_ix() -> usize {
        AGENTS
            .iter()
            .position(|agent| {
                agent.definition().install.user.mcp.format == forge_agents::McpFormat::Registry
            })
            .expect("清单应含 Registry 形态的 Agent")
    }

    fn json_agent_ix() -> usize {
        AGENTS
            .iter()
            .position(|agent| {
                agent.definition().install.user.mcp.format != forge_agents::McpFormat::Registry
            })
            .expect("清单应含非 Registry 形态的 Agent")
    }

    #[test]
    fn table_column_widths_scale_and_clamp() {
        let (entry_w, scope_w) = table_column_widths(px(1084.));
        assert!(entry_w >= px(ENTRY_MIN_WIDTH));
        assert!(scope_w >= px(SCOPE_MIN_WIDTH));
        let (narrow_entry, narrow_scope) = table_column_widths(px(300.));
        assert_eq!(narrow_entry, px(ENTRY_MIN_WIDTH));
        assert_eq!(narrow_scope, px(SCOPE_MIN_WIDTH));
    }

    #[test]
    fn initial_state_selects_first_agent() {
        let state = IntegrationState::initial(&["Claude Code", "Codex"]);
        assert_eq!(state.selected_agent.as_deref(), Some("Claude Code"));
        assert!(!state.busy);
        assert_eq!(state.pending, None);
        assert_eq!(state.target, None);
    }

    #[test]
    fn select_agent_records_selection() {
        let state = IntegrationState::initial(&["A"])
            .apply(IntegrationEvent::SelectAgent(Some("B".into())));
        assert_eq!(state.selected_agent.as_deref(), Some("B"));
    }

    #[test]
    fn selection_can_be_cleared() {
        let state = IntegrationState::initial(&["A"])
            .apply(IntegrationEvent::SelectAgent(Some("B".into())))
            .apply(IntegrationEvent::SelectAgent(None));
        assert_eq!(state.selected_agent, None);
    }

    #[test]
    fn confirm_open_and_cancel_track_pending() {
        let state = IntegrationState::initial(&["A"])
            .apply(IntegrationEvent::OpenConfirm(RunAction::Install));
        assert_eq!(state.pending, Some(RunAction::Install));
        assert!(!state.install_enabled(true), "确认对话框开着时按钮禁用");
        assert!(!state.uninstall_enabled());
        let state = state.apply(IntegrationEvent::CancelConfirm);
        assert_eq!(state.pending, None);
    }

    #[test]
    fn busy_blocks_everything_until_finish() {
        let pick = catalog::InstallTargetPick {
            scope: Scope::User,
            project_key: None,
        };
        let state = IntegrationState::initial(&["A"])
            .apply(IntegrationEvent::OpenConfirm(RunAction::Install))
            .apply(IntegrationEvent::SetTarget(pick.clone()));
        assert_eq!(state.target, Some(pick));
        let state = state.apply(IntegrationEvent::BeginRun(RunAction::Install));
        assert!(state.busy);
        assert_eq!(state.pending, None, "开始执行时对话框应已关闭");
        assert_eq!(state.target, None, "开始执行时落点选择一并关闭");
        assert!(!state.install_enabled(true));
        assert!(!state.uninstall_enabled());

        let state = state.apply(IntegrationEvent::OpenConfirm(RunAction::Uninstall));
        assert_eq!(state.pending, None, "执行期间不开新确认");

        let state = state.apply(IntegrationEvent::FinishRun(RunOutcome {
            action: RunAction::Install,
            error: Some("boom".into()),
            lines: vec![(true, "写入完成".into())],
        }));
        assert!(!state.busy);
        assert!(state.install_enabled(true));
        assert!(state.uninstall_enabled());
    }

    #[test]
    fn toast_switchable_only_for_other_project_target() {
        assert!(toast_switchable(
            Scope::Project,
            Some("proj-b"),
            Some("proj-a")
        ));
        assert!(
            !toast_switchable(Scope::Project, Some("proj-a"), Some("proj-a")),
            "所选项目即当前项目时不可跳转"
        );
        assert!(
            !toast_switchable(Scope::Project, None, Some("proj-a")),
            "无所选项目时不可跳转"
        );
        assert!(
            !toast_switchable(Scope::User, Some("proj-b"), Some("proj-a")),
            "用户级落点不可跳转"
        );
        assert!(!toast_switchable(Scope::User, Some("proj-b"), None));
    }

    #[test]
    fn install_requires_forge_executable() {
        let state = IntegrationState::initial(&["A"]);
        assert!(!state.install_enabled(false), "exe 缺失时安装禁用");
        assert!(state.install_enabled(true));
        assert!(state.uninstall_enabled(), "卸载不依赖 forge 可执行文件");
    }

    #[test]
    fn run_action_labels_follow_uninstall_flag() {
        assert_eq!(RunAction::of(false), RunAction::Install);
        assert_eq!(RunAction::of(false).label(), "安装");
        assert_eq!(RunAction::of(true), RunAction::Uninstall);
        assert_eq!(RunAction::of(true).label(), "卸载");
    }

    #[test]
    fn perform_installs_assets_in_process_and_reports_lines() {
        let agent_ix = json_agent_ix();
        let home = tempdir().expect("临时 HOME");
        let project = tempdir().expect("临时项目");
        let env = InstallEnv {
            home_root: home.path().to_path_buf(),
            base_dir: PathBuf::new(),
            path_entries: Vec::new(),
        };
        let exe = home.path().join("forge.exe");
        let (result, lines) = perform(
            agent_ix,
            false,
            Scope::User,
            project.path(),
            &env,
            &exe,
            None,
        );
        let definition = AGENTS[agent_ix].definition();
        let skill = definition
            .install
            .user
            .skill_dir
            .resolve(home.path())
            .join(SKILLS[0].0)
            .join("SKILL.md");
        assert!(skill.is_file(), "进程内安装应落盘技能：{result:?}");
        result.expect("非 claude 登记形态的 Agent 安装应成功");
        assert!(
            lines.iter().any(|(stdout, _)| *stdout),
            "安装过程应逐条产生 emit 行，不静默：{lines:?}"
        );
    }

    #[test]
    fn perform_project_scope_writes_project_root_not_user_root() {
        let agent_ix = json_agent_ix();
        let home = tempdir().expect("临时 HOME");
        let project = tempdir().expect("临时项目");
        let env = InstallEnv {
            home_root: home.path().to_path_buf(),
            base_dir: PathBuf::new(),
            path_entries: Vec::new(),
        };
        let exe = home.path().join("forge.exe");
        let (result, _) = perform(
            agent_ix,
            false,
            Scope::Project,
            project.path(),
            &env,
            &exe,
            None,
        );
        result.expect("项目级安装应成功");
        let definition = AGENTS[agent_ix].definition();
        let project_skill = definition
            .install
            .layout(Scope::Project)
            .skill_dir
            .resolve(project.path())
            .join(SKILLS[0].0)
            .join("SKILL.md");
        let user_skill = definition
            .install
            .user
            .skill_dir
            .resolve(home.path())
            .join(SKILLS[0].0)
            .join("SKILL.md");
        assert!(project_skill.is_file(), "项目级安装应写所选项目根");
        assert!(!user_skill.is_file(), "项目级安装不写用户根");
        let (uninstalled, _) = perform(
            agent_ix,
            true,
            Scope::Project,
            project.path(),
            &env,
            &exe,
            None,
        );
        uninstalled.expect("按所选落点卸载应成功");
        assert!(!project_skill.is_file(), "项目级卸载移除项目落点");
    }

    #[test]
    fn perform_uninstall_reports_each_line() {
        let agent_ix = json_agent_ix();
        let home = tempdir().expect("临时 HOME");
        let project = tempdir().expect("临时项目");
        let env = InstallEnv {
            home_root: home.path().to_path_buf(),
            base_dir: PathBuf::new(),
            path_entries: Vec::new(),
        };
        let exe = home.path().join("forge.exe");
        let (installed, _) = perform(
            agent_ix,
            false,
            Scope::User,
            project.path(),
            &env,
            &exe,
            None,
        );
        installed.expect("安装应成功");
        let (result, lines) = perform(
            agent_ix,
            true,
            Scope::User,
            project.path(),
            &env,
            &exe,
            None,
        );
        result.expect("卸载应成功");
        let definition = AGENTS[agent_ix].definition();
        let skill = definition
            .install
            .user
            .skill_dir
            .resolve(home.path())
            .join(SKILLS[0].0)
            .join("SKILL.md");
        assert!(!skill.is_file(), "卸载后技能应移除");
        assert!(
            lines.iter().any(|(stdout, _)| *stdout),
            "卸载应有 stdout emit 行回流：{lines:?}"
        );
    }

    #[test]
    fn perform_surfaces_registry_failure_as_error_line() {
        let agent_ix = registry_agent_ix();
        let home = tempdir().expect("临时 HOME");
        let project = tempdir().expect("临时项目");
        let env = InstallEnv {
            home_root: home.path().to_path_buf(),
            base_dir: PathBuf::new(),
            path_entries: Vec::new(),
        };
        let exe = home.path().join("forge.exe");
        let (result, lines) = perform(
            agent_ix,
            false,
            Scope::User,
            project.path(),
            &env,
            &exe,
            None,
        );
        let error = result.expect_err("claude 缺席时登记应显式报错");
        assert!(
            matches!(error, InstallError::Registry(_)),
            "缺席登记应报 Registry typed 变体：{error:?}"
        );
        assert!(
            lines.iter().any(|(stdout, _)| !*stdout),
            "失败必须以失败行呈现，不静默"
        );
    }

    #[test]
    fn perform_rejects_unknown_agent_index() {
        let env = InstallEnv::default();
        let (result, lines) = perform(
            AGENTS.len(),
            false,
            Scope::User,
            Path::new("."),
            &env,
            Path::new("forge"),
            None,
        );
        let error = result.expect_err("未知序号应报错");
        assert!(
            matches!(error, InstallError::Io(ref e) if e.to_string().contains("未知的 Agent 序号")),
            "未知序号应报显式错误：{lines:?}"
        );
        assert_eq!(lines.len(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn forge_exe_uses_locate_forge_over_env_entries() {
        let base = tempdir().expect("base tempdir");
        let path_dir = tempdir().expect("path tempdir");
        fs::write(base.path().join("forge.exe"), "").expect("write forge");
        let env = InstallEnv {
            base_dir: base.path().to_path_buf(),
            path_entries: vec![path_dir.path().to_path_buf()],
            ..InstallEnv::default()
        };
        assert_eq!(forge_exe(&env), Some(base.path().join("forge.exe")));

        let empty = InstallEnv {
            base_dir: base.path().to_path_buf(),
            path_entries: vec![path_dir.path().to_path_buf()],
            ..InstallEnv::default()
        };
        fs::remove_file(base.path().join("forge.exe")).expect("remove forge");
        assert_eq!(forge_exe(&empty), None, "都找不到时为 None，不回退自身");
    }

    #[cfg(not(windows))]
    #[test]
    fn forge_exe_uses_locate_forge_over_env_entries() {
        let base = tempdir().expect("base tempdir");
        let path_dir = tempdir().expect("path tempdir");
        let exe = base.path().join("forge");
        fs::write(&exe, "").expect("write forge");
        let env = InstallEnv {
            base_dir: base.path().to_path_buf(),
            path_entries: vec![path_dir.path().to_path_buf()],
            ..InstallEnv::default()
        };
        assert_eq!(forge_exe(&env), Some(exe.clone()));

        let empty = InstallEnv {
            base_dir: base.path().to_path_buf(),
            path_entries: vec![path_dir.path().to_path_buf()],
            ..InstallEnv::default()
        };
        fs::remove_file(&exe).expect("remove forge");
        assert_eq!(forge_exe(&empty), None, "都找不到时为 None，不回退自身");
    }

    #[cfg(windows)]
    #[test]
    fn claude_command_scans_path_entries_only() {
        let dir = tempdir().expect("path tempdir");
        assert_eq!(claude_command(&[dir.path().to_path_buf()]), None);
        fs::write(dir.path().join("claude.exe"), "").expect("write claude");
        assert_eq!(
            claude_command(&[dir.path().to_path_buf()]),
            Some(dir.path().join("claude.exe"))
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn claude_command_scans_path_entries_only() {
        let dir = tempdir().expect("path tempdir");
        assert_eq!(claude_command(&[dir.path().to_path_buf()]), None);
        let exe = dir.path().join("claude");
        fs::write(&exe, "").expect("write claude");
        assert_eq!(claude_command(&[dir.path().to_path_buf()]), Some(exe));
    }

    #[test]
    fn user_base_dir_takes_the_layout_top_directory() {
        let dir = tempdir().expect("home tempdir");
        let claude = AGENTS
            .iter()
            .map(|agent| agent.definition())
            .find(|definition| definition.install.user.skill_dir.0.starts_with(".claude/"))
            .expect("claude definition");
        assert_eq!(
            user_base_dir(claude, dir.path()),
            dir.path().join(".claude")
        );
    }

    #[test]
    fn nav_event_routes_canonical_skill_and_expert_only() {
        let skill = IntegrationRow {
            kind: IntegrationKind::Skill,
            origin: IntegrationOrigin::Builtin,
            name: "to-spec".into(),
            summary: String::new(),
            user: ScopeCell::absent(),
            project: ScopeCell::no_project(),
        };
        let expert = IntegrationRow {
            kind: IntegrationKind::Expert,
            origin: IntegrationOrigin::Custom,
            name: "grilling".into(),
            summary: String::new(),
            user: ScopeCell::absent(),
            project: ScopeCell::no_project(),
        };
        let ext_hook = IntegrationRow {
            kind: IntegrationKind::Hook,
            origin: IntegrationOrigin::External,
            name: "Stop".into(),
            summary: "echo hi".into(),
            user: ScopeCell::absent(),
            project: ScopeCell::no_project(),
        };
        let ext_mcp = IntegrationRow {
            kind: IntegrationKind::Mcp,
            origin: IntegrationOrigin::External,
            name: "github".into(),
            summary: "npx".into(),
            user: ScopeCell::absent(),
            project: ScopeCell::no_project(),
        };
        assert_eq!(
            nav_event_of(&skill),
            Some(NavEvent {
                target: NavTarget::Selection(SelectionKind::Skill),
                selection: Some("to-spec".into()),
            })
        );
        assert_eq!(
            nav_event_of(&expert),
            Some(NavEvent {
                target: NavTarget::Selection(SelectionKind::Expert),
                selection: Some("grilling".into()),
            })
        );
        assert_eq!(nav_event_of(&ext_hook), None);
        assert_eq!(nav_event_of(&ext_mcp), None);
    }

    #[test]
    fn agent_definition_resolves_by_display_name_only() {
        let names: Vec<&str> = AGENTS
            .iter()
            .map(|agent| agent.definition().identity.display_name)
            .collect();
        for name in &names {
            assert_eq!(
                agent_definition(name).map(|d| d.identity.display_name),
                Some(*name)
            );
        }
        assert!(agent_definition("不存在的 Agent").is_none());
    }

    #[test]
    fn agent_cards_walk_agents_with_missing_counts() {
        let dir = tempdir().expect("home tempdir");
        let cards = agent_cards(dir.path());
        assert_eq!(cards.len(), AGENTS.len());
        for card in &cards {
            assert_eq!(
                card.missing,
                SKILLS.len() + EXPERTS.len(),
                "空目录下全部正本条目都未装"
            );
        }
    }

    fn seed_codex_user_externals(user_root: &Path) {
        let codex_def = Agent::Codex.definition();
        let ext_skill = codex_def
            .install
            .user
            .skill_dir
            .resolve(user_root)
            .join("ext-only-skill");
        fs::create_dir_all(&ext_skill).expect("ext skill dir");
        fs::write(
            ext_skill.join("SKILL.md"),
            "---\nname: ext-only-skill\n---\n",
        )
        .expect("ext skill");

        let user_hooks = codex_def.install.user.hooks_file.resolve(user_root);
        fs::create_dir_all(user_hooks.parent().expect("parent")).expect("hooks parent");
        fs::write(
            &user_hooks,
            r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo ext-hook"}]}]}}"#,
        )
        .expect("ext hook");

        let user_mcp = user_root.join(".codex").join("config.toml");
        fs::create_dir_all(user_mcp.parent().expect("parent")).expect("mcp parent");
        fs::write(
            &user_mcp,
            "[mcp_servers.ext_srv]\ncommand = \"npx\"\nargs = [\"-y\", \"srv\"]\n",
        )
        .expect("ext mcp");
    }

    fn open_test_integration_window(
        cx: &mut gpui_kit::TestAppContext,
        rows: Vec<IntegrationRow>,
        home: &Path,
        user_root: &Path,
        display_name: &str,
    ) -> (
        gpui_kit::WindowHandle<gpui_kit::component::Root>,
        Entity<IntegrationPage>,
    ) {
        let home_buf = home.to_path_buf();
        let user_buf = user_root.to_path_buf();
        let name = display_name.to_owned();
        let page_holder: std::cell::RefCell<Option<Entity<IntegrationPage>>> =
            std::cell::RefCell::new(None);
        let window = cx.add_window(|window, cx| {
            let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索条目…"));
            let search_events = cx.subscribe(&search_input, |_, _, _: &InputEvent, _| {});
            let project_select =
                cx.new(|cx| SelectState::new(Vec::<String>::new(), None, window, cx));
            let project_events =
                cx.subscribe(&project_select, |_, _, _: &SelectEvent<Vec<String>>, _| {});
            let page = cx.new(|cx| {
                let page_weak = cx.entity().downgrade();
                let delegate = IntegrationDelegate {
                    rows: rows.clone(),
                    highlighted_entry: None,
                    project_name: None,
                    has_project: false,
                    entry_width: px(ENTRY_DEFAULT_WIDTH),
                    scope_width: px(SCOPE_DEFAULT_WIDTH),
                    page: page_weak,
                };
                let table = cx.new(|cx| TableState::new(delegate, window, cx));
                let agent_picker = widgets::build_agent_picker_state(
                    catalog::agent_picker_options(),
                    Some(name.as_str()),
                    window,
                    cx,
                );
                let agent_events = cx.subscribe_in(
                    &agent_picker,
                    window,
                    |_,
                     _,
                     _: &SelectEvent<
                        gpui_kit::component::searchable_list::SearchableVec<
                            widgets::AgentPickerOption,
                        >,
                    >,
                     _,
                     _| {},
                );
                IntegrationPage {
                    state: IntegrationState::initial(&[name.as_str()]),
                    forge_home: home_buf,
                    root: user_buf,
                    env: InstallEnv::default(),
                    exe: None,
                    claude_command: None,
                    rows_agent: Some(name),
                    rows_project_root: None,
                    all_rows: rows,
                    custom_error: None,
                    status_filter: StatusFilter::All,
                    highlighted_entry: None,
                    search_input,
                    search_query: String::new(),
                    table,
                    projects: Vec::new(),
                    project_key: None,
                    project_name: None,
                    project_root: None,
                    studio: None,
                    project_select,
                    agent_picker,
                    adopt_dialog: None,
                    _project_events: project_events,
                    _agent_events: agent_events,
                    _search_events: search_events,
                }
            });
            *page_holder.borrow_mut() = Some(page.clone());
            gpui_kit::component::Root::new(page, window, cx)
        });
        (window, page_holder.into_inner().expect("page entity"))
    }

    #[gpui_kit::test]
    #[expect(
        clippy::too_many_lines,
        reason = "GPUI 窗口集成测试串联建树、筛选与行内动作断言"
    )]
    fn ui_renders_dual_columns_dimmed_no_project_filters_and_external_rows(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::ElementId;
        use gpui_kit::test::TestWindowExt as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let home = tempdir().expect("home");
        let user_root = tempdir().expect("user");
        let codex = Agent::Codex;
        let codex_ix = AGENTS.iter().position(|a| *a == codex).expect("codex");
        let codex_def = codex.definition();
        seed_codex_user_externals(user_root.path());

        let snap = catalog::scan_integration_rows(codex_ix, home.path(), user_root.path(), None);
        let (window, page_entity) = open_test_integration_window(
            cx,
            snap.rows,
            home.path(),
            user_root.path(),
            codex_def.identity.display_name,
        );

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let filter_bar = window
                .try_find(ElementId::Name("integration-filter-bar".into()))
                .expect("表头应渲染 全部 / 待处理 / 已安装 筛片");
            assert!(filter_bar.bounds().size.width > px(0.));
            let search_bar = window
                .try_find(ElementId::Name("integration-search-bar".into()))
                .expect("表头应渲染搜索框");
            assert!(search_bar.bounds().size.width > px(0.));
            let no_proj = window
                .try_find(ElementId::Name(
                    "integration-row-0-project-no-project".into(),
                ))
                .expect("无当前项目时项目级列应置灰提示");
            assert!(no_proj.bounds().size.width > px(0.));

            page_entity.update(cx, |page, cx| {
                page.search_query = "外部".to_owned();
                page.apply_filters(cx);
                cx.notify();
            });
            window.render_frame(cx);

            let texts = gpui_kit::base::test_support::texts(window);
            let ext_hook_row = page_entity
                .read(cx)
                .table
                .read(cx)
                .delegate()
                .rows
                .iter()
                .position(|r| {
                    r.kind == IntegrationKind::Hook && r.origin == IntegrationOrigin::External
                })
                .expect("external hook row in filtered");
            let ext_mcp_row = page_entity
                .read(cx)
                .table
                .read(cx)
                .delegate()
                .rows
                .iter()
                .position(|r| {
                    r.kind == IntegrationKind::Mcp && r.origin == IntegrationOrigin::External
                })
                .expect("external mcp row in filtered");

            let hook_text = texts
                .iter()
                .find(|t| {
                    t.path().last()
                        == Some(&ElementId::Name(
                            format!("integration-row-{ext_hook_row}-entry").into(),
                        ))
                })
                .map_or_default(|t| t.text().to_owned());
            assert!(hook_text.contains("外部"), "外部 Hook 应标注外部来源");

            let mcp_text = texts
                .iter()
                .find(|t| {
                    t.path().last()
                        == Some(&ElementId::Name(
                            format!("integration-row-{ext_mcp_row}-entry").into(),
                        ))
                })
                .map_or_default(|t| t.text().to_owned());
            assert!(mcp_text.contains("外部"), "外部 MCP 应标注外部来源");

            assert!(
                window
                    .try_find(ElementId::Name(format!("goto-{ext_hook_row}").into()))
                    .is_none()
                    && window
                        .try_find(ElementId::Name(format!("adopt-{ext_hook_row}").into()))
                        .is_none(),
                "外部 Hook 行无纳管/跳转动作"
            );
            assert!(
                window
                    .try_find(ElementId::Name(format!("goto-{ext_mcp_row}").into()))
                    .is_none()
                    && window
                        .try_find(ElementId::Name(format!("adopt-{ext_mcp_row}").into()))
                        .is_none(),
                "外部 MCP 行无纳管/跳转动作"
            );
        })
        .expect("update window");
    }

    #[gpui_kit::test]
    #[expect(
        clippy::too_many_lines,
        reason = "GPUI 集成测试串联弹窗、即时名称校验与异步纳管重扫"
    )]
    fn ui_adopt_external_skill_validates_syncs_and_rescans_without_unknown(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::ElementId;
        use gpui_kit::test::TestWindowExt as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let home = tempdir().expect("home");
        let user_root = tempdir().expect("user");
        let codex = Agent::Codex;
        let codex_ix = AGENTS.iter().position(|a| *a == codex).expect("codex");
        let codex_def = codex.definition();
        seed_codex_user_externals(user_root.path());

        let existing_custom_dir = home
            .path()
            .join("capabilities")
            .join("skills")
            .join("taken-custom");
        fs::create_dir_all(&existing_custom_dir).expect("taken custom dir");
        fs::write(
            existing_custom_dir.join("SKILL.md"),
            "---\nname: taken-custom\n---\n",
        )
        .expect("taken custom skill");

        let snap = catalog::scan_integration_rows(codex_ix, home.path(), user_root.path(), None);
        let (window, page_entity) = open_test_integration_window(
            cx,
            snap.rows,
            home.path(),
            user_root.path(),
            codex_def.identity.display_name,
        );

        cx.update_window(window.into(), |_, window, cx| {
            page_entity.update(cx, |page, cx| {
                page.search_query = "外部".to_owned();
                page.apply_filters(cx);
                cx.notify();
            });
            window.render_frame(cx);
            let ext_skill_row = page_entity
                .read(cx)
                .table
                .read(cx)
                .delegate()
                .rows
                .iter()
                .position(|r| {
                    r.kind == IntegrationKind::Skill
                        && r.origin == IntegrationOrigin::External
                        && r.name == "ext-only-skill"
                })
                .expect("external skill row");

            window
                .try_find(ElementId::Name(format!("adopt-{ext_skill_row}").into()))
                .expect("外部技能行应渲染纳管按钮");
            window.click(ElementId::Name(format!("adopt-{ext_skill_row}").into()), cx);
            window.render_frame(cx);

            let dialog_body = window
                .try_find(ElementId::Name("adopt-dialog-body".into()))
                .expect("点击纳管应打开确认框");
            assert!(dialog_body.bounds().size.width > px(0.));
            let sync_box = window
                .try_find(ElementId::Name("adopt-sync-install".into()))
                .expect("确认框应含同时同步托管落盘复选框");
            assert!(sync_box.bounds().size.width > px(0.));
            let dialog_entity = page_entity
                .read(cx)
                .adopt_dialog
                .clone()
                .expect("adopt dialog state");
            assert!(
                dialog_entity.read(cx).sync_install,
                "同时同步托管落盘应默认勾选"
            );

            let name_input = dialog_entity.read(cx).name_input.clone();
            name_input.update(cx, |input, cx| {
                input.set_value("Bad_Name", window, cx);
            });
            window.render_frame(cx);
            let name_warning = window
                .try_find(ElementId::Name("adopt-name-warning".into()))
                .expect("非法名称应即时显示拒绝原因");
            assert!(name_warning.bounds().size.width > px(0.));

            let builtin_name = SKILLS[0].0;
            name_input.update(cx, |input, cx| {
                input.set_value(builtin_name, window, cx);
            });
            window.render_frame(cx);
            assert!(
                dialog_entity
                    .read(cx)
                    .validation_error(cx)
                    .expect("builtin dup")
                    .contains("内置条目重名")
            );

            name_input.update(cx, |input, cx| {
                input.set_value("taken-custom", window, cx);
            });
            window.render_frame(cx);
            assert!(
                dialog_entity
                    .read(cx)
                    .validation_error(cx)
                    .expect("custom dup")
                    .contains("正本中已存在同名")
            );

            name_input.update(cx, |input, cx| {
                input.set_value("adopted-skill", window, cx);
            });
            window.render_frame(cx);
            assert!(dialog_entity.read(cx).validation_error(cx).is_none());

            window.click(ElementId::Name("adopt-confirm".into()), cx);
        })
        .expect("interact with adopt dialog");

        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                page_entity.read(cx).adopt_dialog.is_none(),
                "纳管成功后应关闭确认框"
            );
            let rows = &page_entity.read(cx).all_rows;
            let adopted = rows
                .iter()
                .find(|r| {
                    r.kind == IntegrationKind::Skill
                        && r.origin == IntegrationOrigin::Custom
                        && r.name == "adopted-skill"
                })
                .expect("后台重扫后应出现正本条目");
            assert_eq!(
                adopted.user.state,
                CellState::Status(EntryStatus::Installed),
                "同步托管落盘后应直显已安装，绝不落成 Unknown"
            );
            assert!(
                home.path()
                    .join("capabilities")
                    .join("skills")
                    .join("adopted-skill")
                    .join("SKILL.md")
                    .is_file()
            );
        })
        .expect("verify post-adopt state");
    }

    #[gpui_kit::test]
    #[expect(
        clippy::too_many_lines,
        reason = "GPUI 集成测试串联损坏拒绝与取消同步落盘两条路径"
    )]
    fn ui_adopt_external_expert_without_sync_and_corrupt_rejection(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::ElementId;
        use gpui_kit::test::TestWindowExt as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let home = tempdir().expect("home");
        let user_root = tempdir().expect("user");
        let codex = Agent::Codex;
        let codex_ix = AGENTS.iter().position(|a| *a == codex).expect("codex");
        let codex_def = codex.definition();

        let agents_dir = codex_def.install.user.agents_dir.resolve(user_root.path());
        fs::create_dir_all(&agents_dir).expect("agents dir");
        let ext_expert_path = agents_dir.join("ext-expert.toml");
        let ext_expert_src = "name = \"ext-expert\"\ndescription = \"外部专家\"\ndeveloper_instructions = \"hello\"\n";
        fs::write(&ext_expert_path, ext_expert_src).expect("write ext expert");

        let corrupt_path = agents_dir.join("corrupt-expert.toml");
        fs::write(&corrupt_path, [0xff, 0xfe, 0xfd]).expect("write corrupt expert");

        let snap = catalog::scan_integration_rows(codex_ix, home.path(), user_root.path(), None);
        let (window, page_entity) = open_test_integration_window(
            cx,
            snap.rows,
            home.path(),
            user_root.path(),
            codex_def.identity.display_name,
        );

        cx.update_window(window.into(), |_, window, cx| {
            page_entity.update(cx, |page, cx| {
                page.search_query = "外部".to_owned();
                page.apply_filters(cx);
                cx.notify();
            });
            window.render_frame(cx);
            let corrupt_row = page_entity
                .read(cx)
                .table
                .read(cx)
                .delegate()
                .rows
                .iter()
                .position(|r| {
                    r.kind == IntegrationKind::Expert
                        && r.origin == IntegrationOrigin::External
                        && r.name == "corrupt-expert"
                })
                .expect("corrupt expert row");
            window.click(ElementId::Name(format!("adopt-{corrupt_row}").into()), cx);
            window.render_frame(cx);
            window.click(ElementId::Name("adopt-confirm".into()), cx);
        })
        .expect("submit corrupt expert");

        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let dialog_entity = page_entity
                .read(cx)
                .adopt_dialog
                .clone()
                .expect("损坏文件失败后确认框应保持打开");
            let submit_err = dialog_entity
                .read(cx)
                .submit_error
                .as_deref()
                .expect("损坏文件应给出明确错误原因");
            assert_ne!(submit_err, "");
            let err_alert = window
                .try_find(ElementId::Name("adopt-submit-error".into()))
                .expect("确认框应展示提交错误告警");
            assert!(err_alert.bounds().size.width > px(0.));
            assert!(
                !home
                    .path()
                    .join("capabilities")
                    .join("experts")
                    .join("corrupt-expert.md")
                    .exists(),
                "损坏文件应零落盘"
            );
            window.click(ElementId::Name("adopt-cancel".into()), cx);
            window.render_frame(cx);
            assert!(page_entity.read(cx).adopt_dialog.is_none());

            let ext_row = page_entity
                .read(cx)
                .table
                .read(cx)
                .delegate()
                .rows
                .iter()
                .position(|r| {
                    r.kind == IntegrationKind::Expert
                        && r.origin == IntegrationOrigin::External
                        && r.name == "ext-expert"
                })
                .expect("ext expert row");
            window.click(ElementId::Name(format!("adopt-{ext_row}").into()), cx);
            window.render_frame(cx);
            window.click(ElementId::Name("adopt-sync-install".into()), cx);
            window.render_frame(cx);
            let dialog_entity = page_entity
                .read(cx)
                .adopt_dialog
                .clone()
                .expect("adopt dialog");
            assert!(
                !dialog_entity.read(cx).sync_install,
                "取消勾选后应关闭同步托管落盘"
            );
            window.click(ElementId::Name("adopt-confirm".into()), cx);
        })
        .expect("submit expert without sync");

        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(page_entity.read(cx).adopt_dialog.is_none());
            assert_eq!(
                fs::read_to_string(&ext_expert_path).expect("original untouched"),
                ext_expert_src
            );
            let adopted = page_entity
                .read(cx)
                .all_rows
                .iter()
                .find(|r| {
                    r.kind == IntegrationKind::Expert
                        && r.origin == IntegrationOrigin::Custom
                        && r.name == "ext-expert"
                })
                .expect("后台重扫后应出现正本专家条目");
            assert_eq!(adopted.origin, IntegrationOrigin::Custom);
            assert_ne!(
                adopted.user.state,
                CellState::Status(EntryStatus::Unknown),
                "取消同步托管落盘后重扫绝不能落成 Unknown"
            );
            assert_eq!(
                adopted.user.state,
                CellState::Status(EntryStatus::Foreign),
                "同名纳管未同步落盘且原文件与托管渲染存在差异时应标为被手改，绝不落成 Unknown"
            );
        })
        .expect("verify expert adopted without sync");
    }

    #[gpui_kit::test]
    fn seed_nav_highlight_selects_and_highlights_matching_row(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let seed = PageSeed {
            nav: Some(NavTarget::AgentIntegration {
                highlight: Some("forge".to_owned()),
            }),
            ..PageSeed::default()
        };
        let studio_holder: std::cell::RefCell<Option<Entity<Studio>>> =
            std::cell::RefCell::new(None);
        let window = cx.add_window(|window, cx| {
            let studio = cx.new(|cx| {
                Studio::with_counts_loader(
                    std::sync::Arc::new(|_, _| crate::studio_read::ShellCountsLoad {
                        counts: crate::ShellCounts::default(),
                        projects: Vec::default(),
                    }),
                    cx,
                )
            });
            *studio_holder.borrow_mut() = Some(studio.clone());
            gpui_kit::component::Root::new(studio, window, cx)
        });
        let studio = studio_holder.borrow().clone().expect("studio");
        let page_entity = cx
            .update_window(window.into(), |_, window, cx| {
                studio.update(cx, |_, cx| build(window, cx, &seed))
            })
            .expect("build integration page");

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let page = page_entity.read(cx);
            assert_eq!(page.highlighted_entry.as_deref(), Some("forge"));
            let table = page.table.read(cx);
            assert_eq!(table.delegate().highlighted_entry.as_deref(), Some("forge"));
            let expected_ix = table
                .delegate()
                .rows
                .iter()
                .position(|r| r.name == "forge")
                .expect("forge row should exist");
            assert_eq!(table.selected_row(), Some(expected_ix));
        })
        .expect("verify highlight row");
    }
}
