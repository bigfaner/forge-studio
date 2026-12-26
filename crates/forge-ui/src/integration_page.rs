use std::io;
use std::path::{Path, PathBuf};

use forge_agents::install::{InstallError, InstallRequest};
use forge_agents::{
    AGENTS, AgentDefinition, CapabilityKind, EXPERTS, EntryStatus, SKILLS, Scope, agents_dir,
    builtin_status, expert_file,
};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IndexPath, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, TestSupportExt as _, WeakEntity, Window, div, px,
};

use crate::Studio;
use crate::catalog;
use crate::common::widgets;
use crate::pages::{NavEvent, NavTarget, PageId, PageSeed, ScopeEvent, SelectionKind, ViewScope};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Skill,
    Expert,
}

impl RowKind {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            RowKind::Skill => "技能",
            RowKind::Expert => "专家",
        }
    }

    #[must_use]
    pub fn selection(self) -> SelectionKind {
        match self {
            RowKind::Skill => SelectionKind::Skill,
            RowKind::Expert => SelectionKind::Expert,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: RowKind,
    pub name: String,
    pub external: bool,
    pub installed: bool,
    pub path: PathBuf,
}

impl Row {
    #[must_use]
    pub fn nav_event(&self) -> NavEvent {
        NavEvent {
            target: NavTarget::Selection(self.kind.selection()),
            selection: Some(self.name.clone()),
        }
    }
}

#[must_use]
pub fn agent_definition(display_name: &str) -> Option<&'static AgentDefinition> {
    AGENTS
        .iter()
        .map(|agent| agent.definition())
        .find(|definition| definition.identity.display_name == display_name)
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
pub fn canonical_rows(definition: &AgentDefinition, root: &Path) -> Vec<Row> {
    let mut all = Vec::new();
    let skill_root = definition.install.user.skill_dir.resolve(root);
    for (name, _) in SKILLS {
        let path = skill_root.join(name).join("SKILL.md");
        all.push(Row {
            kind: RowKind::Skill,
            name: (*name).to_string(),
            external: false,
            installed: builtin_status(definition, CapabilityKind::Skill, Scope::User, root, name)
                == EntryStatus::Installed,
            path,
        });
    }
    let agents = agents_dir(definition, Scope::User, root);
    for (name, _) in EXPERTS {
        all.push(Row {
            kind: RowKind::Expert,
            name: (*name).to_string(),
            external: false,
            installed: builtin_status(definition, CapabilityKind::Expert, Scope::User, root, name)
                == EntryStatus::Installed,
            path: expert_file(definition, &agents, name),
        });
    }
    all
}

#[must_use]
pub fn external_rows(definition: &AgentDefinition, root: &Path) -> Vec<Row> {
    let mut all = Vec::new();
    let skill_root = definition.install.user.skill_dir.resolve(root);
    for name in catalog::external_skills(definition, root) {
        all.push(Row {
            kind: RowKind::Skill,
            name: name.clone(),
            external: true,
            installed: false,
            path: skill_root.join(&name),
        });
    }
    let agents = agents_dir(definition, Scope::User, root);
    for name in catalog::external_experts(definition, root) {
        all.push(Row {
            kind: RowKind::Expert,
            name: name.clone(),
            external: true,
            installed: false,
            path: expert_file(definition, &agents, &name),
        });
    }
    all
}

#[must_use]
pub fn rows(definition: &AgentDefinition, root: &Path) -> Vec<Row> {
    let mut all = canonical_rows(definition, root);
    all.extend(external_rows(definition, root));
    all
}

#[must_use]
pub fn missing_count(rows: &[Row]) -> usize {
    rows.iter()
        .filter(|row| !row.external && !row.installed)
        .count()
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
                missing: missing_count(&rows(definition, root)),
            }
        })
        .collect()
}

struct IntegrationDelegate {
    rows: Vec<Row>,
    path_width: Pixels,
    page: WeakEntity<IntegrationPage>,
}

const FIXED_COLUMNS_WIDTH: f32 = 418.;
const PATH_MIN_WIDTH: f32 = 120.;
const PATH_DEFAULT_WIDTH: f32 = 268.;

#[must_use]
fn path_column_width(viewport: Pixels) -> Pixels {
    (viewport - px(FIXED_COLUMNS_WIDTH)).max(px(PATH_MIN_WIDTH))
}

impl TableDelegate for IntegrationDelegate {
    fn columns_count(&self, _: &App) -> usize {
        6
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        match col_ix {
            0 => Column::new("kind", "类型").width(px(56.)),
            1 => Column::new("name", "名称").width(px(130.)),
            2 => Column::new("source", "来源").width(px(88.)),
            3 => Column::new("path", "磁盘落点")
                .width(self.path_width)
                .resizable(true)
                .min_width(px(120.)),
            4 => Column::new("status", "状态").width(px(56.)),
            _ => Column::new("action", "操作").width(px(88.)).fixed_right(),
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
            0 => h_flex().child(widgets::pill(
                cx,
                widgets::PillVariant::Default,
                row.kind.label(),
            )),
            1 => div()
                .font_family(mono)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(12.))
                .child(row.name),
            2 => h_flex().child(widgets::pill(
                cx,
                widgets::PillVariant::Default,
                if row.external {
                    "外部自建"
                } else {
                    "Forge 托管"
                },
            )),
            3 => {
                let full_path = row.path.display().to_string();
                div().child(
                    div()
                        .id(SharedString::from(format!("path-{row_ix}")))
                        .font_family(mono)
                        .text_size(px(11.5))
                        .text_color(muted)
                        .text_ellipsis()
                        .child(full_path.clone())
                        .tooltip(move |window, cx| {
                            Tooltip::new(full_path.clone()).build(window, cx)
                        }),
                )
            }
            4 => h_flex().child(if row.external {
                widgets::pill(cx, widgets::PillVariant::Default, "外部")
            } else if row.installed {
                widgets::pill(cx, widgets::PillVariant::Green, "已装")
            } else {
                widgets::pill(cx, widgets::PillVariant::Default, "未装")
            }),
            _ => div().when_some(
                (!row.external).then(|| {
                    let page = self.page.clone();
                    let event = row.nav_event();
                    Button::new(SharedString::from(format!("goto-{row_ix}")))
                        .ghost()
                        .small()
                        .label("正本 ↗")
                        .on_click(move |_, _, cx| {
                            let _ = page.update(cx, |_, cx: &mut Context<IntegrationPage>| {
                                cx.emit(event.clone());
                            });
                        })
                }),
                gpui_kit::ParentElement::child,
            ),
        }
    }
}

pub struct IntegrationPage {
    state: IntegrationState,
    root: PathBuf,
    env: InstallEnv,
    exe: Option<PathBuf>,
    claude_command: Option<PathBuf>,
    rows_agent: Option<String>,
    table: Entity<TableState<IntegrationDelegate>>,
    projects: Vec<crate::project_list::ProjectRow>,
    view_scope: ViewScope,
    project_key: Option<String>,
    project_name: Option<String>,
    project_root: Option<PathBuf>,
    studio: Option<WeakEntity<Studio>>,
    project_select: Entity<widgets::ProjectSelectState>,
    _project_events: Subscription,
}

impl std::fmt::Debug for IntegrationPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IntegrationPage")
            .field("state", &self.state)
            .field("root", &self.root)
            .field("rows_agent", &self.rows_agent)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<NavEvent> for IntegrationPage {}
impl EventEmitter<ScopeEvent> for IntegrationPage {}

impl EventEmitter<crate::shell_counts::ShellStatus> for IntegrationPage {}

pub fn build(
    window: &mut Window,
    cx: &mut Context<Studio>,
    seed: &PageSeed,
) -> Entity<IntegrationPage> {
    let agent_names: Vec<&str> = AGENTS
        .iter()
        .map(|agent| agent.definition().identity.display_name)
        .collect();
    let mut state = IntegrationState::initial(&agent_names);
    if let Some(agent) = &seed.selection {
        state = state.apply(IntegrationEvent::SelectAgent(Some(agent.clone())));
    }
    let root = catalog::user_root();
    let env = InstallEnv::collect();
    let exe = forge_exe(&env);
    let claude_command = claude_command(&env.path_entries);
    let rows_agent = state.selected_agent.clone();
    let initial_rows = rows_agent
        .as_deref()
        .and_then(agent_definition)
        .map_or_default(|definition| rows(definition, &root));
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
        let project_events = cx.subscribe_in(
            &project_select,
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
        );
        let page = cx.entity();
        let delegate = IntegrationDelegate {
            rows: initial_rows,
            path_width: px(PATH_DEFAULT_WIDTH),
            page: page.downgrade(),
        };
        let table = cx.new(|cx| TableState::new(delegate, window, cx));
        IntegrationPage {
            state,
            root,
            env,
            exe,
            claude_command,
            rows_agent,
            table,
            projects,
            view_scope: seed.view_scope,
            project_key: seed.project_key.clone(),
            project_name: seed.project_name.clone(),
            project_root: seed.project_root.clone(),
            studio: Some(studio),
            project_select,
            _project_events: project_events,
        }
    })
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
        let path_width = path_column_width(viewport);
        self.table.update(cx, |table, cx| {
            if table.delegate().path_width != path_width {
                table.delegate_mut().path_width = path_width;
                table.refresh(cx);
            }
        });
    }

    fn sync_rows(&mut self, cx: &mut Context<Self>) {
        let Some(agent) = self.state.selected_agent.clone() else {
            return;
        };
        if self.rows_agent.as_deref() == Some(agent.as_str()) {
            return;
        }
        let Some(definition) = agent_definition(&agent) else {
            return;
        };
        let computed = rows(definition, &self.root);
        self.rows_agent = Some(agent);
        self.table.update(cx, |table, cx| {
            table.delegate_mut().rows = computed;
            table.refresh(cx);
        });
    }

    fn rescan(&mut self, cx: &mut Context<Self>) {
        let Some(definition) = self
            .state
            .selected_agent
            .as_deref()
            .and_then(agent_definition)
        else {
            return;
        };
        let computed = rows(definition, &self.root);
        self.table.update(cx, |table, cx| {
            table.delegate_mut().rows = computed;
            table.refresh(cx);
        });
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
        let default_scope = catalog::default_install_scope(self.view_scope, false);
        let pick = catalog::InstallTargetPick {
            scope: default_scope,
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
        h_flex()
            .flex_shrink_0()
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
                        let on_select = cx.listener(move |page, _, _, cx| {
                            page.state = page.state.clone().apply(IntegrationEvent::SelectAgent(
                                Some(display_name.to_string()),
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_path_column(cx);
        self.sync_rows(cx);
        let theme = cx.theme().clone();
        let page = cx.entity().clone();
        let scope_bar = widgets::scope_bar(
            cx,
            self.view_scope,
            self.project_name.as_deref(),
            move |scope, _: &mut Window, cx: &mut App| {
                page.update(cx, |_, cx| {
                    cx.emit(ScopeEvent::SetViewScope(scope));
                });
            },
        );
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(widgets::page_header(
                cx,
                "Agent 集成",
                "查看各 Agent 实际安装了什么",
                scope_bar,
            ))
            .child(self.render_toolbar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_agent_cards(cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .self_stretch()
                            .min_w_0()
                            .min_h_0()
                            .border_l_1()
                            .border_color(theme.border)
                            .child(DataTable::new(&self.table).small()),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use forge_agents::EXPERTS;
    use tempfile::tempdir;

    use super::*;

    fn flat_agent() -> &'static AgentDefinition {
        AGENTS
            .iter()
            .map(|agent| agent.definition())
            .find(|definition| definition.install.expert_file.nested_file.is_none())
            .expect("flat expert agent")
    }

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
    fn path_column_eats_remaining_width_on_wide_viewport() {
        assert_eq!(path_column_width(px(1200.)), px(782.));
    }

    #[test]
    fn path_column_clamps_to_min_width_on_narrow_viewport() {
        assert_eq!(path_column_width(px(400.)), px(120.));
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
    fn canonical_rows_cover_skills_and_experts_with_user_paths() {
        let dir = tempdir().expect("home tempdir");
        let definition = flat_agent();
        let rows = canonical_rows(definition, dir.path());
        assert_eq!(rows.len(), SKILLS.len() + EXPERTS.len());
        assert_eq!(rows[0].kind, RowKind::Skill);
        assert!(!rows[0].installed);
        let skill_path = definition
            .install
            .user
            .skill_dir
            .resolve(dir.path())
            .join(SKILLS[0].0)
            .join("SKILL.md");
        assert_eq!(rows[0].path, skill_path);
        let expert_row = &rows[SKILLS.len()];
        assert_eq!(expert_row.kind, RowKind::Expert);
        assert_eq!(
            expert_row.path,
            expert_file(
                definition,
                &agents_dir(definition, Scope::User, dir.path()),
                EXPERTS[0].0
            )
        );
    }

    #[test]
    fn canonical_rows_report_installed_entries() {
        let dir = tempdir().expect("home tempdir");
        let definition = flat_agent();
        let skill_dir = definition
            .install
            .user
            .skill_dir
            .resolve(dir.path())
            .join(SKILLS[0].0);
        fs::create_dir_all(&skill_dir).expect("mkdir skill");
        fs::write(skill_dir.join("SKILL.md"), "# 技能").expect("write skill");
        let agents = agents_dir(definition, Scope::User, dir.path());
        fs::create_dir_all(&agents).expect("mkdir agents");
        let extension = definition.install.expert_file.extension;
        fs::write(agents.join(format!("{}.{}", EXPERTS[0].0, extension)), "")
            .expect("write expert");

        let rows = canonical_rows(definition, dir.path());
        assert!(rows[0].installed);
        assert!(rows[SKILLS.len()].installed);
        assert_eq!(missing_count(&rows), SKILLS.len() + EXPERTS.len() - 2);
    }

    #[test]
    fn rows_append_external_entries_after_canonical_ones() {
        let dir = tempdir().expect("home tempdir");
        let definition = flat_agent();
        let skill_dir = definition.install.user.skill_dir.resolve(dir.path());
        fs::create_dir_all(skill_dir.join("my-own-skill")).expect("mkdir external skill");
        let agents = agents_dir(definition, Scope::User, dir.path());
        fs::create_dir_all(&agents).expect("mkdir agents");
        let extension = definition.install.expert_file.extension;
        fs::write(agents.join(format!("outsider.{extension}")), "").expect("write external expert");

        let rows = rows(definition, dir.path());
        assert_eq!(rows.len(), SKILLS.len() + EXPERTS.len() + 2);
        for row in &rows[..SKILLS.len() + EXPERTS.len()] {
            assert!(!row.external);
        }
        let external_skill = &rows[SKILLS.len() + EXPERTS.len()];
        assert!(external_skill.external && !external_skill.installed);
        assert_eq!(external_skill.kind, RowKind::Skill);
        assert_eq!(external_skill.path, skill_dir.join("my-own-skill"));
        let external_expert = &rows[SKILLS.len() + EXPERTS.len() + 1];
        assert!(external_expert.external && !external_expert.installed);
        assert_eq!(external_expert.kind, RowKind::Expert);
        assert_eq!(
            external_expert.path,
            expert_file(definition, &agents, "outsider")
        );
    }

    #[test]
    fn missing_count_ignores_external_rows() {
        let rows = vec![
            Row {
                kind: RowKind::Skill,
                name: "a".into(),
                external: false,
                installed: false,
                path: PathBuf::from("a"),
            },
            Row {
                kind: RowKind::Skill,
                name: "own".into(),
                external: true,
                installed: false,
                path: PathBuf::from("own"),
            },
            Row {
                kind: RowKind::Expert,
                name: "b".into(),
                external: false,
                installed: true,
                path: PathBuf::from("b"),
            },
        ];
        assert_eq!(missing_count(&rows), 1);
    }

    #[test]
    fn nav_event_routes_each_kind_to_its_page() {
        let skill = Row {
            kind: RowKind::Skill,
            name: "to-spec".into(),
            external: false,
            installed: true,
            path: PathBuf::from("p"),
        };
        let expert = Row {
            kind: RowKind::Expert,
            name: "grilling".into(),
            external: false,
            installed: false,
            path: PathBuf::from("p"),
        };
        assert_eq!(
            skill.nav_event(),
            NavEvent {
                target: NavTarget::Selection(SelectionKind::Skill),
                selection: Some("to-spec".into()),
            }
        );
        assert_eq!(
            expert.nav_event(),
            NavEvent {
                target: NavTarget::Selection(SelectionKind::Expert),
                selection: Some("grilling".into()),
            }
        );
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
}
