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
    MouseUpEvent, ParentElement as _, Render, SharedString, Styled, Subscription,
    TestSupportExt as _, Window, div, px,
};

use crate::catalog::{self, Entry};
use crate::common::widgets::{self, ReportLine, TreeState};
use crate::pages::{NavEvent, PageSeed};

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
    pub reports: Vec<ReportLine>,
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
    if trimmed.contains(':') {
        return Err(RelPathError::DriveLetter);
    }
    if path.has_root() {
        return Err(RelPathError::Absolute);
    }
    if path
        .components()
        .any(|component| component == std::path::Component::ParentDir)
    {
        return Err(RelPathError::ParentDir);
    }
    Ok(path)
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
        files: BTreeMap<PathBuf, Vec<u8>>,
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
    ConfirmInstall,
    BeginDelete(String),
    CancelDelete,
    ConfirmDelete,
    SetBusy(bool),
    AppendReports(Vec<ReportLine>),
    DismissReports,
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
            reports: Vec::new(),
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
            SkillsEvent::ConfirmInstall => {
                state.install_pick = None;
                state.busy = true;
            }
            SkillsEvent::BeginDelete(name) => state.delete_pick = Some(name),
            SkillsEvent::CancelDelete => state.delete_pick = None,
            SkillsEvent::ConfirmDelete => {
                state.delete_pick = None;
                state.busy = true;
            }
            SkillsEvent::SetBusy(busy) => state.busy = busy,
            SkillsEvent::AppendReports(lines) => state.reports.extend(lines),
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
    _search_events: Subscription,
    _name_events: Subscription,
    _tree_events: Subscription,
    _source_events: Subscription,
    _edit_tree_events: Subscription,
    _view_tree_events: Subscription,
}

impl std::fmt::Debug for SkillsPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkillsPage")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<NavEvent> for SkillsPage {}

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
    let entries = catalog::skills();
    let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索技能…"));
    let name_input =
        cx.new(|cx| InputState::new(window, cx).placeholder("技能标识（小写字母、数字、连字符）"));
    let tree_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入文件名，回车创建"));
    let source_area = cx.new(|cx| TextareaState::new(window, cx).rows(18));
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
        let name_events = cx.subscribe(
            &name_input,
            |page, _, event: &InputEvent, cx: &mut Context<SkillsPage>| {
                if matches!(event, InputEvent::Change) {
                    let name = page.name_input.read(cx).value().to_string();
                    page.state = page
                        .state
                        .clone()
                        .apply(SkillsEvent::SetDraftName(name), &catalog::skills());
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
                        .apply(SkillsEvent::SetDraftSource(source), &catalog::skills());
                    cx.notify();
                }
            },
        );
        let edit_tree = cx.new(|cx| TreeState::new(cx));
        let view_tree = cx.new(|cx| TreeState::new(cx));
        let edit_tree_events = cx.observe(&edit_tree, |page, tree, cx| {
            page.follow_tree_file(&tree, false, cx);
        });
        let view_tree_events = cx.observe(&view_tree, |page, tree, cx| {
            page.follow_tree_file(&tree, true, cx);
        });
        SkillsPage {
            state,
            search,
            name_input,
            tree_input,
            source_area,
            agent_select,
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

#[must_use]
pub fn enabled_message(enabled: bool) -> &'static str {
    if enabled { "已启用" } else { "已禁用" }
}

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
            widgets::agent_select(cx, &self.agent_select, "skills-agent-select").into_any_element()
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
                    .apply(SkillsEvent::SetView(view_of(*index)), &catalog::skills());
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

    #[must_use]
    pub fn note_panel_visible(&self) -> bool {
        note_panel_visible(self.state.view, &self.note_fields(&catalog::skills()))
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
            .apply(SkillsEvent::BeginEdit(draft), &catalog::skills());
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
            .apply(SkillsEvent::CancelEdit, &catalog::skills());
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
        match validate_rel_path(raw) {
            Ok(path) => {
                self.state = self
                    .state
                    .clone()
                    .apply(SkillsEvent::CommitNewFile(path.clone()), &catalog::skills());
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

    #[expect(
        clippy::too_many_lines,
        reason = "删除确认对话框的落点行、文案与确认动作一体成形，拆分会散落上下文"
    )]
    fn open_delete_dialog(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.busy {
            return;
        }
        let Some(entry) = catalog::skills()
            .iter()
            .find(|entry| entry.name == name)
            .cloned()
        else {
            return;
        };
        self.state = self.state.clone().apply(
            SkillsEvent::BeginDelete(name.to_string()),
            &catalog::skills(),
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
        let on_confirm = {
            let page = page.clone();
            let name = std::rc::Rc::new(name.clone());
            let installed = std::rc::Rc::new(installed.clone());
            move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut App| {
                let _ = page.update(cx, |page, cx| {
                    page.confirm_delete((*name).clone(), (*installed).clone(), cx);
                });
            }
        };
        window.open_dialog(cx, move |dialog, _, cx: &mut App| {
            let rows: Vec<AnyElement> = installed
                .iter()
                .map(|&ix| {
                    let definition = AGENTS[ix].definition();
                    let path = definition
                        .install
                        .layout(forge_agents::Scope::User)
                        .skill_dir
                        .resolve(&scope)
                        .join(&entry_name);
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
                        .child(
                            div()
                                .text_size(px(12.))
                                .child("将删除正本（技能为整目录树）。"),
                        )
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
                    "skill-delete-cancel",
                    "skill-delete-confirm",
                    label.clone(),
                    Button::danger,
                    on_confirm.clone(),
                ))
                .on_ok({
                    let page = page.clone();
                    let name = std::rc::Rc::new(name.clone());
                    let installed = std::rc::Rc::new(installed.clone());
                    move |_, _, cx| {
                        let _ = page.update(cx, |page, cx| page.confirm_delete((*name).clone(), (*installed).clone(), cx));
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
        let Some(entry) = catalog::skills()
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
                "skill-install-uninstall"
            } else {
                "skill-install-confirm"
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
                    "skill-install-disabled",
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
                    "skill",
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
                    "skill-install-cancel",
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
            .apply(SkillsEvent::PickAgents(vec![ix]), &catalog::skills());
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
            page: widgets::ImportPage::Skills,
            id_prefix: "skill-import",
            title: "导入技能",
            hint: "技能取子目录名 / 压缩包顶层目录名",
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
            .apply(SkillsEvent::SetBusy(true), &catalog::skills());
        if let Some(dialog) = &self.import_dialog {
            dialog.update(cx, |dialog, cx| dialog.set_busy(true, cx));
        }
        cx.notify();
        let dialog = self.import_dialog.clone();
        cx.spawn(async move |page, cx| {
            let outcome = cx
                .background_spawn(async move {
                    catalog::import::run_blocking(CapabilityKind::Skill, &spec)
                })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                page.state = page
                    .state
                    .clone()
                    .apply(SkillsEvent::SetBusy(false), &catalog::skills());
                let Some(dialog) = dialog else {
                    return;
                };
                let attempted = dialog.read(cx).preview_name();
                match outcome {
                    Ok(imported) => {
                        window.close_dialog(cx);
                        page.import_dialog = None;
                        window.push_notification(
                            Notification::success(format!("已导入技能 {}", imported.name)),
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
            WriteJob::Delete { .. } => SkillsEvent::ConfirmDelete,
            _ => SkillsEvent::ConfirmInstall,
        };
        self.state = self.state.clone().apply(event, &catalog::skills());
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
                let mut events: Vec<SkillsEvent> = Vec::new();
                let mut toast = None;
                match outcome {
                    WriteOutcome::Installed(reports) => {
                        events.push(SkillsEvent::SetBusy(false));
                        events.push(SkillsEvent::AppendReports(reports));
                    }
                    WriteOutcome::Saved { .. } => {
                        events.push(SkillsEvent::Save);
                        toast = Some(Notification::success(saved_message()));
                    }
                    WriteOutcome::SaveFailed { reason, .. } => {
                        events.push(SkillsEvent::SaveFailed(reason.clone()));
                        toast = Some(Notification::error(format!("保存技能失败：{reason}")));
                    }
                    WriteOutcome::Toggled { name, enabled } => {
                        toast = Some(Notification::success(enabled_message(enabled)));
                        events.push(SkillsEvent::ToggleEnabled { name, enabled });
                    }
                    WriteOutcome::ToggleFailed { reason } => {
                        toast = Some(Notification::error(reason));
                    }
                }
                for event in events {
                    page.state = page.state.clone().apply(event, &catalog::skills());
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
        let canonical = view_source_files(entry, &catalog::forge_home())
            .ok()
            .and_then(|files| files.get(Path::new("SKILL.md")).cloned())
            .unwrap_or_default();
        let view = catalog::skill_view(
            self.state.preview_agent_ix,
            &catalog::user_root(),
            name,
            &canonical,
        );
        catalog::skill_note_fields(&view)
    }

    fn select_view_file(&mut self, rel: &str, cx: &mut Context<Self>) {
        self.state = self.state.clone().apply(
            SkillsEvent::SelectViewFile(PathBuf::from(rel)),
            &catalog::skills(),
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
            self.select_draft_file(&id, cx);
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
                    .apply(SkillsEvent::ToggleNotePanel, &catalog::skills());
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
                    widgets::install_badges(cx, &skill_badges(root, &name)).into_any_element()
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
                            &catalog::skills(),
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

    fn render_report(&self, cx: &App) -> Option<AnyElement> {
        widgets::render_report(cx, "skill-report", &self.state.reports)
    }

    fn select_draft_file(&mut self, rel: &str, cx: &mut Context<Self>) {
        self.state = self.state.clone().apply(
            SkillsEvent::SelectDraftFile(PathBuf::from(rel)),
            &catalog::skills(),
        );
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
                    .w(px(240.)),
            )
            .child(widgets::segmented(
                "skill-edit-seg",
                &EDIT_VIEW_OPTIONS,
                view_index(view).min(1),
                cx.listener(|page, index: &usize, _, cx| {
                    page.state = page
                        .state
                        .clone()
                        .apply(SkillsEvent::SetView(view_of(*index)), &catalog::skills());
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
                                        &catalog::skills(),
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
                    "请选择一个技能",
                    None::<&str>,
                    None::<AnyElement>,
                ))
                .into_any_element()
        };
        if let Some(draft) = self.state.edit.clone() {
            let report = self.render_report(cx);
            let detail = self.render_edit(&draft, window, cx);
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
        let busy = self.state.busy;
        let page = cx.entity().downgrade();
        let page_delete = page.clone();
        let open_delete: std::rc::Rc<widgets::DetailAction> =
            std::rc::Rc::new(move |entry: &Entry, window, cx| {
                let _ = page_delete.upgrade().map(|page| {
                    page.update(cx, |page, cx| {
                        page.open_delete_dialog(&entry.name, window, cx);
                    });
                });
            });
        let page_install = page.clone();
        let open_install: std::rc::Rc<widgets::DetailAction> =
            std::rc::Rc::new(move |entry: &Entry, window, cx| {
                let _ = page_install.upgrade().map(|page| {
                    page.update(cx, |page, cx| {
                        page.open_install_dialog(&entry.name, window, cx);
                    });
                });
            });
        let page_edit = page.clone();
        let open_edit: std::rc::Rc<widgets::DetailAction> =
            std::rc::Rc::new(move |entry: &Entry, window, cx| {
                let _ = page_edit.upgrade().map(|page| {
                    page.update(cx, |page, cx| {
                        page.begin_existing(&entry.name, window, cx);
                    });
                });
            });
        let builtin = entry.origin == catalog::Origin::Builtin;
        let statuses: Vec<widgets::EntryStatus> =
            entry.statuses.iter().map(|&status| status.into()).collect();
        let badges =
            widgets::detail_badges(cx, builtin, || skill_badges(root, &entry.name), &statuses);
        let head = widgets::detail_head(
            cx,
            "skill",
            &entry,
            busy,
            !pending_uninstall_agents(&entry).is_empty(),
            badges,
            Some(open_edit),
            Some(open_delete),
            open_install,
        );
        let files = match view_source_files(&entry, &catalog::forge_home()) {
            Ok(files) => files,
            Err(error) => {
                let mut files = BTreeMap::new();
                files.insert(
                    PathBuf::from("SKILL.md"),
                    format!("读取技能正本失败：{error}"),
                );
                files
            }
        };
        let nodes = tree_nodes(&files);
        let active = if files.contains_key(&self.state.view_file) {
            self.state.view_file.clone()
        } else {
            PathBuf::from("SKILL.md")
        };
        let view = self.state.view;
        let preview_agent_ix = self.state.preview_agent_ix;
        let skill_view = catalog::skill_view(
            preview_agent_ix,
            root,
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
        let report = self.render_report(cx);
        let detail = if let Some(report) = report {
            detail.child(report)
        } else {
            detail
        };
        let panel = show_panel.then(|| self.panel_down_listener(entries, window, cx));
        (
            Self::with_panel_tracking(detail, cx).into_any_element(),
            panel,
        )
    }
}

#[must_use]
pub fn valid_draft_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

// User 作用域从不读 project_root（scope_dirs 取 home_root，备份仅 Project 作用域建）；
// 空路径让误用的 Project 读径当场暴露，而不是落到用户根下。
fn no_project_root() -> &'static Path {
    Path::new("")
}

fn perform_write(job: &WriteJob, home: &Path, scope: &Path) -> WriteOutcome {
    let env = AssetEnv {
        scope: forge_agents::Scope::User,
        home_root: scope,
        project_root: no_project_root(),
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
    let agents_of = |indices: &[usize]| -> Vec<Agent> {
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
                    install_skill(agent, &env, &SkillRef::Builtin { name }, &mut emit)
                {
                    record(&mut lines, display, false, error.to_string());
                } else {
                    record(&mut lines, display, true, format!("已安装技能 {name}"));
                }
            }
        }
        WriteJob::InstallCustom { name, agents } => {
            for agent in agents_of(agents) {
                let display = agent.definition().identity.display_name;
                match capabilities::install_custom_skill(home, agent, &env, name, &mut emit) {
                    Ok(()) => {
                        record(&mut lines, display, true, format!("已安装技能 {name}"));
                    }
                    Err(error) => record(&mut lines, display, false, error.to_string()),
                }
            }
        }
        WriteJob::Uninstall { name, agents } => {
            for agent in agents_of(agents) {
                let display = agent.definition().identity.display_name;
                match capabilities::uninstall_custom_skill(home, agent, &env, name, &mut emit) {
                    Ok(()) => record(&mut lines, display, true, format!("已卸载技能 {name}")),
                    Err(error) => record(&mut lines, display, false, error.to_string()),
                }
            }
        }
        WriteJob::Delete { name, agents } => {
            let mut failed = false;
            for agent in agents_of(agents) {
                let display = agent.definition().identity.display_name;
                match capabilities::uninstall_custom_skill(home, agent, &env, name, &mut emit) {
                    Ok(()) => record(&mut lines, display, true, format!("已卸载技能 {name}")),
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
                match capabilities::delete(home, CapabilityKind::Skill, name) {
                    Ok(()) => lines.push(ReportLine {
                        ok: true,
                        text: format!("已删除技能 {name}"),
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
            files,
            is_new,
        } => return perform_save(home, name, files, *is_new),
        WriteJob::SetEnabled { name, enabled } => return perform_set_enabled(home, name, *enabled),
    }
    WriteOutcome::Installed(lines)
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
        let entries = catalog::skills();
        let count = format!("{} 项", self.state.visible(&entries).len());
        let root = catalog::user_root();
        let busy = self.state.busy;
        let editing = self.state.edit.is_some();
        let list = self.render_list(&entries, &root, cx);
        let (detail, panel) = self.render_detail(&entries, &root, window, cx);
        let search = widgets::search_input(&self.search, 170.);
        let header = widgets::page_header(
            cx,
            "技能",
            &count,
            h_flex()
                .gap_2()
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
        assert_eq!(state.reports.len(), 0, "结果应走 toast，不落报告行");
        assert_eq!(enabled_message(false), "已禁用");
        assert_eq!(enabled_message(true), "已启用");
    }

    #[test]
    fn pick_agents_toggles_set_membership() {
        let pick = InstallPick {
            name: "my-skill".into(),
            mode: PickMode::Install,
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
    fn confirm_install_closes_pick_dialog_and_sets_busy() {
        let pick = InstallPick {
            name: "my-skill".into(),
            mode: PickMode::Install,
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
        assert!(state.busy);
        let state = state.apply(SkillsEvent::SetBusy(false), &[]);
        assert!(!state.busy);
        let state = state.apply(SkillsEvent::DismissReports, &[]);
        assert_eq!(state.reports, Vec::new());
    }

    #[test]
    fn delete_pick_opens_and_confirm_or_cancel_closes() {
        let state =
            SkillsState::initial(&[]).apply(SkillsEvent::BeginDelete("my-skill".into()), &[]);
        assert_eq!(state.delete_pick.as_deref(), Some("my-skill"));
        let state = state.apply(SkillsEvent::CancelDelete, &[]);
        assert_eq!(state.delete_pick, None);
        let state =
            SkillsState::initial(&[]).apply(SkillsEvent::BeginDelete("my-skill".into()), &[]);
        let state = state.apply(SkillsEvent::ConfirmDelete, &[]);
        assert_eq!(state.delete_pick, None);
        assert!(state.busy);
    }

    #[test]
    fn append_reports_extends_lines() {
        let state = SkillsState::initial(&[]).apply(
            SkillsEvent::AppendReports(vec![ReportLine {
                ok: true,
                text: "已安装技能 a".into(),
            }]),
            &[],
        );
        assert_eq!(state.reports.len(), 1);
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
        std::rc::Rc::new(move |entry: &Entry, window, cx| {
            let _ = page.upgrade().map(|page| {
                page.update(cx, |page, cx| {
                    page.begin_existing(&entry.name, window, cx);
                });
            });
        })
    }

    fn page_install_action(
        page: &gpui_kit::WeakEntity<SkillsPage>,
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
                "skill",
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
            page.state.install_pick = Some(InstallPick {
                name: "probe".into(),
                mode: PickMode::Install,
                selected: BTreeSet::new(),
            });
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
        assert!(
            !toolbar_contains(window, "skill-toolbar-dir", cx),
            "非 Agent 渲染视图不得出现目标目录提示"
        );
        page.update(cx, |page, _| {
            page.state = page.state.clone().apply(
                SkillsEvent::SetView(SkillView::AgentRender),
                &catalog::skills(),
            );
        });
        assert!(
            toolbar_contains(window, "skill-toolbar-dir", cx),
            "Agent 渲染视图应出现目标目录提示"
        );
    }
}
