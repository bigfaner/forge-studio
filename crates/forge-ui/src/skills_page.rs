use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use chrono::Utc;
use forge_agents::capabilities::{self, CapabilityKind, EntryStatus};
use forge_agents::install::{AssetEnv, SkillRef, install_skill};
use forge_agents::{AGENTS, Agent, SKILLS, ViewStatus};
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
    AnyElement, App, AppContext as _, Context, Div, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, TestSupportExt as _, Window, div, px,
};

use crate::catalog::{self, Entry, MergeInput, MergedStatus};
use crate::common::widgets::{self, ProjectSelectState, ScopeChoice, TreeState};
use crate::pages::{NavEvent, PageId, PageSeed, ScopeEvent, ViewScope};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillView {
    Source,
    MarkdownPreview,
    AgentRender,
}

pub const VIEW_OPTIONS: [&str; 3] = ["源文", "Markdown 预览", "Agent 渲染"];
pub const EDIT_VIEW_OPTIONS: [&str; 2] = ["源文", "Markdown 预览"];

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
    pub view_file: PathBuf,
    pub preview_agent_ix: usize,
    pub panel: widgets::FloatingPanelState,
    pub edit: Option<EditDraft>,
    pub install_pick: Option<InstallPick>,
    pub delete_pick: Option<String>,
    pub delete_scan: Option<catalog::DeleteScan>,
    pub delete_failures: Vec<catalog::UninstallFailure>,
    pub busy: bool,
    pub save_error: Option<String>,
    pub adding_file: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EditDraft {
    pub name: String,
    pub files: BTreeMap<PathBuf, String>,
    pub is_new: bool,
    pub active: PathBuf,
}

impl EditDraft {
    #[must_use]
    pub fn new_draft(name: &str) -> Self {
        let mut files = BTreeMap::new();
        files.insert(PathBuf::from("SKILL.md"), draft_template(name));
        Self {
            name: name.to_string(),
            files,
            is_new: true,
            active: PathBuf::from("SKILL.md"),
        }
    }

    #[must_use]
    pub fn existing(name: &str, files: BTreeMap<PathBuf, String>) -> Self {
        Self {
            name: name.to_string(),
            files,
            is_new: false,
            active: PathBuf::from("SKILL.md"),
        }
    }
}

#[must_use]
pub fn draft_template(name: &str) -> String {
    format!("---\nname: {name}\ndescription: \n---\n\n")
}

#[must_use]
pub fn with_frontmatter_name(source: &str, name: &str) -> String {
    let Some(rest) = source.strip_prefix("---\n") else {
        return source.to_string();
    };
    let Some(closing) = rest.find("\n---") else {
        return source.to_string();
    };
    let front = &rest[..closing];
    let rewritten: String = front
        .lines()
        .map(|line| {
            if line.trim_start().starts_with("name:") {
                format!("name: {name}")
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!("---\n{rewritten}{}", &rest[closing..])
}

#[must_use]
pub fn file_template(rel: &Path) -> String {
    match rel.extension().and_then(|ext| ext.to_str()) {
        Some("json") => "{\n}\n".to_string(),
        Some("md") => rel
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map_or_else(String::new, |stem| format!("# {stem}\n")),
        _ => format!("# {}\n", rel.display()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelPathError {
    Empty,
    Absolute,
    DriveLetter,
    ParentDir,
}

impl std::fmt::Display for RelPathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::Empty => "路径为空",
            Self::Absolute => "路径不允许绝对路径",
            Self::DriveLetter => "路径不允许盘符",
            Self::ParentDir => "路径不允许 ..",
        };
        f.write_str(text)
    }
}

pub fn validate_rel_path(input: &str) -> Result<PathBuf, RelPathError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(RelPathError::Empty);
    }
    let path = PathBuf::from(trimmed);
    if forge_agents::validate_rel_path(&path).is_ok() {
        return Ok(path);
    }
    if trimmed.contains(':') {
        return Err(RelPathError::DriveLetter);
    }
    if path.has_root() {
        return Err(RelPathError::Absolute);
    }
    Err(RelPathError::ParentDir)
}

#[must_use]
pub fn new_path_error_message(error: RelPathError) -> String {
    match error {
        RelPathError::Empty => error.to_string(),
        other => format!("路径越界：{other}"),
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
    pub target: catalog::InstallTargetPick,
}

/// 写径落点（对话框所选）：写径 `AssetEnv` 与 toast 文案共用同一份取数。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteTarget {
    pub scope: forge_agents::Scope,
    pub root: PathBuf,
    pub project_name: Option<String>,
    pub project_key: Option<String>,
}

/// 单个 Agent 的写径结果（toast 逐 Agent 构造的取数面）。
#[derive(Debug)]
pub struct AgentOutcome {
    pub agent_ix: usize,
    pub result: Result<(), String>,
    pub lines: Vec<(bool, String)>,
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

#[derive(Clone, Debug)]
pub enum WriteJob {
    InstallBuiltin {
        name: String,
        agents: Vec<usize>,
        target: WriteTarget,
    },
    InstallCustom {
        name: String,
        agents: Vec<usize>,
        target: WriteTarget,
    },
    Uninstall {
        name: String,
        agents: Vec<usize>,
        target: WriteTarget,
    },
    Save {
        name: String,
        files: BTreeMap<PathBuf, Vec<u8>>,
        is_new: bool,
    },
    SetEnabled {
        name: String,
        enabled: bool,
    },
}

#[derive(Debug)]
pub enum WriteOutcome {
    Installed {
        name: String,
        uninstall: bool,
        target: WriteTarget,
        outcomes: Vec<AgentOutcome>,
    },
    Saved {
        name: String,
    },
    SaveFailed {
        name: String,
        reason: String,
    },
    Toggled {
        name: String,
        enabled: bool,
    },
    ToggleFailed {
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum SkillsEvent {
    Select(Option<String>),
    SelectViewFile(PathBuf),
    Query(String),
    SetView(SkillView),
    SetPreviewAgent(usize),
    ToggleNotePanel,
    MoveNotePanel { dx: f32, dy: f32 },
    BeginEdit(EditDraft),
    UpdateDraft(EditDraft),
    Save,
    SaveFailed(String),
    CancelEdit,
    SelectDraftFile(PathBuf),
    SetDraftName(String),
    SetDraftSource(String),
    ToggleAddFile(bool),
    CommitNewFile(PathBuf),
    ToggleEnabled { name: String, enabled: bool },
    PickAgents(Vec<usize>),
    CancelInstall,
    ConfirmInstall,
    BeginDelete(String),
    CancelDelete,
    ConfirmDelete,
    SetBusy(bool),
    DeleteFailed(Vec<catalog::UninstallFailure>),
}

impl SkillsState {
    #[must_use]
    pub fn initial(entries: &[Entry]) -> Self {
        Self {
            selected: entries.first().map(|entry| entry.name.clone()),
            query: String::new(),
            view: SkillView::Source,
            view_file: PathBuf::from("SKILL.md"),
            preview_agent_ix: 0,
            panel: widgets::FloatingPanelState::docked(),
            edit: None,
            install_pick: None,
            delete_pick: None,
            delete_scan: None,
            delete_failures: Vec::new(),
            busy: false,
            save_error: None,
            adding_file: false,
        }
    }

    #[must_use]
    #[expect(
        clippy::too_many_lines,
        reason = "事件归约一一对应，拆分会割裂状态机语义"
    )]
    pub fn apply(self, event: SkillsEvent, entries: &[Entry]) -> Self {
        let mut state = self;
        match event {
            SkillsEvent::Select(selection) => {
                state.selected = selection;
                state.view_file = PathBuf::from("SKILL.md");
            }
            SkillsEvent::SelectViewFile(path) => state.view_file = path,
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
            SkillsEvent::BeginEdit(draft) => {
                state.edit = Some(draft);
                state.save_error = None;
                state.adding_file = false;
                state.view = SkillView::Source;
            }
            SkillsEvent::UpdateDraft(draft) => {
                if editing_entry_matches(state.edit.as_ref(), &draft.name) {
                    state.edit = Some(draft);
                }
            }
            SkillsEvent::Save => {
                state.edit = None;
                state.save_error = None;
            }
            SkillsEvent::SaveFailed(reason) => state.save_error = Some(reason),
            SkillsEvent::CancelEdit => {
                state.edit = None;
                state.save_error = None;
                state.adding_file = false;
            }
            SkillsEvent::SelectDraftFile(path) => {
                if let Some(edit) = &mut state.edit
                    && edit.files.contains_key(&path)
                {
                    edit.active = path;
                }
            }
            SkillsEvent::SetDraftName(name) => {
                if let Some(edit) = &mut state.edit
                    && edit.is_new
                {
                    edit.name.clone_from(&name);
                    let source = edit
                        .files
                        .entry(PathBuf::from("SKILL.md"))
                        .or_insert_with(|| draft_template(&name));
                    *source = with_frontmatter_name(source, &name);
                }
            }
            SkillsEvent::SetDraftSource(source) => {
                if let Some(edit) = &mut state.edit
                    && let Some(existing) = edit.files.get_mut(&edit.active)
                {
                    *existing = source;
                }
            }
            SkillsEvent::ToggleAddFile(open) => state.adding_file = open,
            SkillsEvent::CommitNewFile(path) => {
                if let Some(edit) = &mut state.edit
                    && !edit.files.contains_key(&path)
                {
                    let template = file_template(&path);
                    edit.files.insert(path.clone(), template);
                    edit.active = path;
                }
                state.adding_file = false;
            }
            SkillsEvent::ToggleEnabled { .. } => {}
            SkillsEvent::PickAgents(indices) => {
                if let Some(pick) = &mut state.install_pick {
                    toggle_pick(pick, &indices);
                }
            }
            SkillsEvent::CancelInstall => state.install_pick = None,
            SkillsEvent::ConfirmInstall => {
                state.install_pick = None;
                state.busy = true;
            }
            SkillsEvent::BeginDelete(name) => state.delete_pick = Some(name),
            SkillsEvent::CancelDelete => {
                state.delete_pick = None;
                state.delete_scan = None;
                state.delete_failures.clear();
            }
            SkillsEvent::ConfirmDelete => {
                state.delete_pick = None;
                state.delete_scan = None;
                state.delete_failures.clear();
                state.busy = true;
            }
            SkillsEvent::SetBusy(busy) => state.busy = busy,
            SkillsEvent::DeleteFailed(failures) => {
                state.delete_failures = failures;
                state.busy = false;
            }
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

#[must_use]
pub fn tree_nodes<V>(files: &BTreeMap<PathBuf, V>) -> Vec<widgets::FileNode> {
    let mut paths: BTreeSet<PathBuf> = BTreeSet::new();
    for path in files.keys() {
        let mut ancestors = PathBuf::new();
        for component in path.components() {
            ancestors.push(component);
            paths.insert(ancestors.clone());
        }
    }
    paths
        .into_iter()
        .map(|path| widgets::FileNode {
            depth: path.components().count().saturating_sub(1),
            // 元素 id / 树选中 id 归一为斜杠形（跨平台稳定，走查断言按此 id 命中），非显示面与拼接面
            rel: path.display().to_string().replace('\\', "/"), // ast-grep-ignore: forge-ui-no-hardcoded-path-separator
            name: path.file_name().map_or_else(
                || path.display().to_string(),
                |name| name.to_string_lossy().into_owned(),
            ),
        })
        .collect()
}

#[must_use]
pub fn installed_agents(entry: &Entry) -> Vec<usize> {
    entry
        .statuses
        .iter()
        .enumerate()
        .filter(|(_, status)| **status != EntryStatus::Missing)
        .map(|(ix, _)| ix)
        .collect()
}

#[must_use]
pub fn pending_uninstall_agents(entry: &Entry) -> Vec<usize> {
    entry
        .statuses
        .iter()
        .enumerate()
        .filter(|(_, status)| **status == EntryStatus::PendingUninstall)
        .map(|(ix, _)| ix)
        .collect()
}

#[must_use]
pub fn default_install_selection(entry: &Entry) -> BTreeSet<usize> {
    entry
        .statuses
        .iter()
        .enumerate()
        .filter(|(_, status)| {
            matches!(
                **status,
                EntryStatus::Missing | EntryStatus::Stale | EntryStatus::Unknown
            )
        })
        .map(|(ix, _)| ix)
        .collect()
}

// common/ 只依赖 gpui-kit，内核状态的映射收敛在页面侧共享辅助层（experts/hooks 复用此 impl）。
impl From<EntryStatus> for widgets::EntryStatus {
    fn from(status: EntryStatus) -> Self {
        match status {
            EntryStatus::Installed => Self::Installed,
            EntryStatus::Missing => Self::Missing,
            EntryStatus::Stale => Self::Stale,
            EntryStatus::PendingUninstall => Self::PendingUninstall,
            EntryStatus::Foreign => Self::Foreign,
            EntryStatus::Unknown => Self::Unknown,
        }
    }
}

/// 当前口径落点推导：生效视图取项目级那份（项目级装了任一 Agent）、用户级
/// 视图取用户根、项目级视图取项目根；无项目时一律用户根。
#[must_use]
pub fn view_scope_root(
    view_scope: ViewScope,
    project_root: Option<&Path>,
    project_installed: bool,
    user_root: &Path,
) -> (forge_agents::Scope, PathBuf) {
    let project_fallback = |root: &Path| (forge_agents::Scope::Project, root.to_path_buf());
    match view_scope {
        ViewScope::Project => project_root.map(project_fallback),
        ViewScope::Effective if project_installed => project_root.map(project_fallback),
        _ => None,
    }
    .unwrap_or_else(|| (forge_agents::Scope::User, user_root.to_path_buf()))
}

/// 单条目逐 Agent 的合并状态（UserBadge 保留原样供徽标渲染）。
#[must_use]
pub fn merged_statuses(
    entry: &Entry,
    project: Option<&Entry>,
    input: MergeInput,
) -> Vec<MergedStatus> {
    entry
        .statuses
        .iter()
        .enumerate()
        .map(|(ix, &user_status)| {
            catalog::merge_status(
                input,
                user_status,
                project
                    .and_then(|project| project.statuses.get(ix))
                    .copied(),
            )
        })
        .collect()
}

/// 两级扫描按条目名对齐合并为当前口径条目；「用户级」徽标位按已装计数。
#[must_use]
pub fn merged_entries(input: MergeInput, user: &[Entry], project: Option<&[Entry]>) -> Vec<Entry> {
    user.iter()
        .map(|entry| {
            let project_entry = project.and_then(|entries| {
                entries
                    .iter()
                    .find(|candidate| candidate.name == entry.name)
            });
            let mut merged = entry.clone();
            merged.statuses = merged_statuses(entry, project_entry, input)
                .into_iter()
                .map(|status| match status {
                    MergedStatus::Level(status) => status,
                    MergedStatus::UserBadge => EntryStatus::Installed,
                })
                .collect();
            merged
        })
        .collect()
}

/// 徽标状态：合并状态映射为 mini badge / 「用户级」徽标。
fn scope_status_badges(cx: &App, merged: &[MergedStatus]) -> AnyElement {
    let agents = catalog::agent_display_names();
    let badges: Vec<AnyElement> = agents
        .iter()
        .zip(merged.iter())
        .map(|(agent, status)| match status {
            MergedStatus::UserBadge => widgets::user_badge(cx),
            MergedStatus::Level(status) => widgets::mini_badge(
                cx,
                badge_mini_state(*status),
                format!(
                    "{agent} {}",
                    widgets::status_word(widgets::EntryStatus::from(*status))
                ),
            ),
        })
        .collect();
    h_flex().gap_1().children(badges).into_any_element()
}

fn badge_mini_state(status: EntryStatus) -> widgets::MiniBadgeState {
    match status {
        EntryStatus::Installed => widgets::MiniBadgeState::Synced,
        EntryStatus::Stale | EntryStatus::PendingUninstall => widgets::MiniBadgeState::Warn,
        _ => widgets::MiniBadgeState::Default,
    }
}

type SourceFilesMap = BTreeMap<PathBuf, String>;
type SkillSourceCache = BTreeMap<String, Result<SourceFilesMap, String>>;

pub struct SkillsPage {
    state: SkillsState,
    search: Entity<InputState>,
    name_input: Entity<InputState>,
    tree_input: Entity<InputState>,
    source_area: Entity<TextareaState>,
    agent_select: Entity<AgentSelectState>,
    panel_ctl: widgets::FloatingPanelCtl,
    panel_drag: Option<(f32, f32)>,
    panel_moved: f32,
    edit_tree: Entity<TreeState>,
    view_tree: Entity<TreeState>,
    edit_tree_sync: Option<(Vec<String>, String)>,
    view_tree_sync: Option<(Vec<String>, String)>,
    import_dialog: Option<Entity<widgets::ImportDialogState>>,
    project_select: Entity<ProjectSelectState>,
    projects: Vec<crate::project_list::ProjectRow>,
    view_scope: ViewScope,
    project_key: Option<String>,
    project_name: Option<String>,
    project_root: Option<PathBuf>,
    /// 两级扫描快照（装配期后台 Task 算好，render 与事件只读内存）。
    scan: catalog::TwoLevelSnapshot,
    source_cache: SkillSourceCache,
    /// 种子选中项：快照就绪后再应用到状态（后台装配时条目尚未在场）。
    pending_selection: Option<String>,
    /// 装配种子是否已应用（首个快照重建状态；此后写径回流不重置用户状态）。
    scan_seeded: bool,
    list_scroll: ScrollHandle,
    pending_scroll_to: Option<String>,
    studio: Option<gpui_kit::WeakEntity<crate::shell::Studio>>,
    _search_events: Subscription,
    _name_events: Subscription,
    _tree_events: Subscription,
    _source_events: Subscription,
    _edit_tree_events: Subscription,
    _view_tree_events: Subscription,
    _project_events: Subscription,
}

impl std::fmt::Debug for SkillsPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkillsPage")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<NavEvent> for SkillsPage {}
impl EventEmitter<ScopeEvent> for SkillsPage {}

impl EventEmitter<crate::shell_counts::ShellStatus> for SkillsPage {}

#[expect(
    clippy::too_many_lines,
    reason = "页面装配：输入实体、订阅与初始状态的声明逐一展开，拆分反而散落上下文"
)]
pub fn build<W: 'static>(
    window: &mut Window,
    cx: &mut Context<W>,
    seed: &PageSeed,
) -> Entity<SkillsPage> {
    let studio = cx
        .entity()
        .into_any()
        .downcast::<crate::shell::Studio>()
        .ok()
        .map(|entity| entity.downgrade());
    let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索技能…"));
    let name_input =
        cx.new(|cx| InputState::new(window, cx).placeholder("技能标识（小写字母、数字、连字符）"));
    let tree_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入文件名，回车创建"));
    let source_area = cx.new(|cx| TextareaState::new(window, cx).rows(18));
    let state = SkillsState::initial(&[]);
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
             cx: &mut Context<SkillsPage>| {
                let SelectEvent::Confirm(value) = event;
                let Some(label) = value else {
                    return;
                };
                if let Some(ix) = widgets::project_option_labels(&page.projects)
                    .iter()
                    .position(|option| option == label)
                    && let Some(pick) = &mut page.state.install_pick
                {
                    pick.target.project_key = Some(page.projects[ix].key.clone());
                }
                cx.notify();
            },
        );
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
                        .apply(SkillsEvent::Query(query), &page.user_entries());
                    cx.notify();
                }
            },
        );
        let name_events = cx.subscribe_in(
            &name_input,
            window,
            |page, _, event: &InputEvent, window: &mut Window, cx: &mut Context<SkillsPage>| {
                if matches!(event, InputEvent::Change) {
                    let name = page.name_input.read(cx).value().to_string();
                    page.state = page
                        .state
                        .clone()
                        .apply(SkillsEvent::SetDraftName(name), &page.user_entries());
                    page.sync_active_source(window, cx);
                    cx.notify();
                }
            },
        );
        let tree_events = cx.subscribe_in(
            &tree_input,
            window,
            |page, _, event: &InputEvent, window: &mut Window, cx: &mut Context<SkillsPage>| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let raw = page.tree_input.read(cx).value().to_string();
                    page.commit_new_file(&raw, window, cx);
                }
            },
        );
        let source_events = cx.subscribe(
            &source_area,
            |page, _, event: &InputEvent, cx: &mut Context<SkillsPage>| {
                if matches!(event, InputEvent::Change) {
                    let source = page.source_area.read(cx).value().to_string();
                    page.state = page
                        .state
                        .clone()
                        .apply(SkillsEvent::SetDraftSource(source), &page.user_entries());
                    cx.notify();
                }
            },
        );
        let edit_tree = cx.new(|cx| TreeState::new(cx));
        let view_tree = cx.new(|cx| TreeState::new(cx));
        let edit_tree_events = cx.observe_in(&edit_tree, window, |page, tree, window, cx| {
            page.follow_tree_file(&tree, false, window, cx);
        });
        let view_tree_events = cx.observe_in(&view_tree, window, |page, tree, window, cx| {
            page.follow_tree_file(&tree, true, window, cx);
        });
        let mut page = SkillsPage {
            state,
            search,
            name_input,
            tree_input,
            source_area,
            agent_select,
            project_select,
            projects,
            view_scope: seed.view_scope,
            project_key: seed.project_key.clone(),
            project_name: seed.project_name.clone(),
            project_root: seed.project_root.clone(),
            scan: catalog::TwoLevelSnapshot::Loading,
            source_cache: BTreeMap::new(),
            pending_selection: seed.selection.clone(),
            scan_seeded: false,
            list_scroll: ScrollHandle::default(),
            pending_scroll_to: None,
            studio,
            panel_ctl: widgets::FloatingPanelCtl::default(),
            panel_drag: None,
            panel_moved: 0.0,
            edit_tree,
            view_tree,
            edit_tree_sync: None,
            view_tree_sync: None,
            import_dialog: None,
            _search_events: search_events,
            _name_events: name_events,
            _tree_events: tree_events,
            _source_events: source_events,
            _edit_tree_events: edit_tree_events,
            _view_tree_events: view_tree_events,
            _project_events: project_events,
        };
        page.reload_scan(cx);
        page
    })
}

fn skill_source(name: &str) -> Option<&'static str> {
    SKILLS
        .iter()
        .find(|(skill, _)| *skill == name)
        .map(|(_, source)| *source)
}

fn skill_agent_render_parts(
    view: &forge_agents::SkillView,
) -> (Option<String>, Vec<(String, String)>) {
    match &view.status {
        ViewStatus::Unavailable(reason) => (Some(reason.clone()), Vec::new()),
        ViewStatus::Ready => (
            None,
            view.files
                .iter()
                .map(|file| (file.rel_path.clone(), file.text.clone()))
                .collect(),
        ),
    }
}

pub fn view_source_files(
    entry: &Entry,
    forge_home: &Path,
) -> Result<BTreeMap<PathBuf, String>, String> {
    match entry.origin {
        catalog::Origin::Builtin => {
            let mut files = BTreeMap::new();
            files.insert(
                PathBuf::from("SKILL.md"),
                skill_source(&entry.name).unwrap_or("").to_string(),
            );
            Ok(files)
        }
        catalog::Origin::Custom => capabilities::read_skill(forge_home, &entry.name)
            .map(|raw| {
                raw.into_iter()
                    .map(|(path, bytes)| (path, String::from_utf8_lossy(&bytes).into_owned()))
                    .collect()
            })
            .map_err(|error| error.to_string()),
    }
}

pub use crate::common::labels::enabled_message;

#[must_use]
pub fn saved_message() -> &'static str {
    "已保存"
}

fn toggle_enabled_action(
    page: Entity<SkillsPage>,
    name: String,
) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    move |checked: &bool, window, cx: &mut App| {
        page.update(cx, |_, cx| {
            SkillsPage::toggle_enabled(&name, *checked, window, cx);
        });
    }
}

fn pick_agent_action(
    page: &gpui_kit::WeakEntity<SkillsPage>,
    ix: usize,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + Clone + 'static {
    let page = page.clone();
    move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
        page.update(cx, |page, cx| page.pick_agent(ix, cx)).ok();
    }
}

fn sync_file_tree(
    tree: &Entity<TreeState>,
    nodes: &[widgets::FileNode],
    active: &str,
    sync: &mut Option<(Vec<String>, String)>,
    cx: &mut Context<SkillsPage>,
) {
    let signature: Vec<String> = nodes.iter().map(|node| node.rel.clone()).collect();
    // 与 FileNode.rel 同一 id 归一口径（见 file_tree_nodes 处豁免说明）
    let active = active.replace('\\', "/"); // ast-grep-ignore: forge-ui-no-hardcoded-path-separator
    let (known_files, known_active) = sync.clone().unwrap_or_else(|| (Vec::new(), String::new()));
    if known_files == signature && known_active == active {
        return;
    }
    let active_id = SharedString::from(active.clone());
    tree.update(cx, |tree, cx| {
        if known_files != signature {
            tree.set_items(widgets::file_tree_items(nodes), cx);
        }
        tree.set_selected_index(tree.index_of(&active_id), cx);
    });
    *sync = Some((signature, active));
}

impl SkillsPage {
    fn render_toolbar(
        &mut self,
        view: SkillView,
        target_dir: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let mono = theme.mono_font_family.clone();
        let muted = theme.muted_foreground;
        let leading = (view == SkillView::AgentRender).then(|| {
            widgets::agent_select(
                cx,
                &self.agent_select,
                "skills-agent-select",
                &catalog::agent_display_names(),
            )
            .into_any_element()
        });
        let trailing = target_dir.map(|dir| {
            div()
                .min_w_0()
                .flex_shrink_1()
                .font_family(mono)
                .text_size(px(11.5))
                .text_color(muted)
                .text_ellipsis()
                .child(dir)
                .id("skill-toolbar-dir")
                .test_support()
                .into_any_element()
        });
        widgets::view_toolbar(
            cx,
            "skills-view-seg",
            &VIEW_OPTIONS,
            view_index(view),
            cx.listener(|page, index: &usize, _, cx| {
                page.state = page
                    .state
                    .clone()
                    .apply(SkillsEvent::SetView(view_of(*index)), &page.user_entries());
                cx.notify();
            }),
            leading,
            trailing,
        )
    }

    #[must_use]
    pub fn state(&self) -> &SkillsState {
        &self.state
    }

    fn cached_source_files(&self, entry: &Entry) -> Result<BTreeMap<PathBuf, String>, String> {
        match entry.origin {
            catalog::Origin::Builtin => {
                let mut files = BTreeMap::new();
                files.insert(
                    PathBuf::from("SKILL.md"),
                    skill_source(&entry.name).unwrap_or("").to_string(),
                );
                Ok(files)
            }
            catalog::Origin::Custom => self
                .source_cache
                .get(&entry.name)
                .cloned()
                .unwrap_or_else(|| Err("技能正本尚未加载".to_string())),
        }
    }

    fn render_source_error(
        head: AnyElement,
        error: &str,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Option<AnyElement>) {
        let theme = cx.theme();
        let on_retry = cx.listener(|page, _, _, cx| page.reload_scan(cx));
        let detail = v_flex().flex_1().min_h_0().min_w_0().child(head).child(
            h_flex()
                .id("skill-source-error")
                .test_support()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_3()
                .p_4()
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(theme.muted_foreground)
                        .child(format!("读取技能正本失败：{error}")),
                )
                .child(
                    Button::new("skill-source-retry")
                        .small()
                        .label("重试")
                        .on_click(on_retry),
                ),
        );
        (
            Self::with_panel_tracking(detail, cx).into_any_element(),
            None,
        )
    }

    /// 装配期与写径回流的统一读入口：单 kind 两级扫描进后台 Task，
    /// 完成后回填内存快照；render 与事件处理器只读快照，零读盘。
    fn reload_scan(&mut self, cx: &mut Context<Self>) {
        let project_root = self.project_root.clone();
        cx.spawn(async move |page, cx| {
            let (scan, sources) = cx
                .background_spawn(async move { scan_skills_with_sources(project_root.as_deref()) })
                .await;
            let _ = page.update(cx, |page, cx| {
                page.scan = match scan {
                    Ok(entries) => catalog::TwoLevelSnapshot::Ready(entries),
                    Err(reason) => catalog::TwoLevelSnapshot::Failed(reason),
                };
                page.source_cache = sources;
                page.apply_pending_selection();
                cx.notify();
            });
        })
        .detach();
    }

    /// 写径完成后的失效重读：busy 保持到重扫落地才清（导入完成 ≠ 列表含新条目）。
    fn reload_scan_holding_busy(&mut self, cx: &mut Context<Self>) {
        let project_root = self.project_root.clone();
        cx.spawn(async move |page, cx| {
            let (scan, sources) = cx
                .background_spawn(async move { scan_skills_with_sources(project_root.as_deref()) })
                .await;
            let _ = page.update(cx, |page, cx| {
                page.scan = match scan {
                    Ok(entries) => catalog::TwoLevelSnapshot::Ready(entries),
                    Err(reason) => catalog::TwoLevelSnapshot::Failed(reason),
                };
                page.source_cache = sources;
                page.apply_pending_selection();
                page.apply_pending_scroll();
                page.state = page
                    .state
                    .clone()
                    .apply(SkillsEvent::SetBusy(false), &page.scan_entries());
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_pending_scroll(&mut self) {
        let Some(name) = self.pending_scroll_to.take() else {
            return;
        };
        let entries = self.scan_entries();
        if let Some(ix) = self
            .state
            .visible(&entries)
            .iter()
            .position(|entry| entry.name == name)
        {
            self.list_scroll.scroll_to_item(ix);
        }
    }

    /// 快照就绪后应用装配种子：种子选中项优先；无种子且尚无选中（装配期
    /// 条目未在场）时补默认首个——不整体重建状态，不冲掉 Loading 期用户操作。
    fn apply_pending_selection(&mut self) {
        if self.scan_seeded {
            return;
        }
        self.scan_seeded = true;
        let entries = self.scan_entries();
        if let Some(name) = self.pending_selection.take() {
            self.state = self
                .state
                .clone()
                .apply(SkillsEvent::Select(Some(name)), &entries);
        } else if self.state.selected.is_none() {
            self.state.selected = entries.first().map(|entry| entry.name.clone());
        }
    }

    /// 扫描快照是否就绪（装配期后台 Task 完成后为 true）。
    #[must_use]
    pub fn scan_is_ready(&self) -> bool {
        self.ready_scan().is_some()
    }

    fn ready_scan(&self) -> Option<&catalog::TwoLevelEntries> {
        match &self.scan {
            catalog::TwoLevelSnapshot::Ready(entries) => Some(entries),
            catalog::TwoLevelSnapshot::Loading | catalog::TwoLevelSnapshot::Failed(_) => None,
        }
    }

    /// 读失败兜底态：横幅提示 + 重试按钮——空数据与读失败必须可区分。
    fn scan_failed_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let catalog::TwoLevelSnapshot::Failed(reason) = &self.scan else {
            return None;
        };
        let theme = cx.theme();
        let on_retry = cx.listener(|page, _, _, cx| page.reload_scan(cx));
        Some(
            h_flex()
                .id("skills-scan-failed")
                .test_support()
                .flex_shrink_0()
                .items_center()
                .justify_between()
                .px(px(16.))
                .py(px(8.))
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme.muted_foreground)
                        .child(format!("读取失败：{reason}")),
                )
                .child(
                    Button::new("skills-scan-retry")
                        .small()
                        .label("重试")
                        .on_click(on_retry),
                )
                .into_any_element(),
        )
    }

    /// 快照中的用户级条目（未就绪时为空，事件处理器只读内存）。
    fn user_entries(&self) -> Vec<Entry> {
        self.ready_scan()
            .map_or_else(Vec::new, |entries| entries.user.clone())
    }

    /// 当前口径的条目与逐 Agent 合并状态（只读装配期快照，零读盘）。
    fn scan_view(&self) -> Vec<(Entry, Vec<MergedStatus>)> {
        let Some(entries) = self.ready_scan() else {
            return Vec::new();
        };
        let input = catalog::merge_input(self.view_scope);
        entries
            .user
            .iter()
            .map(|entry| {
                let project_entry = entries.project.as_ref().and_then(|project| {
                    project
                        .iter()
                        .find(|candidate| candidate.name == entry.name)
                });
                let statuses = merged_statuses(entry, project_entry, input);
                let mut merged = entry.clone();
                merged.statuses = statuses
                    .iter()
                    .map(|status| match status {
                        MergedStatus::Level(status) => *status,
                        MergedStatus::UserBadge => EntryStatus::Installed,
                    })
                    .collect();
                (merged, statuses)
            })
            .collect()
    }

    /// 当前口径条目（只读装配期快照，供壳与测试读面）。
    #[must_use]
    pub fn scan_entries(&self) -> Vec<Entry> {
        self.scan_view()
            .into_iter()
            .map(|(entry, _)| entry)
            .collect()
    }

    fn project_statuses(&self, name: &str) -> Option<Vec<EntryStatus>> {
        let project = self.ready_scan()?.project.as_ref()?;
        Some(
            project
                .iter()
                .find(|entry| entry.name == name)
                .map_or_else(Vec::new, |entry| entry.statuses.clone()),
        )
    }

    fn project_row(&self, key: Option<&str>) -> Option<&crate::project_list::ProjectRow> {
        key.and_then(|key| self.projects.iter().find(|row| row.key == key))
    }

    /// 安装对话框所选落点 → 写径目标（项目级取所选项目的 path 为项目根）；
    /// 项目级无有效根时给 None——不回落用户根，不落任何写径。
    fn install_write_target(&self, pick: &InstallPick) -> Option<WriteTarget> {
        let project_row = self.project_row(pick.target.project_key.as_deref());
        let root = match pick.target.scope {
            forge_agents::Scope::User => catalog::user_root(),
            forge_agents::Scope::Project => project_row
                .map(|row| PathBuf::from(&row.path))
                .or_else(|| self.project_root.clone())
                .filter(|root| !root.as_os_str().is_empty())?,
        };
        let (project_name, project_key) = match pick.target.scope {
            forge_agents::Scope::User => (None, None),
            forge_agents::Scope::Project => (
                project_row.map_or(self.project_name.clone(), |row| Some(row.title.clone())),
                Some(
                    pick.target
                        .project_key
                        .clone()
                        .unwrap_or_else(|| self.project_key.clone().unwrap_or_default()),
                ),
            ),
        };
        Some(WriteTarget {
            scope: pick.target.scope,
            root,
            project_name,
            project_key,
        })
    }
    #[must_use]
    pub fn note_panel_visible(&self) -> bool {
        note_panel_visible(self.state.view, &self.note_fields(&self.user_entries()))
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
                .apply(SkillsEvent::SetPreviewAgent(ix), &self.user_entries());
            cx.notify();
        }
    }

    pub fn select(&mut self, name: &str, cx: &mut Context<Self>) {
        self.state = self.state.clone().apply(
            SkillsEvent::Select(Some(name.to_string())),
            &self.scan_entries(),
        );
        cx.notify();
    }

    fn sync_active_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.state.edit.as_ref() else {
            return;
        };
        let source = edit
            .files
            .get(&edit.active)
            .map_or("", String::as_str)
            .to_string();
        if self.source_area.read(cx).value().as_ref() == source.as_str() {
            return;
        }
        self.source_area.update(cx, |area, cx| {
            area.set_value(source.as_str(), window, cx);
        });
    }

    fn sync_edit_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.state.edit.clone() else {
            return;
        };
        self.name_input.update(cx, |input, cx| {
            input.set_value(edit.name.as_str(), window, cx);
        });
        let source = edit.files.get(&edit.active).map_or("", String::as_str);
        self.source_area.update(cx, |area, cx| {
            area.set_value(source, window, cx);
        });
        self.tree_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
    }

    pub fn begin_edit(&mut self, draft: EditDraft, window: &mut Window, cx: &mut Context<Self>) {
        self.state = self
            .state
            .clone()
            .apply(SkillsEvent::BeginEdit(draft), &self.user_entries());
        self.sync_edit_inputs(window, cx);
        cx.notify();
    }

    fn begin_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_edit(EditDraft::new_draft(""), window, cx);
    }

    fn begin_existing(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let files = match capabilities::read_skill(&catalog::forge_home(), name) {
            Ok(raw) => raw
                .into_iter()
                .map(|(path, bytes)| (path, String::from_utf8_lossy(&bytes).into_owned()))
                .collect(),
            Err(error) => {
                window.push_notification(
                    Notification::error(format!("读取技能正本失败：{error}")),
                    cx,
                );
                cx.notify();
                return;
            }
        };
        self.begin_edit(EditDraft::existing(name, files), window, cx);
    }

    pub fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        self.state = self
            .state
            .clone()
            .apply(SkillsEvent::CancelEdit, &self.user_entries());
        cx.notify();
    }

    fn save_edit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.state.edit.clone() else {
            return;
        };
        let files: BTreeMap<PathBuf, Vec<u8>> = edit
            .files
            .iter()
            .map(|(path, text)| (path.clone(), text.clone().into_bytes()))
            .collect();
        Self::spawn_write(
            WriteJob::Save {
                name: edit.name,
                files,
                is_new: edit.is_new,
            },
            cx,
        );
    }

    pub fn commit_new_file(&mut self, raw: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.state.edit.as_ref() else {
            return;
        };
        match validate_rel_path(raw) {
            Ok(path) if edit.files.contains_key(&path) => {
                window.push_notification(
                    Notification::error(format!("文件已存在：{}", path.display())),
                    cx,
                );
            }
            Ok(path) => {
                self.state = self.state.clone().apply(
                    SkillsEvent::CommitNewFile(path.clone()),
                    &self.user_entries(),
                );
                self.tree_input.update(cx, |input, cx| {
                    input.set_value("", window, cx);
                });
                self.sync_active_source(window, cx);
                window.push_notification(
                    Notification::success(format!("已新建文件 {}", path.display())),
                    cx,
                );
            }
            Err(error) => {
                let message = new_path_error_message(error);
                window.push_notification(Notification::error(message), cx);
            }
        }
        cx.notify();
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

    fn open_delete_dialog(&mut self, name: &str, _window: &mut Window, cx: &mut Context<Self>) {
        if self.state.busy {
            return;
        }
        self.state = self
            .state
            .clone()
            .apply(SkillsEvent::BeginDelete(name.to_string()), &[]);
        self.state.delete_scan = None;
        self.state.delete_failures = Vec::new();
        cx.notify();
        // 级联落点扫描进后台 Task，完成后回 UI 线程开对话框（读走后台 Task 纪律）。
        let home = catalog::forge_home();
        let user_root = catalog::user_root();
        let projects = self.projects.clone();
        let name = name.to_string();
        cx.spawn(async move |page, cx| {
            let pick = name.clone();
            let scan = cx
                .background_spawn(async move {
                    catalog::scan_delete_targets(
                        CapabilityKind::Skill,
                        &name,
                        &home,
                        &user_root,
                        &projects,
                    )
                })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                if page.state.delete_pick.as_deref() != Some(&pick) {
                    return;
                }
                page.state.delete_scan = Some(scan);
                cx.notify();
                page.show_delete_dialog(window, cx);
            });
        })
        .detach();
    }

    #[expect(
        clippy::too_many_lines,
        reason = "删除对话框的分组落点行、失败标记与确认动作一体成形，拆分会散落上下文"
    )]
    fn show_delete_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.state.delete_pick.clone() else {
            return;
        };
        let Some(scan) = self.state.delete_scan.clone() else {
            return;
        };
        let failures = self.state.delete_failures.clone();
        let total: usize = scan.groups.iter().map(|group| group.targets.len()).sum();
        let label = if total > 0 {
            format!("删除并卸载 ({total})")
        } else {
            "删除".to_string()
        };
        let user_root = catalog::user_root();
        let agents = catalog::agent_display_names();
        let border = cx.theme().border;
        let mono = cx.theme().mono_font_family.clone();
        let muted = cx.theme().muted_foreground;
        let page = cx.entity().downgrade();
        let on_confirm = {
            let page = page.clone();
            move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                page.update(cx, SkillsPage::confirm_delete).ok();
            }
        };
        window.open_dialog(cx, move |dialog, _, cx: &mut App| {
            let mut rows: Vec<AnyElement> = Vec::new();
            for group in &scan.groups {
                rows.push(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(group.label.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(muted)
                                .child(format!("{} 条", group.targets.len())),
                        )
                        .into_any_element(),
                );
                for target in &group.targets {
                    let path = catalog::install_target_path(
                        CapabilityKind::Skill,
                        target.agent_ix,
                        target.scope,
                        target
                            .project
                            .as_ref()
                            .map_or(user_root.as_path(), |project| project.root.as_path()),
                    );
                    let failed = failures
                        .iter()
                        .find(|failure| &failure.target == target)
                        .map(|failure| failure.reason.clone());
                    rows.push(delete_target_row(
                        cx,
                        agents[target.agent_ix],
                        &group.label,
                        &path,
                        failed,
                        border,
                        mono.clone(),
                    ));
                }
                let group_failures = scan
                    .failures
                    .iter()
                    .filter(|failure| failure.project_key == group.project_key)
                    .enumerate()
                    .map(|(failure_ix, failure)| {
                        let id = match &group.project_key {
                            Some(key) => format!("skill-delete-scan-fail-{key}-{failure_ix}"),
                            None => format!("skill-delete-scan-fail-user-{failure_ix}"),
                        };
                        div()
                            .id(SharedString::from(id))
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .child(format!("扫描失败：{}", failure.reason))
                            .into_any_element()
                    });
                rows.extend(group_failures);
            }
            dialog
                .w(px(560.))
                .title(format!("删除「{name}」"))
                .child(
                    v_flex()
                        .p_4()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(12.))
                                .child("将删除正本（技能为整目录树）。"),
                        )
                        .when(!scan.groups.is_empty(), |block| {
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
                    "skill-delete-cancel",
                    "skill-delete-confirm",
                    label.clone(),
                    Button::danger,
                    on_confirm.clone(),
                ))
                .on_ok({
                    let page = page.clone();
                    move |_, _, cx| {
                        page.update(cx, SkillsPage::confirm_delete).ok();
                        true
                    }
                })
                .on_cancel({
                    let page = page.clone();
                    move |_, _, cx| {
                        page.update(cx, SkillsPage::cancel_delete).ok();
                        true
                    }
                })
        });
    }

    fn open_install_dialog(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.busy {
            return;
        }
        let entries = self.scan_entries();
        let Some(entry) = entries.iter().find(|entry| entry.name == name).cloned() else {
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
        let project_installed = self
            .project_statuses(name)
            .is_some_and(|statuses| statuses.iter().any(catalog::level_installed));
        let both_levels = project_installed && entry.statuses.iter().any(catalog::level_installed);
        let uninstall_note = uninstalling && self.view_scope == ViewScope::Effective && both_levels;
        let default_scope = catalog::default_install_scope(self.view_scope, project_installed);
        self.state.install_pick = Some(InstallPick {
            name: name.to_string(),
            mode,
            selected: default_selected,
            target: catalog::InstallTargetPick {
                scope: default_scope,
                project_key: self.project_key.clone(),
            },
        });
        cx.notify();
        let statuses: Vec<widgets::EntryStatus> =
            entry.statuses.iter().map(|&status| status.into()).collect();
        let enabled = entry.enabled || builtin || uninstalling;
        self.show_install_dialog(
            uninstalling,
            builtin,
            uninstall_note,
            enabled,
            statuses,
            window,
            cx,
        );
    }

    #[expect(
        clippy::too_many_lines,
        reason = "安装/卸载对话框的落点单选、项目下拉、标题与逐 Agent 行一体成形，拆分会散落上下文"
    )]
    #[expect(
        clippy::too_many_arguments,
        reason = "对话框装配的开关与状态逐项传入，收拢成结构只会把参数换个地方堆"
    )]
    #[expect(
        clippy::fn_params_excessive_bools,
        reason = "卸载/内置/说明句/可用四个开关语义互斥不成组"
    )]
    #[expect(
        clippy::excessive_nesting,
        reason = "对话框闭包按渲染序装配：落点选择、项目下拉、逐 Agent 行同屏一体"
    )]
    fn show_install_dialog(
        &mut self,
        uninstalling: bool,
        builtin: bool,
        uninstall_note: bool,
        enabled: bool,
        statuses: Vec<widgets::EntryStatus>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = cx.entity().downgrade();
        let agents = catalog::agent_display_names();
        let border = cx.theme().border;
        let has_project = self
            .project_root
            .as_deref()
            .is_some_and(|root| !root.as_os_str().is_empty());
        window.open_dialog(cx, move |dialog, _, cx: &mut App| {
            let Some(pick) = page
                .upgrade()
                .and_then(|page| page.read(cx).state.install_pick.clone())
            else {
                return dialog.w(px(560.)).title("").child(v_flex());
            };
            let selected_count = pick.selected.len();
            let who = if pick.selected.is_empty() {
                "所选 Agent".to_string()
            } else {
                pick.selected
                    .iter()
                    .filter_map(|&ix| agents.get(ix).copied())
                    .collect::<Vec<_>>()
                    .join("、")
            };
            let title = if uninstalling {
                format!("卸载「{}」", pick.name)
            } else {
                match pick.target.scope {
                    forge_agents::Scope::Project => {
                        let project =
                            project_display_name(&page, pick.target.project_key.as_deref(), cx);
                        format!("将 {} 安装到项目 {project}，供 {who} 使用", pick.name)
                    }
                    forge_agents::Scope::User => {
                        format!("将 {} 安装到用户目录，供 {who} 在所有项目使用", pick.name)
                    }
                }
            };
            let label = if uninstalling {
                format!("执行卸载 ({selected_count})")
            } else {
                format!("安装 ({selected_count})")
            };
            let ok_id = if uninstalling {
                "skill-install-uninstall"
            } else {
                "skill-install-confirm"
            };
            let mut body = v_flex().p_4().gap_2();
            if enabled {
                body = body.child(div().text_size(px(12.)).child(if uninstalling {
                    "勾选要卸载的目标 Agent："
                } else {
                    "勾选要安装的目标 Agent："
                }));
                if uninstall_note {
                    body = body.child(
                        div()
                            .text_size(px(12.))
                            .child("卸载后，该项目将改用用户级那一份"),
                    );
                }
                if !uninstalling {
                    let scope_choice = match pick.target.scope {
                        forge_agents::Scope::Project => ScopeChoice::Project,
                        forge_agents::Scope::User => ScopeChoice::User,
                    };
                    let on_scope_change = {
                        let page = page.clone();
                        move |choice: ScopeChoice, _: &mut Window, cx: &mut App| {
                            page.update(cx, |page, cx| {
                                if let Some(pick) = &mut page.state.install_pick {
                                    pick.target.scope = match choice {
                                        ScopeChoice::Project => forge_agents::Scope::Project,
                                        ScopeChoice::User => forge_agents::Scope::User,
                                    };
                                }
                                cx.notify();
                            })
                            .ok();
                        }
                    };
                    body = body.child(widgets::scope_choice_row(
                        cx,
                        scope_choice,
                        has_project,
                        on_scope_change,
                    ));
                    let select = (scope_choice == ScopeChoice::Project)
                        .then(|| {
                            page.upgrade()
                                .map(|page| page.read(cx).project_select.clone())
                        })
                        .flatten();
                    body = body.when_some(select, |body, select| {
                        body.child(widgets::project_select(&select, "skill-project-select"))
                    });
                    let root = match pick.target.scope {
                        forge_agents::Scope::Project => {
                            install_project_root(&page, pick.target.project_key.as_deref(), cx)
                        }
                        forge_agents::Scope::User => Some(catalog::user_root()),
                    };
                    if pick.target.scope == forge_agents::Scope::Project && root.is_none() {
                        // 项目无根：项目级安装 fail-closed，绝不回落用户根/cwd。
                        body = body.child(widgets::warning_alert(
                            "skill-install-no-project-root",
                            "该项目没有工作目录根：请先为项目绑定工作目录，或改选用户级",
                        ));
                    }
                    let rows: Vec<(String, PathBuf)> = root.as_ref().map_or(Vec::new(), |root| {
                        pick.selected
                            .iter()
                            .filter_map(|&ix| agents.get(ix).map(|&agent| (ix, agent)))
                            .map(|(ix, agent)| {
                                (
                                    agent.to_string(),
                                    catalog::install_target_path(
                                        CapabilityKind::Skill,
                                        ix,
                                        pick.target.scope,
                                        root,
                                    ),
                                )
                            })
                            .collect()
                    });
                    body = body.child(widgets::target_path_rows(
                        cx,
                        "skill-install-targets",
                        &rows,
                    ));
                }
            } else {
                body = body.child(widgets::warning_alert(
                    "skill-install-disabled",
                    "该条目已禁用，启用后才能安装",
                ));
            }
            for (ix, &agent) in agents.iter().enumerate() {
                body = body.child(widgets::install_pick_row(
                    "skill",
                    ix,
                    agent,
                    enabled,
                    pick.selected.contains(&ix),
                    statuses.get(ix).copied(),
                    border,
                    pick_agent_action(&page, ix),
                    cx,
                ));
            }
            // 项目级落点必须解析出有效项目根，否则确认禁用（fail-closed）。
            let ok_enabled = pick.target.scope == forge_agents::Scope::User
                || install_project_root(&page, pick.target.project_key.as_deref(), cx).is_some();
            dialog
                .w(px(560.))
                .title(title)
                .child(body)
                .footer(widgets::dialog_footer_buttons(
                    "skill-install-cancel",
                    ok_id,
                    label.clone(),
                    move |button| {
                        button
                            .primary()
                            .label(label.clone())
                            .disabled(!enabled || selected_count == 0 || !ok_enabled)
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
                .on_cancel({
                    let page = page.clone();
                    move |_, _, cx| {
                        page.update(cx, SkillsPage::cancel_install).ok();
                        true
                    }
                })
        });
    }

    fn pick_agent(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.state = self
            .state
            .clone()
            .apply(SkillsEvent::PickAgents(vec![ix]), &self.scan_entries());
        cx.notify();
    }

    fn run_install_pick(&mut self, builtin: bool, cx: &mut Context<Self>) {
        let Some(pick) = self.state.install_pick.clone() else {
            return;
        };
        // 项目级无有效根：fail-closed 不落写径（对话框已禁用确认，此为兜底）。
        let Some(target) = self.install_write_target(&pick) else {
            return;
        };
        let agents = pick.selected.into_iter().collect();
        let job = match pick.mode {
            PickMode::Install => {
                if builtin {
                    WriteJob::InstallBuiltin {
                        name: pick.name,
                        agents,
                        target,
                    }
                } else {
                    WriteJob::InstallCustom {
                        name: pick.name,
                        agents,
                        target,
                    }
                }
            }
            PickMode::Uninstall => WriteJob::Uninstall {
                name: pick.name,
                agents,
                target,
            },
        };
        self.run_write(job, cx);
    }

    fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.state = self.state.clone().apply(SkillsEvent::CancelDelete, &[]);
        cx.notify();
    }

    fn cancel_install(&mut self, cx: &mut Context<Self>) {
        self.state = self.state.clone().apply(SkillsEvent::CancelInstall, &[]);
        cx.notify();
    }

    fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.state.delete_pick.clone() else {
            return;
        };
        let Some(scan) = self.state.delete_scan.clone() else {
            return;
        };
        self.state = self.state.clone().apply(SkillsEvent::SetBusy(true), &[]);
        cx.notify();
        let home = catalog::forge_home();
        let user_root = catalog::user_root();
        let toast_name = name.clone();
        cx.spawn(async move |page, cx| {
            let outcome = cx
                .background_spawn(async move {
                    catalog::delete_cascade(&home, CapabilityKind::Skill, &name, &user_root, &scan)
                })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                let deleted = outcome.canonical_deleted();
                let catalog::DeleteCascadeOutcome {
                    failures,
                    canonical_delete_error,
                } = outcome;
                if deleted {
                    page.state = page.state.clone().apply(SkillsEvent::ConfirmDelete, &[]);
                    page.state.busy = false;
                    window.push_notification(
                        Notification::success(format!("已删除技能 {toast_name}")),
                        cx,
                    );
                    page.reload_scan(cx);
                } else if !failures.is_empty() {
                    page.state = page
                        .state
                        .clone()
                        .apply(SkillsEvent::DeleteFailed(failures), &[]);
                    page.show_delete_dialog(window, cx);
                } else {
                    page.state = page.state.clone().apply(SkillsEvent::ConfirmDelete, &[]);
                    page.state.busy = false;
                    window.push_notification(
                        Notification::error(format!(
                            "删除技能失败：{}",
                            canonical_delete_error.unwrap_or_default()
                        )),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.busy {
            return;
        }
        let options = widgets::ImportDialogOptions {
            page: widgets::ImportPage::Skills,
            id_prefix: "skill-import",
            title: "导入技能",
            hint: "技能取子目录名 / 压缩包顶层目录名",
            preview: catalog::import::preview_adapter(CapabilityKind::Skill),
            check_name: catalog::import::name_checker(CapabilityKind::Skill),
        };
        let state = widgets::ImportDialogState::new(options.clone(), window, cx);
        self.import_dialog = Some(state.clone());
        cx.notify();
        let page = cx.entity().downgrade();
        let on_confirm: widgets::ImportConfirm =
            std::sync::Arc::new(move |spec, target_name, overwrite, _, cx| {
                page.update(cx, |page, cx| {
                    page.run_import(spec, target_name, overwrite, cx);
                })
                .ok();
            });
        widgets::open_import_dialog(&options, state, on_confirm, window, cx);
    }

    #[expect(
        clippy::excessive_nesting,
        reason = "导入回流域按对话框/直调两态就地收口，拆出只换地方堆参数"
    )]
    pub fn run_import(
        &mut self,
        spec: widgets::ImportSpec,
        target_name: Option<String>,
        overwrite: bool,
        cx: &mut Context<Self>,
    ) {
        if self.state.busy {
            return;
        }
        self.state = self
            .state
            .clone()
            .apply(SkillsEvent::SetBusy(true), &self.user_entries());
        if let Some(dialog) = &self.import_dialog {
            dialog.update(cx, |dialog, cx| dialog.set_busy(true, cx));
        }
        cx.notify();
        let dialog = self.import_dialog.clone();
        let attempted_override = target_name.clone();
        cx.spawn(async move |page, cx| {
            let outcome = cx
                .background_spawn(async move {
                    catalog::import::run_blocking(
                        CapabilityKind::Skill,
                        &spec,
                        target_name,
                        overwrite,
                    )
                })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                let attempted = attempted_override.or_else(|| {
                    dialog
                        .as_ref()
                        .and_then(|dialog| dialog.read(cx).preview_name())
                });
                match outcome {
                    Ok(imported) => {
                        if dialog.is_some() {
                            window.close_dialog(cx);
                            page.import_dialog = None;
                        }
                        window.push_notification(
                            Notification::success(format!("已导入技能 {}", imported.name)),
                            cx,
                        );
                        page.state = page.state.clone().apply(
                            SkillsEvent::Select(Some(imported.name.clone())),
                            &page.scan_entries(),
                        );
                        page.pending_scroll_to = Some(imported.name);
                        page.reload_scan_holding_busy(cx);
                    }
                    Err(error) => {
                        page.state = page
                            .state
                            .clone()
                            .apply(SkillsEvent::SetBusy(false), &page.user_entries());
                        if let Some(dialog) = &dialog {
                            let attempted = attempted.as_deref();
                            dialog.update(cx, |dialog, cx| {
                                dialog.set_busy(false, cx);
                                dialog.set_error(
                                    Some(catalog::import::error_message(&error, attempted)),
                                    cx,
                                );
                            });
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn run_write(&mut self, job: WriteJob, cx: &mut Context<Self>) {
        self.state = self
            .state
            .clone()
            .apply(SkillsEvent::ConfirmInstall, &self.scan_entries());
        cx.notify();
        Self::spawn_write(job, cx);
    }

    fn spawn_write(job: WriteJob, cx: &mut Context<Self>) {
        let home = catalog::forge_home();
        let user_root = catalog::user_root();
        cx.spawn(async move |page, cx| {
            let outcome = cx
                .background_spawn(async move { perform_write(&job, &home, &user_root) })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                match outcome {
                    WriteOutcome::Installed {
                        name,
                        uninstall,
                        target,
                        outcomes,
                    } => {
                        page.state = page
                            .state
                            .clone()
                            .apply(SkillsEvent::SetBusy(false), &page.scan_entries());
                        page.push_install_toasts(&name, uninstall, &target, &outcomes, window, cx);
                        page.reload_scan(cx);
                    }
                    WriteOutcome::Saved { .. } => {
                        page.state = page.state.clone().apply(SkillsEvent::Save, &[]);
                        window.push_notification(Notification::success(saved_message()), cx);
                        page.reload_scan(cx);
                    }
                    WriteOutcome::SaveFailed { name: _, reason } => {
                        page.state = page
                            .state
                            .clone()
                            .apply(SkillsEvent::SaveFailed(reason.clone()), &[]);
                        window.push_notification(
                            Notification::error(format!("保存技能失败：{reason}")),
                            cx,
                        );
                    }
                    WriteOutcome::Toggled { name, enabled } => {
                        window
                            .push_notification(Notification::success(enabled_message(enabled)), cx);
                        page.state = page.state.clone().apply(
                            SkillsEvent::ToggleEnabled { name, enabled },
                            &page.scan_entries(),
                        );
                        page.reload_scan(cx);
                    }
                    WriteOutcome::ToggleFailed { reason } => {
                        window.push_notification(Notification::error(reason), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 写径回流：逐 Agent 经 window.push_notification 发 toast（挂窗口不挂页面）。
    #[expect(
        clippy::excessive_nesting,
        reason = "逐 Agent toast 的取数、文案与可点跳转按序装配在同一循环内"
    )]
    fn push_install_toasts(
        &mut self,
        name: &str,
        uninstall: bool,
        target: &WriteTarget,
        outcomes: &[AgentOutcome],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let agents = catalog::agent_display_names();
        let switchable = target.scope == forge_agents::Scope::Project
            && target.project_key.as_deref() != self.project_key.as_deref()
            && self.studio.is_some();
        for outcome in outcomes {
            let agent = agents.get(outcome.agent_ix).copied().unwrap_or("");
            let hints = AGENTS
                .get(outcome.agent_ix)
                .map_or(&[] as &[(forge_agents::HintScope, &'static str)], |agent| {
                    agent.definition().install.hints
                });
            let failure = outcome.result.as_ref().err().map(String::as_str);
            let text = catalog::toast_copy(&catalog::ToastCopy {
                capability: name,
                agent,
                scope: target.scope,
                project_name: target.project_name.as_deref(),
                uninstall,
                failure,
                backed_up: catalog::emit_has_prefix(&outcome.lines, catalog::EMIT_BACKUP_PREFIX),
                host_hint: failure.is_none()
                    && catalog::emit_host_hint(&outcome.lines, hints, target.scope),
                mcp_skipped: catalog::emit_has_prefix(
                    &outcome.lines,
                    catalog::EMIT_MCP_SKIP_PREFIX,
                ),
                switch_hint: switchable,
            });
            let note = if failure.is_some() {
                Notification::error(text)
            } else {
                Notification::success(text)
            };
            let note = if switchable && failure.is_none() {
                match (self.studio.clone(), target.project_key.clone()) {
                    (Some(studio), Some(key)) => note.on_click(move |_, _, cx| {
                        studio
                            .update(cx, |studio, cx| {
                                studio.jump_for_toast(&key, PageId::Skills, cx);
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
        cx.notify();
    }

    fn panel_down_listener(
        &mut self,
        entries: &[Entry],
        window: &mut Window,
        cx: &mut Context<Self>,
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
                .apply(SkillsEvent::MoveNotePanel { dx, dy }, &page.user_entries());
            page.panel_drag = Some((event.position.x.as_f32(), event.position.y.as_f32()));
            page.panel_moved += dx.abs() + dy.abs();
            cx.notify();
        });
        let on_up = Self::panel_up_listener(cx);
        widgets::floating_note_panel(
            cx,
            window.viewport_size().width,
            "落盘差异说明",
            &self.note_fields(entries),
            self.state.panel,
            &self.panel_ctl,
            widgets::FloatingPanelHandlers {
                on_down: Box::new(on_down),
                on_move: Box::new(on_move),
                on_up: Box::new(on_up),
            },
        )
    }

    fn note_fields(&self, entries: &[Entry]) -> Vec<widgets::NoteField> {
        let Some(name) = self.state.selected.as_deref() else {
            return Vec::new();
        };
        let Some(entry) = entries.iter().find(|entry| entry.name == name) else {
            return Vec::new();
        };
        let Ok(files) = self.cached_source_files(entry) else {
            return Vec::new();
        };
        let canonical = files
            .get(Path::new("SKILL.md"))
            .cloned()
            .unwrap_or_default();
        let project_installed = self
            .project_statuses(name)
            .and_then(|statuses| statuses.get(self.state.preview_agent_ix).copied())
            .is_some_and(|status| catalog::level_installed(&status));
        let (scope, view_root) = view_scope_root(
            self.view_scope,
            self.project_root.as_deref(),
            project_installed,
            &catalog::user_root(),
        );
        let view = catalog::skill_view(
            self.state.preview_agent_ix,
            scope,
            &view_root,
            name,
            &canonical,
        );
        catalog::skill_note_fields(&view)
    }

    fn select_view_file(&mut self, rel: &str, cx: &mut Context<Self>) {
        self.state = self.state.clone().apply(
            SkillsEvent::SelectViewFile(PathBuf::from(rel)),
            &self.scan_entries(),
        );
        cx.notify();
    }

    #[must_use]
    pub fn edit_tree(&self) -> &Entity<TreeState> {
        &self.edit_tree
    }

    #[must_use]
    pub fn view_tree(&self) -> &Entity<TreeState> {
        &self.view_tree
    }

    fn follow_tree_file(
        &mut self,
        tree: &Entity<TreeState>,
        viewing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = tree
            .read(cx)
            .selected_item()
            .map(|item| item.id.to_string())
        else {
            return;
        };
        let in_edit = self.state.edit.is_some();
        if viewing == in_edit {
            return;
        }
        if let Some(entry) = tree.read(cx).selected_entry()
            && entry.is_folder()
        {
            return;
        }
        if viewing {
            if self.state.view_file.as_path() != Path::new(id.as_str()) {
                self.select_view_file(&id, cx);
            }
        } else if self
            .state
            .edit
            .as_ref()
            .is_some_and(|edit| edit.active.as_path() != Path::new(id.as_str()))
        {
            self.select_draft_file(&id, window, cx);
        }
    }

    fn sync_edit_tree(
        &mut self,
        nodes: &[widgets::FileNode],
        active: &str,
        cx: &mut Context<Self>,
    ) {
        sync_file_tree(&self.edit_tree, nodes, active, &mut self.edit_tree_sync, cx);
    }

    fn sync_view_tree(
        &mut self,
        nodes: &[widgets::FileNode],
        active: &str,
        cx: &mut Context<Self>,
    ) {
        sync_file_tree(&self.view_tree, nodes, active, &mut self.view_tree_sync, cx);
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
                    .apply(SkillsEvent::ToggleNotePanel, &page.user_entries());
            }
            cx.notify();
        })
    }

    fn render_list(
        &mut self,
        entries: &[(Entry, Vec<MergedStatus>)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let list: Vec<Entry> = entries.iter().map(|(entry, _)| entry.clone()).collect();
        let visible: Vec<&Entry> = self.state.visible(&list);
        let selected = self.state.selected.clone();
        let cards: Vec<AnyElement> = visible
            .into_iter()
            .enumerate()
            .map(|(ix, entry)| {
                let name = entry.name.clone();
                let name_for_select = name.clone();
                let builtin = entry.origin == catalog::Origin::Builtin;
                let merged = entries
                    .iter()
                    .find(|(candidate, _)| candidate.name == entry.name)
                    .map_or_else(Vec::new, |(_, statuses)| statuses.clone());
                let badges = scope_status_badges(cx, &merged);
                let page_toggle = cx.entity();
                let enabled = entry.enabled;
                let toggle = (!builtin).then(|| {
                    let name = name.clone();
                    widgets::entry_toggle(
                        SharedString::from(format!("skill-toggle-{name}")),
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
                            SkillsEvent::Select(Some(name_for_select.clone())),
                            &page.scan_entries(),
                        );
                        cx.notify();
                    }),
                )
                .into_any_element()
            })
            .collect();
        div()
            .id("skill-list")
            .test_support()
            .size_full()
            .overflow_y_scroll() // ast-grep-ignore: forge-ui-no-overflow-scroll-y
            .track_scroll(&self.list_scroll)
            .vertical_scrollbar(&self.list_scroll)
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
                .apply(SkillsEvent::MoveNotePanel { dx, dy }, &page.user_entries());
            page.panel_drag = Some((event.position.x.as_f32(), event.position.y.as_f32()));
            page.panel_moved += dx.abs() + dy.abs();
            cx.notify();
        });
        let on_up = Self::panel_up_listener(cx);
        container
            .on_mouse_move(on_move)
            .on_mouse_up(MouseButton::Left, on_up)
    }

    fn select_draft_file(&mut self, rel: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.state = self.state.clone().apply(
            SkillsEvent::SelectDraftFile(PathBuf::from(rel)),
            &self.scan_entries(),
        );
        self.sync_active_source(window, cx);
        cx.notify();
    }

    #[expect(
        clippy::too_many_lines,
        reason = "编辑态工具条、文件树与内容区是一屏布局，拆分反而割裂布局上下文"
    )]
    fn render_edit(
        &mut self,
        draft: &EditDraft,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let border = theme.border;
        let muted = theme.muted_foreground;
        let mono = theme.mono_font_family.clone();
        let popover = theme.popover;
        let view = self.state.view;
        let nodes = tree_nodes(&draft.files);
        let active = draft.active.display().to_string();
        let source = draft.files.get(&draft.active).map_or("", String::as_str);
        let busy = self.state.busy;
        let save_error = self.state.save_error.clone();
        let name_valid = !draft.is_new || valid_draft_name(&draft.name);
        let name_error =
            (draft.is_new && !name_valid).then(|| "名称只能用小写字母、数字与连字符".to_string());
        let tree_input = Input::new(&self.tree_input).small().w_full();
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
                    .id("skill-edit-name")
                    .small()
                    .w(px(240.))
                    .disabled(!draft.is_new),
            )
            .child(widgets::segmented(
                "skill-edit-seg",
                &EDIT_VIEW_OPTIONS,
                view_index(view).min(1),
                cx.listener(|page, index: &usize, _, cx| {
                    page.state = page
                        .state
                        .clone()
                        .apply(SkillsEvent::SetView(view_of(*index)), &page.user_entries());
                    cx.notify();
                }),
            ))
            .child(
                h_flex()
                    .ml_auto()
                    .gap_2()
                    .child(
                        Button::new("skill-save")
                            .small()
                            .primary()
                            .label("保存")
                            .disabled(busy || !name_valid)
                            .on_click(cx.listener(|page, _, window, cx| {
                                page.save_edit(window, cx);
                            })),
                    )
                    .child(
                        Button::new("skill-cancel")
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
                row.child(widgets::warning_alert("skill-name-error", reason))
            })
            .when_some(save_error.clone(), |row, reason| {
                row.child(widgets::danger_alert(
                    "skill-save-error",
                    format!("保存失败：{reason}"),
                ))
            });
        self.sync_edit_tree(&nodes, active.as_str(), cx);
        let tree = widgets::file_list(cx, &self.edit_tree);
        let content: AnyElement = match view {
            SkillView::MarkdownPreview => widgets::markdown_block(cx, source),
            _ => div()
                .id("skill-edit-source")
                .test_support()
                .size_full()
                .min_h_0()
                .bg(popover)
                .font_family(mono.clone())
                .text_size(px(12.5))
                .child(Textarea::new(&self.source_area).bordered(false).h_full())
                .into_any_element(),
        };
        let tree_panel = v_flex().id("skill-tree").test_support().size_full().child(
            v_flex()
                .overflow_y_scrollbar()
                .px_2()
                .py_1()
                .border_r_1()
                .border_color(border)
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .pb_1()
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(muted)
                                .child("文件"),
                        )
                        .child(
                            Button::new("skill-add-file")
                                .small()
                                .ghost()
                                .label("＋ 文件")
                                .on_click(cx.listener(|page, _, _, cx| {
                                    let open = !page.state.adding_file;
                                    page.state = page.state.clone().apply(
                                        SkillsEvent::ToggleAddFile(open),
                                        &page.scan_entries(),
                                    );
                                    cx.notify();
                                })),
                        ),
                )
                .when(self.state.adding_file, |panel| panel.child(tree_input))
                .child(tree),
        );
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(toolbar)
            .child(error_row)
            .child(
                div().relative().flex_1().min_h_0().child(
                    h_resizable("skill-edit-split")
                        .child(
                            resizable_panel()
                                .size(px(190.))
                                .size_range(px(120.)..px(f32::MAX))
                                .self_stretch()
                                .child(tree_panel),
                        )
                        .child(
                            resizable_panel().self_stretch().child(
                                div()
                                    .id("skill-content")
                                    .test_support()
                                    .size_full()
                                    .min_w_0()
                                    .child(div().overflow_y_scrollbar().child(content)),
                            ),
                        ),
                ),
            )
            .into_any_element()
    }

    #[expect(
        clippy::too_many_lines,
        reason = "详情区按编辑态与只读态分叉渲染，拆分会割裂两条分支的布局骨架"
    )]
    fn render_detail(
        &mut self,
        entries: &[(Entry, Vec<MergedStatus>)],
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
                    "请选择一个技能",
                    None::<&str>,
                    None::<AnyElement>,
                ))
                .into_any_element()
        };
        if let Some(draft) = self.state.edit.clone() {
            let detail = self.render_edit(&draft, window, cx);
            return (
                Self::with_panel_tracking(v_flex().flex_1().min_h_0().min_w_0().child(detail), cx)
                    .into_any_element(),
                None,
            );
        }
        let Some(name) = self.state.selected.clone() else {
            return (empty(), None);
        };
        let Some(entry) = entries
            .iter()
            .find(|(candidate, _)| candidate.name == name)
            .map(|(entry, _)| entry.clone())
        else {
            return (empty(), None);
        };
        let busy = self.state.busy;
        let page = cx.entity().downgrade();
        let page_delete = page.clone();
        let open_delete: std::rc::Rc<widgets::DetailAction> =
            std::rc::Rc::new(move |name: &str, window, cx| {
                let _ = page_delete.upgrade().map(|page| {
                    page.update(cx, |page, cx| {
                        page.open_delete_dialog(name, window, cx);
                    });
                });
            });
        let page_install = page.clone();
        let open_install: std::rc::Rc<widgets::DetailAction> =
            std::rc::Rc::new(move |name: &str, window, cx| {
                let _ = page_install.upgrade().map(|page| {
                    page.update(cx, |page, cx| {
                        page.open_install_dialog(name, window, cx);
                    });
                });
            });
        let page_edit = page.clone();
        let open_edit: std::rc::Rc<widgets::DetailAction> =
            std::rc::Rc::new(move |name: &str, window, cx| {
                let _ = page_edit.upgrade().map(|page| {
                    page.update(cx, |page, cx| {
                        page.begin_existing(name, window, cx);
                    });
                });
            });
        let merged = entries
            .iter()
            .find(|(candidate, _)| candidate.name == entry.name)
            .map_or_else(Vec::new, |(_, statuses)| statuses.clone());
        let badges = scope_status_badges(cx, &merged);
        let head = widgets::detail_head(
            cx,
            "skill",
            &entry.name,
            entry.origin == catalog::Origin::Builtin,
            entry.enabled,
            busy,
            !pending_uninstall_agents(&entry).is_empty(),
            badges,
            Some(open_edit),
            Some(open_delete),
            open_install,
        );
        let files = match self.cached_source_files(&entry) {
            Ok(files) => files,
            Err(error) => return Self::render_source_error(head, &error, cx),
        };
        let nodes = tree_nodes(&files);
        let active = if files.contains_key(&self.state.view_file) {
            self.state.view_file.clone()
        } else {
            PathBuf::from("SKILL.md")
        };
        let view = self.state.view;
        let preview_agent_ix = self.state.preview_agent_ix;
        let project_installed = self
            .project_statuses(&name)
            .and_then(|statuses| statuses.get(preview_agent_ix).copied())
            .is_some_and(|status| catalog::level_installed(&status));
        let (scope, view_root) = view_scope_root(
            self.view_scope,
            self.project_root.as_deref(),
            project_installed,
            &catalog::user_root(),
        );
        let skill_view = catalog::skill_view(
            preview_agent_ix,
            scope,
            &view_root,
            &name,
            files.get(Path::new("SKILL.md")).map_or("", String::as_str),
        );
        let target_dir =
            (view == SkillView::AgentRender).then(|| skill_view.target_dir.display().to_string());
        let toolbar = self.render_toolbar(view, target_dir, cx);
        let page_tree_active = active.display().to_string();
        self.sync_view_tree(&nodes, page_tree_active.as_str(), cx);
        let tree = widgets::file_list(cx, &self.view_tree);
        let source = files.get(&active).map_or("", String::as_str);
        let note_fields = catalog::skill_note_fields(&skill_view);
        let show_panel = note_panel_visible(view, &note_fields);
        let content = match view {
            SkillView::Source => widgets::mono_text_block(cx, source).into_any_element(),
            SkillView::MarkdownPreview => widgets::markdown_block(cx, source),
            SkillView::AgentRender => {
                let (unavailable, files) = skill_agent_render_parts(&skill_view);
                widgets::agent_render_block(cx, unavailable, &files)
            }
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
                                .size(px(190.))
                                .size_range(px(100.)..px(f32::MAX))
                                .self_stretch()
                                .child(
                                    v_flex().id("skill-tree").test_support().size_full().child(
                                        v_flex()
                                            .overflow_y_scrollbar()
                                            .px_2()
                                            .py_1()
                                            .border_r_1()
                                            .border_color(border)
                                            .child(tree),
                                    ),
                                ),
                        )
                        .child(
                            resizable_panel().self_stretch().child(
                                div()
                                    .id("skill-content")
                                    .test_support()
                                    .size_full()
                                    .min_w_0()
                                    .child(div().overflow_y_scrollbar().child(content)),
                            ),
                        ),
                ),
            );
        let plain_entries: Vec<Entry> = entries.iter().map(|(entry, _)| entry.clone()).collect();
        let panel = show_panel.then(|| self.panel_down_listener(&plain_entries, window, cx));
        (
            Self::with_panel_tracking(detail, cx).into_any_element(),
            panel,
        )
    }
}

fn scan_skills_with_sources(
    project_root: Option<&Path>,
) -> (Result<catalog::TwoLevelEntries, String>, SkillSourceCache) {
    let scan = catalog::scan_two_level(CapabilityKind::Skill, project_root);
    let home = catalog::forge_home();
    let mut sources = BTreeMap::new();
    if let Ok(entries) = &scan {
        for entry in entries.user.iter().chain(entries.project.iter().flatten()) {
            if entry.origin == catalog::Origin::Custom && !sources.contains_key(&entry.name) {
                sources.insert(entry.name.clone(), view_source_files(entry, &home));
            }
        }
    }
    (scan, sources)
}

#[must_use]
pub fn valid_draft_name(name: &str) -> bool {
    forge_agents::validate_name(name).is_ok()
}

// User 作用域从不读 project_root（scope_dirs 取 home_root，备份仅 Project 作用域建）；
// 空路径让误用的 Project 读径当场暴露，而不是落到用户根下。
fn no_project_root() -> &'static Path {
    Path::new("")
}

fn write_env<'a>(target: &'a WriteTarget, user_root: &'a Path) -> AssetEnv<'a> {
    AssetEnv {
        scope: target.scope,
        home_root: user_root,
        project_root: match target.scope {
            forge_agents::Scope::Project => target.root.as_path(),
            forge_agents::Scope::User => no_project_root(),
        },
        now_utc: Utc::now(),
    }
}

/// 逐 Agent 写径：单个 Agent 失败不中断其余（toast 逐 Agent 产出）。
fn agents_outcomes(
    agents: &[usize],
    run: impl Fn(Agent, &mut dyn FnMut(bool, &str)) -> Result<(), String>,
) -> Vec<AgentOutcome> {
    agents
        .iter()
        .filter_map(|&ix| AGENTS.get(ix).map(|&agent| (ix, agent)))
        .map(|(ix, agent)| {
            let mut lines = Vec::new();
            {
                let mut emit = |ok: bool, text: &str| lines.push((ok, text.to_string()));
                let result = run(agent, &mut emit);
                AgentOutcome {
                    agent_ix: ix,
                    result,
                    lines,
                }
            }
        })
        .collect()
}

/// 删除对话框的单条落点行：失败行列 Agent 名 + 层级/项目 + 原因（原因行内
/// 换行不出框），琥珀标记独立成 pill；未失败行仍列落点路径。
#[must_use]
fn delete_target_row(
    cx: &App,
    agent: &'static str,
    scope_label: &str,
    path: &Path,
    failed: Option<String>,
    border: gpui_kit::Hsla,
    mono: SharedString,
) -> AnyElement {
    let row = h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .px(px(10.))
        .py(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(border)
        .child(widgets::pill(cx, widgets::PillVariant::Default, agent));
    let Some(reason) = failed else {
        return row
            .child(
                div()
                    .min_w_0()
                    .font_family(mono)
                    .text_size(px(11.5))
                    .text_ellipsis()
                    .child(path.display().to_string()),
            )
            .into_any_element();
    };
    row.items_start()
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(11.5))
                .text_color(cx.theme().muted_foreground)
                .child(scope_label.to_string()),
        )
        .child(widgets::pill(cx, widgets::PillVariant::Amber, "卸载失败"))
        .child(
            div()
                .id(SharedString::from(reason.clone()))
                .test_support()
                .flex_1()
                .min_w_0()
                .text_size(px(11.5))
                .child(reason),
        )
        .into_any_element()
}

fn project_display_name(
    page: &gpui_kit::WeakEntity<SkillsPage>,
    key: Option<&str>,
    cx: &App,
) -> String {
    page.upgrade()
        .and_then(|page| {
            let page = page.read(cx);
            page.project_row(key)
                .map(|row| row.title.clone())
                .or_else(|| page.project_name.clone())
        })
        .unwrap_or_default()
}

fn install_project_root(
    page: &gpui_kit::WeakEntity<SkillsPage>,
    key: Option<&str>,
    cx: &App,
) -> Option<PathBuf> {
    page.upgrade()
        .and_then(|page| {
            let page = page.read(cx);
            page.project_row(key)
                .map(|row| PathBuf::from(&row.path))
                .or_else(|| page.project_root.clone())
        })
        .filter(|root| !root.as_os_str().is_empty())
}

fn perform_write(job: &WriteJob, home: &Path, user_root: &Path) -> WriteOutcome {
    match job {
        WriteJob::InstallBuiltin {
            name,
            agents,
            target,
        } => {
            let env = write_env(target, user_root);
            let outcomes = agents_outcomes(agents, |agent, emit| {
                install_skill(agent, &env, &SkillRef::Builtin { name }, emit)
                    .map(|_| ())
                    .map_err(|error| error.to_string())
            });
            WriteOutcome::Installed {
                name: name.clone(),
                uninstall: false,
                target: target.clone(),
                outcomes,
            }
        }
        WriteJob::InstallCustom {
            name,
            agents,
            target,
        } => {
            let env = write_env(target, user_root);
            let outcomes = agents_outcomes(agents, |agent, emit| {
                capabilities::install_custom_skill(home, agent, &env, name, emit)
                    .map_err(|error| error.to_string())
            });
            WriteOutcome::Installed {
                name: name.clone(),
                uninstall: false,
                target: target.clone(),
                outcomes,
            }
        }
        WriteJob::Uninstall {
            name,
            agents,
            target,
        } => {
            let env = write_env(target, user_root);
            let outcomes = agents_outcomes(agents, |agent, emit| {
                capabilities::uninstall_custom_skill(home, agent, &env, name, emit)
                    .map_err(|error| error.to_string())
            });
            WriteOutcome::Installed {
                name: name.clone(),
                uninstall: true,
                target: target.clone(),
                outcomes,
            }
        }
        WriteJob::Save {
            name,
            files,
            is_new,
        } => perform_save(home, name, files, *is_new),
        WriteJob::SetEnabled { name, enabled } => perform_set_enabled(home, name, *enabled),
    }
}

fn perform_save(
    home: &Path,
    name: &str,
    files: &BTreeMap<PathBuf, Vec<u8>>,
    is_new: bool,
) -> WriteOutcome {
    let outcome = (|| {
        if is_new {
            capabilities::create_skill(home, name)?;
        }
        capabilities::save_skill(home, name, files)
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
    match capabilities::set_enabled(home, CapabilityKind::Skill, name, enabled) {
        Ok(()) => WriteOutcome::Toggled {
            name: name.to_owned(),
            enabled,
        },
        Err(error) => WriteOutcome::ToggleFailed {
            reason: error.to_string(),
        },
    }
}

impl Render for SkillsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let view = self.scan_view();
        let plain: Vec<Entry> = view.iter().map(|(entry, _)| entry.clone()).collect();
        let count = format!("{} 项", self.state.visible(&plain).len());
        let busy = self.state.busy;
        let editing = self.state.edit.is_some();
        let list = self.render_list(&view, cx);
        let (detail, panel) = self.render_detail(&view, window, cx);
        let search = widgets::search_input(&self.search, 170., "skills-search-input");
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
        let header = widgets::page_header(
            cx,
            "技能",
            &count,
            h_flex()
                .gap_2()
                .child(scope_bar)
                .child(search.into_any_element())
                .child(
                    Button::new("skill-import")
                        .small()
                        .label("导入")
                        .disabled(busy || editing)
                        .on_click(cx.listener(|page, _, window, cx| {
                            page.open_import(window, cx);
                        })),
                )
                .child(
                    Button::new("skill-new")
                        .small()
                        .primary()
                        .label("＋ 新建技能")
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
            .children(self.scan_failed_banner(cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        h_resizable("skills-split")
                            .child(
                                resizable_panel()
                                    .size(px(340.))
                                    .flex_none()
                                    .self_stretch()
                                    .child(list),
                            )
                            .child(resizable_panel().self_stretch().child(detail)),
                    )
                    .children(panel),
            )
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

    fn apply(initial: &SkillsState, event: SkillsEvent, list: &[Entry]) -> SkillsState {
        initial.clone().apply(event, list)
    }

    #[test]
    fn view_source_files_custom_entry_reads_canonical_tree() {
        let home = tempfile::tempdir().expect("home tempdir");
        let name = "view-skill";
        let mut files = BTreeMap::new();
        files.insert(
            PathBuf::from("SKILL.md"),
            format!("---\nname: {name}\ndescription: 测试\n---\n\n正文").into_bytes(),
        );
        files.insert(PathBuf::from("refs/notes.md"), "备注".as_bytes().to_vec());
        capabilities::create_skill(home.path(), name).expect("create skill");
        capabilities::save_skill(home.path(), name, &files).expect("save skill");
        let custom = Entry {
            origin: catalog::Origin::Custom,
            ..entry(name, "测试")
        };
        let source_files = view_source_files(&custom, home.path()).expect("read tree");
        let paths: Vec<PathBuf> = source_files.keys().cloned().collect();
        assert_eq!(
            paths,
            vec![PathBuf::from("SKILL.md"), PathBuf::from("refs/notes.md")]
        );
        assert_eq!(
            source_files
                .get(Path::new("refs/notes.md"))
                .map(String::as_str),
            Some("备注")
        );
    }

    #[test]
    fn view_source_files_builtin_entry_returns_embedded_single_file() {
        let home = tempfile::tempdir().expect("home tempdir");
        let (name, source) = SKILLS[0];
        let source_files = view_source_files(&entry(name, "内置"), home.path()).expect("read");
        assert_eq!(source_files.len(), 1);
        assert_eq!(
            source_files.get(Path::new("SKILL.md")).map(String::as_str),
            Some(source)
        );
    }

    #[test]
    fn select_view_file_records_path_and_select_resets_it() {
        let state = apply(
            &SkillsState::initial(&[]),
            SkillsEvent::SelectViewFile(PathBuf::from("refs/notes.md")),
            &[],
        );
        assert_eq!(state.view_file, PathBuf::from("refs/notes.md"));
        let state = apply(&state, SkillsEvent::Select(Some("a".into())), &[]);
        assert_eq!(state.view_file, PathBuf::from("SKILL.md"));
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
        let state = state.apply(SkillsEvent::Query(String::new()), &list);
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
        let state = state.apply(SkillsEvent::ToggleNotePanel, &[]);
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
            active: PathBuf::from("SKILL.md"),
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
    fn save_failed_keeps_draft_and_reason() {
        let state = SkillsState::initial(&[]).apply(SkillsEvent::BeginEdit(draft("my-skill")), &[]);
        let state = state.apply(SkillsEvent::SaveFailed("frontmatter".into()), &[]);
        assert_eq!(
            state.save_error.as_deref(),
            Some("frontmatter"),
            "失败时草稿保留且报错原因在编辑态可见"
        );
        assert!(state.edit.as_ref().is_some_and(|d| d.name == "my-skill"));
    }

    #[test]
    fn new_draft_template_carries_frontmatter() {
        let draft = EditDraft::new_draft("my-skill");
        assert!(draft.is_new);
        assert_eq!(
            draft.files.get(Path::new("SKILL.md")).expect("template"),
            "---\nname: my-skill\ndescription: \n---\n\n"
        );
        assert_eq!(draft.active, PathBuf::from("SKILL.md"));
    }

    #[test]
    fn set_draft_name_rewrites_frontmatter_only_for_new() {
        let state =
            SkillsState::initial(&[]).apply(SkillsEvent::BeginEdit(EditDraft::new_draft("")), &[]);
        let state = state.apply(SkillsEvent::SetDraftName("my-skill".into()), &[]);
        let edit = state.edit.expect("edit state");
        assert_eq!(edit.name, "my-skill");
        assert_eq!(
            edit.files.get(Path::new("SKILL.md")).expect("template"),
            "---\nname: my-skill\ndescription: \n---\n\n"
        );

        let state = SkillsState::initial(&[]).apply(SkillsEvent::BeginEdit(draft("old")), &[]);
        let state = state.apply(SkillsEvent::SetDraftName("new".into()), &[]);
        let edit = state.edit.expect("edit state");
        assert_eq!(edit.name, "old", "既有条目名称不可改");
        assert_eq!(
            edit.files.get(Path::new("SKILL.md")).expect("source"),
            "---\nname: old\n---\n"
        );
    }

    #[test]
    fn set_draft_source_writes_active_file_only() {
        let state = SkillsState::initial(&[]).apply(SkillsEvent::BeginEdit(draft("my-skill")), &[]);
        let state = state.apply(
            SkillsEvent::CommitNewFile(PathBuf::from("refs/notes.md")),
            &[],
        );
        let state = state.apply(SkillsEvent::SetDraftSource("# 新内容".into()), &[]);
        let edit = state.edit.expect("edit state");
        assert_eq!(edit.active, PathBuf::from("refs/notes.md"));
        assert_eq!(
            edit.files.get(Path::new("refs/notes.md")).expect("file"),
            "# 新内容"
        );
    }

    #[test]
    fn commit_new_file_fills_template_by_extension() {
        let state = SkillsState::initial(&[]).apply(SkillsEvent::BeginEdit(draft("my-skill")), &[]);
        let state = state.apply(
            SkillsEvent::CommitNewFile(PathBuf::from("refs/data.json")),
            &[],
        );
        let edit = state.edit.expect("edit state");
        assert_eq!(
            edit.files.get(Path::new("refs/data.json")).expect("json"),
            "{\n}\n"
        );
        assert_eq!(
            file_template(Path::new("refs/notes.md")),
            "# notes\n",
            "md 文件按文件名给标题模板"
        );
    }

    #[test]
    fn validate_rel_path_rejects_escape_and_absolute() {
        assert_eq!(
            validate_rel_path("refs/notes.md"),
            Ok(PathBuf::from("refs/notes.md"))
        );
        assert_eq!(
            validate_rel_path("../escape.md"),
            Err(RelPathError::ParentDir)
        );
        assert_eq!(validate_rel_path("/abs.md"), Err(RelPathError::Absolute));
        assert_eq!(
            validate_rel_path("C:\\abs.md"),
            Err(RelPathError::DriveLetter)
        );
        assert_eq!(validate_rel_path("  "), Err(RelPathError::Empty));
    }

    #[test]
    fn new_path_error_message_classifies_by_error_kind() {
        assert_eq!(
            new_path_error_message(RelPathError::Empty),
            "路径为空",
            "空路径不是越界，不冠「路径越界」"
        );
        assert_eq!(
            new_path_error_message(RelPathError::ParentDir),
            "路径越界：路径不允许 .."
        );
        assert_eq!(
            new_path_error_message(RelPathError::Absolute),
            "路径越界：路径不允许绝对路径"
        );
        assert_eq!(
            new_path_error_message(RelPathError::DriveLetter),
            "路径越界：路径不允许盘符"
        );
    }

    #[test]
    fn toggle_add_file_flips_and_commit_closes() {
        let state = SkillsState::initial(&[]).apply(SkillsEvent::BeginEdit(draft("my-skill")), &[]);
        let state = state.apply(SkillsEvent::ToggleAddFile(true), &[]);
        assert!(state.adding_file);
        let state = state.apply(SkillsEvent::CommitNewFile(PathBuf::from("extra.md")), &[]);
        assert!(!state.adding_file);
    }

    #[test]
    fn select_draft_file_only_switches_to_existing_files() {
        let state = SkillsState::initial(&[]).apply(SkillsEvent::BeginEdit(draft("my-skill")), &[]);
        let state = state.apply(
            SkillsEvent::SelectDraftFile(PathBuf::from("missing.md")),
            &[],
        );
        assert_eq!(
            state.edit.expect("edit").active,
            PathBuf::from("SKILL.md"),
            "不存在的文件不切换"
        );
    }

    #[test]
    fn tree_nodes_expose_dirs_before_files_with_depth() {
        let mut files = BTreeMap::new();
        files.insert(PathBuf::from("SKILL.md"), String::new());
        files.insert(PathBuf::from("refs/notes.md"), String::new());
        let nodes = tree_nodes(&files);
        assert_eq!(nodes.len(), 3, "SKILL.md、refs 目录与 notes.md");
        assert_eq!(nodes[0].name, "SKILL.md");
        assert_eq!(nodes[0].depth, 0);
        assert_eq!(nodes[1].name, "refs");
        assert_eq!(nodes[1].depth, 0);
        assert_eq!(nodes[2].name, "notes.md");
        assert_eq!(nodes[2].depth, 1);
    }

    #[test]
    fn valid_draft_name_enforces_slug_rule() {
        assert!(valid_draft_name("my-skill-2"));
        assert!(!valid_draft_name(""));
        assert!(!valid_draft_name("My-Skill"));
        assert!(!valid_draft_name("有中文"));
    }

    #[test]
    fn toggle_enabled_reports_via_toast_not_report_lines() {
        let state = SkillsState::initial(&[]).apply(
            SkillsEvent::ToggleEnabled {
                name: "my-skill".into(),
                enabled: false,
            },
            &[],
        );
        assert_eq!(state.delete_failures.len(), 0, "结果应走 toast，不落报告行");
        assert_eq!(enabled_message(false), "已禁用");
        assert_eq!(enabled_message(true), "已启用");
    }

    fn install_pick(name: &str, selected: BTreeSet<usize>) -> InstallPick {
        InstallPick {
            name: name.to_string(),
            mode: PickMode::Install,
            selected,
            target: catalog::InstallTargetPick {
                scope: forge_agents::Scope::User,
                project_key: None,
            },
        }
    }

    #[test]
    fn pick_agents_toggles_set_membership() {
        let pick = install_pick("my-skill", BTreeSet::from([0]));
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
    fn confirm_install_closes_pick_dialog_and_sets_busy() {
        let pick = install_pick("my-skill", BTreeSet::from([0]));
        let state = SkillsState {
            install_pick: Some(pick),
            ..SkillsState::initial(&[])
        };
        let state = state.apply(SkillsEvent::ConfirmInstall, &[]);
        assert_eq!(state.install_pick, None);
        assert!(state.busy);
        let state = state.apply(SkillsEvent::SetBusy(false), &[]);
        assert!(!state.busy);
    }

    #[test]
    fn delete_pick_opens_and_confirm_or_cancel_closes() {
        let mut seeded =
            SkillsState::initial(&[]).apply(SkillsEvent::BeginDelete("my-skill".into()), &[]);
        seeded.delete_scan = Some(catalog::DeleteScan::default());
        seeded.delete_failures.push(catalog::UninstallFailure {
            target: catalog::DeleteTarget {
                agent_ix: 0,
                scope: forge_agents::Scope::User,
                project: None,
            },
            reason: "占用中".to_string(),
        });
        assert_eq!(seeded.delete_pick.as_deref(), Some("my-skill"));
        let canceled = seeded.clone().apply(SkillsEvent::CancelDelete, &[]);
        assert_eq!(canceled.delete_pick, None);
        assert_eq!(canceled.delete_scan, None);
        assert_eq!(
            canceled.delete_failures,
            [] as [catalog::UninstallFailure; 0]
        );
        let confirmed = seeded.apply(SkillsEvent::ConfirmDelete, &[]);
        assert_eq!(confirmed.delete_pick, None);
        assert_eq!(confirmed.delete_scan, None);
        assert_eq!(
            confirmed.delete_failures,
            [] as [catalog::UninstallFailure; 0]
        );
        assert!(confirmed.busy);
    }

    #[test]
    fn cancel_install_clears_install_pick() {
        let state = SkillsState {
            install_pick: Some(InstallPick {
                name: "my-skill".into(),
                mode: PickMode::Install,
                selected: BTreeSet::new(),
                target: catalog::InstallTargetPick {
                    scope: forge_agents::Scope::User,
                    project_key: None,
                },
            }),
            ..SkillsState::initial(&[])
        };
        let state = state.apply(SkillsEvent::CancelInstall, &[]);
        assert_eq!(state.install_pick, None);
    }

    #[test]
    fn delete_failed_keeps_dialog_pick_and_lists_failures() {
        let state =
            SkillsState::initial(&[]).apply(SkillsEvent::BeginDelete("my-skill".into()), &[]);
        let failures = vec![catalog::UninstallFailure {
            target: catalog::DeleteTarget {
                agent_ix: 0,
                scope: forge_agents::Scope::User,
                project: None,
            },
            reason: "占用中".to_string(),
        }];
        let state = state.apply(SkillsEvent::DeleteFailed(failures), &[]);
        assert_eq!(
            state.delete_pick.as_deref(),
            Some("my-skill"),
            "存在卸载失败时对话框不关闭（delete_pick 保留）"
        );
        assert_eq!(state.delete_failures.len(), 1);
        assert!(!state.busy);
    }

    fn custom_entry(installed: usize) -> Entry {
        let mut statuses = vec![EntryStatus::Missing; AGENTS.len()];
        for status in statuses.iter_mut().take(installed) {
            *status = EntryStatus::Installed;
        }
        Entry {
            name: "my-skill".to_string(),
            description: String::new(),
            origin: catalog::Origin::Custom,
            enabled: true,
            canonical: Some("0123456789abcdef".to_string()),
            statuses,
        }
    }

    #[test]
    fn merged_entries_align_by_name_and_take_project_level_first() {
        let input = MergeInput::Effective;
        let mut user = custom_entry(0);
        user.statuses = vec![EntryStatus::Installed, EntryStatus::Missing];
        let mut project = custom_entry(0);
        project.statuses = vec![EntryStatus::Missing, EntryStatus::Installed];
        let merged = merged_entries(input, &[user], Some(&[project]));
        assert_eq!(
            merged[0].statuses,
            vec![EntryStatus::Installed, EntryStatus::Installed],
            "生效视图逐 Agent 项目级优先、缺失回落用户级"
        );
    }

    #[test]
    fn merged_statuses_flags_user_badge_only_in_project_level_view() {
        let mut user = custom_entry(0);
        user.statuses = vec![EntryStatus::Installed];
        let mut project = custom_entry(0);
        project.statuses = vec![EntryStatus::Missing];
        let statuses = merged_statuses(&user, Some(&project), MergeInput::ProjectLevel);
        assert_eq!(statuses, vec![MergedStatus::UserBadge]);
        let statuses = merged_statuses(&user, Some(&project), MergeInput::Effective);
        assert_eq!(statuses, vec![MergedStatus::Level(EntryStatus::Installed)]);
        let statuses = merged_statuses(&user, None, MergeInput::ProjectLevel);
        assert_eq!(
            statuses,
            vec![MergedStatus::UserBadge],
            "无项目根等同未装，用户级已装记用户级徽标"
        );
        let mut absent = custom_entry(0);
        absent.statuses = vec![EntryStatus::Missing];
        let statuses = merged_statuses(&absent, None, MergeInput::ProjectLevel);
        assert_eq!(statuses, vec![MergedStatus::Level(EntryStatus::Missing)]);
        let merged = merged_entries(MergeInput::ProjectLevel, &[user], Some(&[project]));
        assert_eq!(
            merged[0].statuses,
            vec![EntryStatus::Installed],
            "「用户级」徽标位按已装计数"
        );
    }

    #[test]
    fn view_scope_root_takes_project_level_when_installed_else_user() {
        let user_root = Path::new("C:/users/u");
        let project_root = Some(Path::new("Z:/proj"));
        assert_eq!(
            view_scope_root(ViewScope::Effective, project_root, true, user_root),
            (forge_agents::Scope::Project, PathBuf::from("Z:/proj"))
        );
        assert_eq!(
            view_scope_root(ViewScope::Effective, project_root, false, user_root),
            (forge_agents::Scope::User, PathBuf::from("C:/users/u"))
        );
        assert_eq!(
            view_scope_root(ViewScope::User, project_root, true, user_root),
            (forge_agents::Scope::User, PathBuf::from("C:/users/u"))
        );
        assert_eq!(
            view_scope_root(ViewScope::Project, project_root, false, user_root),
            (forge_agents::Scope::Project, PathBuf::from("Z:/proj"))
        );
        assert_eq!(
            view_scope_root(ViewScope::Project, None, false, user_root),
            (forge_agents::Scope::User, PathBuf::from("C:/users/u")),
            "无项目时一律用户根"
        );
    }

    #[test]
    fn installed_agents_lists_every_non_missing_index() {
        let entry = custom_entry(2);
        assert_eq!(installed_agents(&entry), vec![0, 1]);
    }

    #[test]
    fn entry_status_mapping_covers_all_kernel_variants() {
        let kernel = [
            EntryStatus::Installed,
            EntryStatus::Missing,
            EntryStatus::Stale,
            EntryStatus::PendingUninstall,
            EntryStatus::Foreign,
            EntryStatus::Unknown,
        ];
        let mapped: Vec<widgets::EntryStatus> =
            kernel.iter().map(|&status| status.into()).collect();
        assert_eq!(
            mapped,
            vec![
                widgets::EntryStatus::Installed,
                widgets::EntryStatus::Missing,
                widgets::EntryStatus::Stale,
                widgets::EntryStatus::PendingUninstall,
                widgets::EntryStatus::Foreign,
                widgets::EntryStatus::Unknown,
            ]
        );
    }

    #[test]
    fn pending_uninstall_agents_only_lists_disabled_installed() {
        let mut entry = custom_entry(2);
        entry.enabled = false;
        entry.statuses = vec![EntryStatus::PendingUninstall, EntryStatus::Missing];
        assert_eq!(pending_uninstall_agents(&entry), vec![0]);
    }

    #[test]
    fn default_install_selection_prefers_missing_stale_unknown() {
        let mut entry = custom_entry(AGENTS.len());
        entry.statuses = vec![
            EntryStatus::Installed,
            EntryStatus::Stale,
            EntryStatus::Unknown,
            EntryStatus::Foreign,
        ];
        let selected = default_install_selection(&entry);
        assert_eq!(selected, BTreeSet::from([1, 2]), "已装与被手改默认不勾");
    }

    #[test]
    fn skill_source_returns_canonical_source_by_name() {
        let (name, source) = SKILLS[0];
        assert_eq!(skill_source(name), Some(source));
        assert_eq!(skill_source("不存在的技能"), None);
    }

    #[test]
    fn with_frontmatter_name_rewrites_only_the_name_line() {
        assert_eq!(
            with_frontmatter_name("---\nname: old\ndescription: 说明\n---\n\n正文", "new"),
            "---\nname: new\ndescription: 说明\n---\n\n正文"
        );
        assert_eq!(
            with_frontmatter_name("# 无 frontmatter", "new"),
            "# 无 frontmatter"
        );
    }

    #[test]
    fn selection_kind_targets_this_page() {
        let event = NavEvent {
            target: NavTarget::Selection(SelectionKind::Skill),
            selection: Some("to-spec".into()),
        };
        assert_eq!(event.target, NavTarget::Selection(SelectionKind::Skill));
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
        "skills_page::tests::detail_head_edit_callback_routes_to_page_edit",
        "skills_page::tests::install_pick_row_callback_routes_to_page_pick",
        "skills_page::tests::entry_toggle_callback_routes_to_page_toggle",
        "skills_page::tests::agent_render_block_maps_page_view_into_render",
        "skills_page::tests::toolbar_target_dir_hint_appears_only_in_agent_render",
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
        make_probe: impl FnOnce(&Entity<SkillsPage>) -> V,
    ) -> (
        gpui_kit::WindowHandle<gpui_kit::component::Root>,
        Entity<SkillsPage>,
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
        page: Entity<SkillsPage>,
        entry: Entry,
    }

    #[gpui_kit::test]
    fn detail_head_edit_callback_routes_to_page_edit(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let home = catalog::forge_home();
        let name = "route-skill";
        let mut files = BTreeMap::new();
        files.insert(
            PathBuf::from("SKILL.md"),
            format!("---\nname: {name}\ndescription: 路由\n---\n\n正文").into_bytes(),
        );
        capabilities::create_skill(&home, name).expect("create skill");
        capabilities::save_skill(&home, name, &files).expect("save skill");
        let entry = Entry {
            name: name.to_string(),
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
        click_in_window(window, SharedString::from("skill-edit-route-skill"), cx);
        let edit = page
            .read_with(cx, |page, _| page.state.edit.clone())
            .expect("点击编辑按钮应进入编辑态");
        assert!(!edit.is_new);
        assert_eq!(edit.name, name);
        assert_eq!(
            edit.files.get(Path::new("SKILL.md")).map(String::as_str),
            Some(format!("---\nname: {name}\ndescription: 路由\n---\n\n正文").as_str())
        );
    }

    fn page_edit_action(
        page: &gpui_kit::WeakEntity<SkillsPage>,
    ) -> std::rc::Rc<widgets::DetailAction> {
        let page = page.clone();
        std::rc::Rc::new(move |name: &str, window, cx| {
            let _ = page.upgrade().map(|page| {
                page.update(cx, |page, cx| {
                    page.begin_existing(name, window, cx);
                });
            });
        })
    }

    fn page_install_action(
        page: &gpui_kit::WeakEntity<SkillsPage>,
    ) -> std::rc::Rc<widgets::DetailAction> {
        let page = page.clone();
        std::rc::Rc::new(move |name: &str, window, cx| {
            let _ = page.upgrade().map(|page| {
                page.update(cx, |page, cx| {
                    page.open_install_dialog(name, window, cx);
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
                "skill",
                &self.entry.name,
                self.entry.origin == catalog::Origin::Builtin,
                self.entry.enabled,
                false,
                false,
                badges,
                Some(on_edit),
                None,
                on_install,
            )
        }
    }

    struct PickProbe {
        page: Entity<SkillsPage>,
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
                    "skill",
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
            page.state.install_pick = Some(install_pick("probe", BTreeSet::new()));
        });
        click_in_window(window, "skill-install-row-0", cx);
        let selected = page.read_with(cx, |page, _| {
            page.state
                .install_pick
                .as_ref()
                .expect("pick")
                .selected
                .clone()
        });
        assert_eq!(selected, BTreeSet::from([0]));
        click_in_window(window, "skill-install-row-1", cx);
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
        page: Entity<SkillsPage>,
        name: String,
    }

    impl Render for ToggleProbe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let page = self.page.clone();
            let name = self.name.clone();
            widgets::entry_toggle(
                SharedString::from(format!("skill-toggle-{name}")),
                true,
                move |checked: &bool, window, cx: &mut App| {
                    page.update(cx, |_, cx| {
                        SkillsPage::toggle_enabled(&name, *checked, window, cx);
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
        let name = "toggle-skill";
        capabilities::create_skill(&home, name).expect("create skill");
        let mut files = BTreeMap::new();
        files.insert(
            PathBuf::from("SKILL.md"),
            format!("---\nname: {name}\ndescription: 开关\n---\n\n正文").into_bytes(),
        );
        capabilities::save_skill(&home, name, &files).expect("save skill");
        let (window, _page) = open_page_window(cx, &PageSeed::default(), |page| ToggleProbe {
            page: page.clone(),
            name: name.to_string(),
        });
        click_in_window(
            window,
            SharedString::from(format!("skill-toggle-{name}")),
            cx,
        );
        cx.run_until_parked();
        let entries = catalog::skills();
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
        view: forge_agents::SkillView,
    }

    impl Render for RenderProbe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let (unavailable, files) = skill_agent_render_parts(&self.view);
            div().child(widgets::agent_render_block(cx, unavailable, &files))
        }
    }

    #[gpui_kit::test]
    fn agent_render_block_maps_page_view_into_render(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let _home = temp_forge_home();
        let ready = forge_agents::SkillView {
            target_dir: PathBuf::from("t"),
            files: vec![forge_agents::SkillFileView {
                rel_path: "SKILL.md".into(),
                text: "渲染正文".into(),
                condition: None,
            }],
            status: ViewStatus::Ready,
        };
        let (unavailable, files) = skill_agent_render_parts(&ready);
        assert_eq!(unavailable, None);
        assert_eq!(
            files,
            vec![("SKILL.md".to_string(), "渲染正文".to_string())]
        );
        let broken = forge_agents::SkillView {
            target_dir: PathBuf::from("t"),
            files: Vec::new(),
            status: ViewStatus::Unavailable("正本缺失".into()),
        };
        let (unavailable, _) = skill_agent_render_parts(&broken);
        assert_eq!(unavailable.as_deref(), Some("正本缺失"));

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
        page: Entity<SkillsPage>,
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
    fn toolbar_target_dir_hint_appears_only_in_agent_render(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let home = catalog::forge_home();
        let name = "hint-skill";
        let mut files = BTreeMap::new();
        files.insert(
            PathBuf::from("SKILL.md"),
            format!("---\nname: {name}\ndescription: 提示\n---\n\n正文").into_bytes(),
        );
        capabilities::create_skill(&home, name).expect("create skill");
        capabilities::save_skill(&home, name, &files).expect("save skill");
        let (window, page) = open_page_window(
            cx,
            &PageSeed {
                selection: Some(name.to_string()),
                ..PageSeed::default()
            },
            |page| FullPageProbe { page: page.clone() },
        );
        cx.run_until_parked();
        assert!(
            !toolbar_contains(window, "skill-toolbar-dir", cx),
            "非 Agent 渲染视图不得出现目标目录提示"
        );
        page.update(cx, |page, _| {
            page.state = page.state.clone().apply(
                SkillsEvent::SetView(SkillView::AgentRender),
                &page.scan_entries(),
            );
        });
        assert!(
            toolbar_contains(window, "skill-toolbar-dir", cx),
            "Agent 渲染视图应出现目标目录提示"
        );
    }
}
