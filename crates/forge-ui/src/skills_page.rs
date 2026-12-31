use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use forge_agents::capabilities::{self, CapabilityKind, EntryStatus};
use forge_agents::{AGENTS, SKILLS, ViewStatus};
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::SelectEvent;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable as _,
    FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollHandle,
    SharedString, Styled, Subscription, TestSupportExt as _, Window, div, px,
};

use crate::capability_ops::{self, CapabilityEnv, WriteJob, WriteOutcome};
use crate::catalog::{self, Entry};
use crate::common::widgets::{self, CapabilityListKey, TreeState};
use crate::pages::{BuiltinSkillSeed, NavEvent, PageSeed};
use crate::shell::{EscapeExit, EscapeExitGuard, EscapeExits, EscapeLayer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillView {
    Source,
    MarkdownPreview,
    AgentRender,
}

pub const VIEW_OPTIONS: [&str; 3] = ["源文", "Markdown 预览", "Agent 渲染"];
pub const EDIT_VIEW_OPTIONS: [&str; 2] = ["源文", "Markdown 预览"];

type AgentSelectState = widgets::AgentPickerState;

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

#[derive(Clone, Debug, PartialEq)]
pub struct SkillsState {
    pub selected: Option<String>,
    pub query: String,
    pub view: SkillView,
    pub view_file: PathBuf,
    pub preview_agent_ix: usize,
    pub edit: Option<EditDraft>,
    pub edit_baseline: Option<EditDraft>,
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
        files.insert(PathBuf::from("SKILL.md"), catalog::draft_template(name));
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

fn editing_entry_matches(edit: Option<&EditDraft>, name: &str) -> bool {
    edit.is_some_and(|editing| editing.name == *name)
}

#[derive(Clone, Debug, PartialEq)]
pub enum SkillsEvent {
    Select(Option<String>),
    SelectViewFile(PathBuf),
    Query(String),
    SetView(SkillView),
    SetPreviewAgent(usize),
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
            edit: None,
            edit_baseline: None,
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
            SkillsEvent::BeginEdit(draft) => {
                state.edit_baseline = Some(draft.clone());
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
                state.edit_baseline = None;
                state.save_error = None;
            }
            SkillsEvent::SaveFailed(reason) => state.save_error = Some(reason),
            SkillsEvent::CancelEdit => {
                state.edit = None;
                state.edit_baseline = None;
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
                        .or_insert_with(|| catalog::draft_template(&name));
                    *source = catalog::with_frontmatter_name(source, &name);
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

    #[must_use]
    pub fn has_unsaved_changes(&self) -> bool {
        matches!(
            (&self.edit, &self.edit_baseline),
            (Some(cur), Some(base)) if cur.name != base.name || cur.files != base.files
        )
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

type SkillSourceCache = capability_ops::SkillSourceCache;
type ReadonlySource = Option<Result<String, String>>;

fn read_readonly_source(path: &Path) -> Result<String, String> {
    let root = path
        .parent()
        .ok_or_else(|| format!("读取技能正本失败：{}", path.display()))?;
    let rel_path = path
        .file_name()
        .ok_or_else(|| format!("读取技能正本失败：{}", path.display()))?
        .to_string_lossy()
        .into_owned();
    crate::studio_read::read_doc_file(root, &rel_path)
        .map(|(_, _, source, _, _)| source)
        .map_err(|failure| {
            let reason = match failure {
                crate::common::dialogs::DocReadFailure::NotFound => "文件不存在",
                crate::common::dialogs::DocReadFailure::UnsupportedEncoding => "编码不支持",
                crate::common::dialogs::DocReadFailure::ReadDenied => "读取被拒",
            };
            format!("读取技能正本失败：{}：{reason}", path.display())
        })
}

pub struct SkillsPage {
    state: SkillsState,
    readonly_skill: Option<BuiltinSkillSeed>,
    readonly_source: ReadonlySource,
    search: Entity<InputState>,
    name_input: Entity<InputState>,
    tree_input: Entity<InputState>,
    source_area: Entity<TextareaState>,
    agent_select: Entity<AgentSelectState>,
    edit_tree: Entity<TreeState>,
    view_tree: Entity<TreeState>,
    edit_tree_sync: Option<(Vec<String>, String)>,
    view_tree_sync: Option<(Vec<String>, String)>,
    import_dialog: Option<Entity<widgets::ImportDialogState>>,
    projects: Vec<crate::project_list::ProjectRow>,
    project_root: Option<PathBuf>,
    /// 两级扫描快照（装配期后台 Task 算好，render 与事件只读内存）。
    scan: catalog::TwoLevelSnapshot,
    source_cache: SkillSourceCache,
    /// 种子选中项：快照就绪后再应用到状态（后台装配时条目尚未在场）。
    pending_selection: Option<String>,
    /// 装配种子是否已应用（首个快照重建状态；此后写径回流不重置用户状态）。
    scan_seeded: bool,
    list_scroll: ScrollHandle,
    list_focus: FocusHandle,
    pending_scroll_to: Option<String>,
    _search_events: Subscription,
    _name_events: Subscription,
    _tree_events: Subscription,
    _source_events: Subscription,
    _edit_tree_events: Subscription,
    _view_tree_events: Subscription,
    _escape_edit_exit: EscapeExitGuard,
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
    let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索技能…"));
    let name_input =
        cx.new(|cx| InputState::new(window, cx).placeholder("技能标识（小写字母、数字、连字符）"));
    let tree_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入文件名，回车创建"));
    let source_area = cx.new(|cx| TextareaState::new(window, cx).rows(18));
    let mut state = SkillsState::initial(&[]);
    if let Some(ix) = seed.selected_agent.as_deref().and_then(|name| {
        catalog::agent_display_names()
            .iter()
            .position(|a| *a == name)
    }) {
        state.preview_agent_ix = ix;
    }
    cx.new(|cx| {
        let projects = seed.projects.clone();
        let agent_select = widgets::build_agent_picker_state(
            catalog::agent_picker_options(),
            seed.selected_agent.as_deref(),
            window,
            cx,
        );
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
        let list_focus = cx.focus_handle();
        let edit_tree = cx.new(|cx| TreeState::new(cx));
        let view_tree = cx.new(|cx| TreeState::new(cx));
        let edit_tree_events = cx.observe_in(&edit_tree, window, |page, tree, window, cx| {
            page.follow_tree_file(&tree, false, window, cx);
        });
        let view_tree_events = cx.observe_in(&view_tree, window, |page, tree, window, cx| {
            page.follow_tree_file(&tree, true, window, cx);
        });
        let escape_edit_exit = escape_edit_exit(cx);
        let mut page = SkillsPage {
            state,
            readonly_skill: seed.readonly_skill.clone(),
            readonly_source: None,
            search,
            name_input,
            tree_input,
            source_area,
            agent_select,
            projects,
            project_root: seed.project_root.clone(),
            scan: catalog::TwoLevelSnapshot::Loading,
            source_cache: BTreeMap::new(),
            pending_selection: seed.selection.clone(),
            scan_seeded: false,
            list_scroll: ScrollHandle::default(),
            list_focus,
            pending_scroll_to: None,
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
            _escape_edit_exit: escape_edit_exit,
        };
        page.reload_scan(cx);
        page.load_readonly_source(cx);
        page
    })
}

pub fn header_actions(page: &Entity<SkillsPage>, cx: &App) -> AnyElement {
    if page.read(cx).readonly_skill.is_some() {
        return div().into_any_element();
    }
    let can_start = page.read(cx).can_start_action();
    let page_import = page.downgrade();
    let page_new = page.downgrade();
    widgets::capability_header_actions(
        widgets::CapabilityHeaderActionsSpec {
            import_id: "skill-import",
            new_id: "skill-new",
            new_label: "＋ 新建技能",
            busy: !can_start,
            editing: false,
        },
        move |_, window, cx| {
            let _ = page_import.upgrade().map(|page| {
                page.update(cx, |page, cx| page.open_import(window, cx));
            });
        },
        move |_, window, cx| {
            let _ = page_new.upgrade().map(|page| {
                page.update(cx, |page, cx| page.begin_new(window, cx));
            });
        },
    )
}

fn escape_edit_exit(cx: &mut Context<SkillsPage>) -> EscapeExitGuard {
    let page = cx.weak_entity();
    let probe = page.clone();
    let dirty = page.clone();
    EscapeExits::register(
        EscapeLayer::Edit,
        cx,
        EscapeExit::new(
            move |cx| {
                probe
                    .upgrade()
                    .is_some_and(|page| page.read(cx).is_editing())
            },
            move |_, cx| {
                if let Some(page) = page.upgrade() {
                    page.update(cx, |page, cx| {
                        if page.is_editing() {
                            page.cancel_edit(cx);
                        }
                    });
                }
            },
        )
        .with_dirty(move |cx| {
            dirty
                .upgrade()
                .is_some_and(|page| page.read(cx).has_unsaved_changes())
        }),
    )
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
    #[must_use]
    pub fn readonly_skill(&self) -> Option<&BuiltinSkillSeed> {
        self.readonly_skill.as_ref()
    }

    fn selected_entry(&self) -> Option<&str> {
        if self.readonly_skill.is_some() {
            return None;
        }
        self.state.selected.as_deref()
    }

    #[must_use]
    pub fn readonly_body_source(&self) -> Option<&str> {
        self.readonly_source
            .as_ref()
            .and_then(|source| source.as_ref().ok().map(String::as_str))
    }

    fn load_readonly_source(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.readonly_skill.as_ref().map(|seed| seed.path.clone()) else {
            return;
        };
        cx.spawn(async move |page, cx| {
            let read_path = path.clone();
            let source = cx
                .background_spawn(async move { read_readonly_source(&read_path) })
                .await;
            let _ = page.update(cx, |page, cx| {
                if page
                    .readonly_skill
                    .as_ref()
                    .is_some_and(|seed| seed.path == path)
                {
                    page.readonly_source = Some(source);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn exit_readonly(&mut self, cx: &mut Context<Self>) {
        self.readonly_skill = None;
        self.readonly_source = None;
        cx.notify();
    }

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
            widgets::agent_picker(
                cx,
                &self.agent_select,
                "skills-agent-select",
                widgets::AgentPickerVariant::Compact,
            )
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

    fn render_readonly_error(head: AnyElement, error: &str, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(head)
            .child(
                h_flex()
                    .id("skill-source-error")
                    .test_support()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .p_4()
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(theme.muted_foreground)
                            .child(error.to_owned()),
                    ),
            )
            .into_any_element()
    }

    fn render_source_error(head: AnyElement, error: &str, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let on_retry = cx.listener(|page, _, _, cx| page.reload_scan(cx));
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(head)
            .child(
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
            )
            .into_any_element()
    }

    fn reload_scan(&mut self, cx: &mut Context<Self>) {
        let project_root = self.project_root.clone();
        let env = CapabilityEnv::from_system();
        cx.spawn(async move |page, cx| {
            let (scan, sources) = cx
                .background_spawn(async move {
                    capability_ops::scan_skills_with_sources(
                        &env,
                        project_root.as_deref(),
                        view_source_files,
                    )
                })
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

    fn reload_scan_holding_busy(&mut self, cx: &mut Context<Self>) {
        let project_root = self.project_root.clone();
        let env = CapabilityEnv::from_system();
        cx.spawn(async move |page, cx| {
            let (scan, sources) = cx
                .background_spawn(async move {
                    capability_ops::scan_skills_with_sources(
                        &env,
                        project_root.as_deref(),
                        view_source_files,
                    )
                })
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
        self.scroll_entry_into_view(&name);
    }

    fn scroll_entry_into_view(&self, name: &str) {
        let entries = self.scan_entries();
        if let Some(ix) = self
            .state
            .visible(&entries)
            .iter()
            .position(|entry| entry.name == name)
        {
            widgets::scroll_card_into_view(&self.list_scroll, ix);
        }
    }

    fn on_list_key(&mut self, key: CapabilityListKey, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.scan_entries();
        let target = match key {
            CapabilityListKey::Confirm => self.selected_entry().map(str::to_owned),
            CapabilityListKey::Prev | CapabilityListKey::Next => {
                let names: Vec<String> = self
                    .state
                    .visible(&entries)
                    .into_iter()
                    .map(|entry| entry.name.clone())
                    .collect();
                widgets::adjacent_entry_name(
                    self.selected_entry(),
                    &names,
                    key == CapabilityListKey::Next,
                )
            }
        };
        let Some(name) = target else {
            return;
        };
        self.request_select_entry(name.clone(), window, cx);
        if self.selected_entry() == Some(name.as_str()) {
            self.scroll_entry_into_view(&name);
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
        let reason = match &self.scan {
            catalog::TwoLevelSnapshot::Failed(reason) => reason.as_str(),
            catalog::TwoLevelSnapshot::Ready(entries) => entries.custom_error.as_deref()?,
            catalog::TwoLevelSnapshot::Loading => return None,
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

    /// 快照中的用户级条目切片（未就绪时为空，渲染零克隆）。
    fn ready_user_entries(&self) -> &[Entry] {
        self.ready_scan()
            .map_or(&[], |entries| entries.user.as_slice())
    }

    /// 快照中的用户级条目（未就绪时为空，事件处理器只读内存）。
    fn user_entries(&self) -> Vec<Entry> {
        self.ready_user_entries().to_vec()
    }

    #[must_use]
    pub fn scan_entries(&self) -> Vec<Entry> {
        self.user_entries()
    }

    #[must_use]
    pub fn can_start_action(&self) -> bool {
        !self.state.busy && self.state.edit.is_none() && self.readonly_skill.is_none()
    }

    #[must_use]
    pub fn is_editing(&self) -> bool {
        self.state.edit.is_some()
    }

    #[must_use]
    pub fn has_unsaved_changes(&self) -> bool {
        self.state.has_unsaved_changes()
    }

    #[cfg(test)]
    pub fn apply_test_draft_source(&mut self, source: String, cx: &mut Context<Self>) {
        self.state = self
            .state
            .clone()
            .apply(SkillsEvent::SetDraftSource(source), &self.scan_entries());
        cx.notify();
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

    fn on_agent_confirmed(
        &mut self,
        _: &Entity<AgentSelectState>,
        event: &SelectEvent<
            gpui_kit::component::searchable_list::SearchableVec<widgets::AgentPickerOption>,
        >,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(value) = event;
        let Some(name) = value.as_deref() else {
            return;
        };
        if self.readonly_skill.is_some() {
            self.exit_readonly(cx);
        }
        if let Some(ix) = catalog::agent_display_names()
            .iter()
            .position(|agent| *agent == name)
        {
            self.state = self
                .state
                .clone()
                .apply(SkillsEvent::SetPreviewAgent(ix), &self.user_entries());
            cx.emit(crate::shell_counts::ShellStatus::SelectAgent(
                name.to_string(),
            ));
            cx.notify();
        }
    }

    pub fn select(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.readonly_skill.is_some() {
            self.exit_readonly(cx);
        }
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

    pub fn begin_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn search_focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.read(cx).focus_handle(cx)
    }

    fn save_edit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.readonly_skill.is_some() {
            return;
        }
        let Some(edit) = self.state.edit.clone() else {
            return;
        };
        let files: BTreeMap<PathBuf, Vec<u8>> = edit
            .files
            .iter()
            .map(|(path, text)| (path.clone(), text.clone().into_bytes()))
            .collect();
        Self::spawn_write(
            WriteJob::SaveSkill {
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
                kind: CapabilityKind::Skill,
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
        let env = CapabilityEnv::from_system();
        let projects = self.projects.clone();
        let name = name.to_string();
        cx.spawn(async move |page, cx| {
            let pick = name.clone();
            let scan = cx
                .background_spawn(async move {
                    capability_ops::scan_delete_targets(
                        &env,
                        CapabilityKind::Skill,
                        &name,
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

    fn show_delete_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.state.delete_pick.clone() else {
            return;
        };
        let Some(scan) = self.state.delete_scan.clone() else {
            return;
        };
        let user_root = catalog::user_root();
        let spec = capability_ops::build_delete_dialog_spec(
            CapabilityKind::Skill,
            "skill",
            &name,
            "将删除正本（技能为整目录树）。",
            &scan,
            &self.state.delete_failures,
            &user_root,
        );
        let page = cx.entity().downgrade();
        let on_confirm: widgets::DialogCallback = {
            let page = page.clone();
            std::rc::Rc::new(move |_, cx| {
                page.update(cx, SkillsPage::confirm_delete).ok();
            })
        };
        let on_cancel: widgets::DialogCallback = std::rc::Rc::new(move |_, cx| {
            page.update(cx, SkillsPage::cancel_delete).ok();
        });
        widgets::open_delete_cascade_dialog(window, cx, spec, on_confirm, on_cancel);
    }

    fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.state = self.state.clone().apply(SkillsEvent::CancelDelete, &[]);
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
        let env = CapabilityEnv::from_system();
        let toast_name = name.clone();
        cx.spawn(async move |page, cx| {
            let outcome = cx
                .background_spawn(async move {
                    capability_ops::delete_cascade(&env, CapabilityKind::Skill, &name, &scan)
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

    pub fn open_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                        let imported_name = imported.name.clone();
                        capability_ops::push_install_toast(
                            cx.entity().downgrade(),
                            format!("已导入技能 {imported_name}"),
                            imported_name.clone(),
                            window,
                            cx,
                        );
                        page.state = page.state.clone().apply(
                            SkillsEvent::Select(Some(imported_name.clone())),
                            &page.scan_entries(),
                        );
                        page.pending_scroll_to = Some(imported_name);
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

    fn spawn_write(job: WriteJob, cx: &mut Context<Self>) {
        let env = CapabilityEnv::from_system();
        cx.spawn(async move |page, cx| {
            let outcome = cx
                .background_spawn(async move { capability_ops::perform_write_in(&env, &job) })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                match outcome {
                    WriteOutcome::Saved { name } => {
                        page.state = page.state.clone().apply(SkillsEvent::Save, &[]);
                        capability_ops::push_install_toast(
                            cx.entity().downgrade(),
                            saved_message(),
                            name,
                            window,
                            cx,
                        );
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

    pub fn request_cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_unsaved_changes() {
            self.cancel_edit(cx);
            return;
        }
        let page = cx.entity().downgrade();
        widgets::open_unsaved_guard_dialog(
            window,
            cx,
            std::rc::Rc::new(move |_, cx| {
                let _ = page.upgrade().map(|page| {
                    page.update(cx, SkillsPage::cancel_edit);
                });
            }),
        );
    }

    fn discard_and_select(&mut self, name: String, cx: &mut Context<Self>) {
        self.cancel_edit(cx);
        self.state = self
            .state
            .clone()
            .apply(SkillsEvent::Select(Some(name)), &self.scan_entries());
        cx.notify();
    }

    fn request_select_entry(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.edit.is_some() {
            let same_existing = self
                .state
                .edit
                .as_ref()
                .is_some_and(|edit| !edit.is_new && edit.name == name);
            if same_existing {
                return;
            }
            if !self.has_unsaved_changes() {
                self.discard_and_select(name, cx);
                return;
            }
            let page = cx.entity().downgrade();
            widgets::open_unsaved_guard_dialog(
                window,
                cx,
                std::rc::Rc::new(move |_, cx| {
                    let name = name.clone();
                    let _ = page.upgrade().map(|page| {
                        page.update(cx, |page, cx| page.discard_and_select(name, cx));
                    });
                }),
            );
            return;
        }
        self.select(&name, cx);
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

    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        if matches!(self.scan, catalog::TwoLevelSnapshot::Loading) {
            let skeleton = widgets::loading_skeleton("skills-loading-skeleton", 6);
            return widgets::capability_left_pane(
                cx,
                "skills-search-input",
                &self.search,
                skeleton,
            );
        }
        let entries = self.ready_user_entries();
        let visible: Vec<&Entry> = self.state.visible(entries);
        if visible.is_empty() {
            let desc = if self.state.query.trim().is_empty() {
                "点击右上角「导入」或「＋ 新建技能」添加自定义技能"
            } else {
                "请尝试调整搜索词或清除筛选"
            };
            let empty = v_flex()
                .id("skills-list-empty")
                .test_support()
                .flex_1()
                .size_full()
                .items_center()
                .justify_center()
                .p_4()
                .child(widgets::empty_state(
                    "无匹配技能",
                    Some(desc),
                    None::<AnyElement>,
                ))
                .into_any_element();
            return widgets::capability_left_pane(cx, "skills-search-input", &self.search, empty);
        }
        let selected = self.selected_entry().map(str::to_owned);
        let cards: Vec<AnyElement> = visible
            .into_iter()
            .enumerate()
            .map(|(ix, entry)| {
                let name = entry.name.clone();
                let name_for_select = name.clone();
                let builtin = entry.origin == catalog::Origin::Builtin;
                let page_toggle = cx.entity();
                let toggle = (!builtin).then(|| toggle_enabled_action(page_toggle, name.clone()));
                widgets::capability_entry_card(
                    cx,
                    widgets::CapabilityEntryItem {
                        index: ix,
                        active: selected.as_deref() == Some(name.as_str()),
                        name: &name,
                        description: &entry.description,
                        builtin,
                        enabled: entry.enabled,
                        toggle_id: SharedString::from(format!("skill-toggle-{name}")),
                    },
                    cx.listener(move |page, _, window, cx| {
                        page.request_select_entry(name_for_select.clone(), window, cx);
                    }),
                    toggle,
                )
            })
            .collect();
        let list = widgets::capability_list_container(
            "skill-list",
            &self.list_scroll,
            &self.list_focus,
            cx.listener(|page, key, window, cx| page.on_list_key(*key, window, cx)),
            cards,
        );
        widgets::capability_left_pane(cx, "skills-search-input", &self.search, list)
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
        let name_valid = !draft.is_new || catalog::valid_draft_name(&draft.name);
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
                            .on_click(cx.listener(|page, _, window, cx| {
                                page.request_cancel_edit(window, cx);
                            })),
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
            .key_context(crate::shell::EDITOR_KEY_CONTEXT)
            .on_action(
                cx.listener(move |page, _: &crate::shell::Save, window, cx| {
                    if !busy && name_valid {
                        page.save_edit(window, cx);
                    }
                }),
            )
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
    fn render_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
        if let Some(seed) = self.readonly_skill.clone() {
            return self.render_readonly(&seed, window, cx);
        }
        if let Some(draft) = self.state.edit.clone() {
            let detail = self.render_edit(&draft, window, cx);
            return v_flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(detail)
                .into_any_element();
        }
        let Some(name) = self.state.selected.clone() else {
            return empty();
        };
        let Some(entry) = self
            .ready_user_entries()
            .iter()
            .find(|candidate| candidate.name == name)
        else {
            return empty();
        };
        let entry_name = entry.name.clone();
        let entry_builtin = entry.origin == catalog::Origin::Builtin;
        let entry_enabled = entry.enabled;
        let files = self.cached_source_files(entry);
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
        let open_edit: std::rc::Rc<widgets::DetailAction> =
            std::rc::Rc::new(move |name: &str, window, cx| {
                let _ = page.upgrade().map(|page| {
                    page.update(cx, |page, cx| {
                        page.begin_existing(name, window, cx);
                    });
                });
            });
        let head = widgets::detail_head(
            cx,
            "skill",
            &entry_name,
            entry_builtin,
            entry_enabled,
            busy,
            Some(open_edit),
            Some(open_delete),
        );
        let files = match files {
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
        let (scope, view_root) = capability_ops::effective_view_root(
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
        let content = match view {
            SkillView::Source => widgets::mono_text_block(cx, source).into_any_element(),
            SkillView::MarkdownPreview => widgets::markdown_block(cx, source),
            SkillView::AgentRender => {
                let (unavailable, rendered_files) = skill_agent_render_parts(&skill_view);
                v_flex()
                    .child(widgets::agent_render_block(
                        cx,
                        unavailable,
                        &rendered_files,
                    ))
                    .when(!note_fields.is_empty(), |col| {
                        col.child(widgets::inline_note_block(cx, "落盘差异说明", &note_fields))
                    })
                    .into_any_element()
            }
        };
        v_flex()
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
            )
            .into_any_element()
    }

    #[expect(
        clippy::too_many_lines,
        reason = "只读头、视图切换与静态正文是一屏布局，拆分会割裂同一状态装配"
    )]
    fn render_readonly(
        &mut self,
        seed: &BuiltinSkillSeed,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let border = theme.border;
        let muted = theme.muted_foreground;
        let mono = theme.mono_font_family.clone();
        let popover = theme.popover;
        let view = if self.state.view == SkillView::AgentRender {
            SkillView::Source
        } else {
            self.state.view
        };
        let title = seed.readonly_title();
        let path = seed.path.display().to_string();
        let head = h_flex()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px(px(16.))
            .py(px(12.))
            .bg(popover)
            .border_b_1()
            .border_color(border)
            .child(
                div()
                    .id("skill-readonly-title")
                    .test_support()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(15.))
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(seed.entry_name.clone()),
            )
            .child(
                div()
                    .id("skill-readonly-path")
                    .test_support()
                    .ml_auto()
                    .min_w_0()
                    .font_family(mono)
                    .text_size(px(11.5))
                    .text_color(muted)
                    .text_ellipsis()
                    .child(path),
            )
            .into_any_element();
        let toolbar = widgets::view_toolbar(
            cx,
            "skill-readonly-seg",
            &EDIT_VIEW_OPTIONS,
            view_index(view),
            cx.listener(|page, index: &usize, _, cx| {
                page.state = page
                    .state
                    .clone()
                    .apply(SkillsEvent::SetView(view_of(*index)), &page.user_entries());
                cx.notify();
            }),
            None,
            None,
        );
        let Some(source) = self.readonly_source.clone() else {
            let loading = div()
                .id("skill-ro-body")
                .test_support()
                .flex_1()
                .min_h_0()
                .p_4()
                .text_size(px(12.5))
                .text_color(muted)
                .child("读取中…");
            return v_flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(head)
                .child(toolbar)
                .child(loading)
                .into_any_element();
        };
        let source = match source {
            Ok(source) => source,
            Err(error) => return Self::render_readonly_error(head, error.as_str(), cx),
        };
        let content = match view {
            SkillView::Source => widgets::mono_text_block(cx, &source).into_any_element(),
            SkillView::MarkdownPreview | SkillView::AgentRender => {
                widgets::markdown_block(cx, &source)
            }
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(head)
            .child(toolbar)
            .child(
                div()
                    .id("skill-ro-body")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(div().overflow_y_scrollbar().child(content)),
            )
            .into_any_element()
    }
}

impl Render for SkillsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let banner = self.scan_failed_banner(cx);
        let rendered_list = self.render_list(cx);
        let detail = self.render_detail(window, cx);
        widgets::capability_split_shell(cx, "skills-split", banner, rendered_list, detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{MergeInput, MergedStatus};
    use crate::pages::{NavTarget, SelectionKind};
    use chrono::Utc;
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
    fn has_unsaved_changes_tracks_draft_diff_from_baseline() {
        let draft = EditDraft::new_draft("my-skill");
        let state = SkillsState::initial(&[]).apply(SkillsEvent::BeginEdit(draft), &[]);
        assert!(!state.has_unsaved_changes());
        let state = state.apply(SkillsEvent::SetDraftSource("# 修改".into()), &[]);
        assert!(state.has_unsaved_changes());
        let state = state.apply(SkillsEvent::CancelEdit, &[]);
        assert!(!state.has_unsaved_changes());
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
        assert!(catalog::valid_draft_name("my-skill-2"));
        assert!(!catalog::valid_draft_name(""));
        assert!(!catalog::valid_draft_name("My-Skill"));
        assert!(!catalog::valid_draft_name("有中文"));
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
        let merged = catalog::merged_entries(input, &[user], Some(&[project]));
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
        let statuses = catalog::merged_statuses(&user, Some(&project), MergeInput::ProjectLevel);
        assert_eq!(statuses, vec![MergedStatus::UserBadge]);
        let statuses = catalog::merged_statuses(&user, Some(&project), MergeInput::Effective);
        assert_eq!(statuses, vec![MergedStatus::Level(EntryStatus::Installed)]);
        let statuses = catalog::merged_statuses(&user, None, MergeInput::ProjectLevel);
        assert_eq!(
            statuses,
            vec![MergedStatus::UserBadge],
            "无项目根等同未装，用户级已装记用户级徽标"
        );
        let mut absent = custom_entry(0);
        absent.statuses = vec![EntryStatus::Missing];
        let statuses = catalog::merged_statuses(&absent, None, MergeInput::ProjectLevel);
        assert_eq!(statuses, vec![MergedStatus::Level(EntryStatus::Missing)]);
        let merged = catalog::merged_entries(MergeInput::ProjectLevel, &[user], Some(&[project]));
        assert_eq!(
            merged[0].statuses,
            vec![EntryStatus::Installed],
            "「用户级」徽标位按已装计数"
        );
    }

    #[test]
    fn effective_view_root_takes_project_level_when_installed_else_user() {
        let user_root = Path::new("C:/users/u");
        let project_root = Some(Path::new("Z:/proj"));
        assert_eq!(
            capability_ops::effective_view_root(project_root, true, user_root),
            (forge_agents::Scope::Project, PathBuf::from("Z:/proj"))
        );
        assert_eq!(
            capability_ops::effective_view_root(project_root, false, user_root),
            (forge_agents::Scope::User, PathBuf::from("C:/users/u"))
        );
        assert_eq!(
            capability_ops::effective_view_root(None, true, user_root),
            (forge_agents::Scope::User, PathBuf::from("C:/users/u")),
            "无项目时一律用户根"
        );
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
        let mapped: Vec<widgets::EntryStatus> = kernel
            .iter()
            .map(|&status| catalog::entry_status(status))
            .collect();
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
    fn skill_source_returns_canonical_source_by_name() {
        let (name, source) = SKILLS[0];
        assert_eq!(skill_source(name), Some(source));
        assert_eq!(skill_source("不存在的技能"), None);
    }

    #[test]
    fn with_frontmatter_name_rewrites_only_the_name_line() {
        assert_eq!(
            catalog::with_frontmatter_name("---\nname: old\ndescription: 说明\n---\n\n正文", "new"),
            "---\nname: new\ndescription: 说明\n---\n\n正文"
        );
        assert_eq!(
            catalog::with_frontmatter_name("# 无 frontmatter", "new"),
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

    const ROUTING_TESTS: [&str; 12] = [
        "skills_page::tests::detail_head_edit_callback_routes_to_page_edit",
        "skills_page::tests::detail_head_has_no_install_button_or_enable_hint",
        "skills_page::tests::scan_failed_banner_renders_with_builtin_entries_on_custom_error",
        "skills_page::tests::entry_toggle_callback_routes_to_page_toggle",
        "skills_page::tests::agent_render_block_maps_page_view_into_render",
        "skills_page::tests::toolbar_target_dir_hint_appears_only_in_agent_render",
        "skills_page::tests::loading_skeleton_renders_when_scan_is_loading",
        "skills_page::tests::empty_state_renders_when_query_matches_nothing",
        "skills_page::tests::secondary_s_in_edit_saves_to_disk",
        "skills_page::tests::readonly_view_has_static_body_and_save_is_inert",
        "skills_page::tests::agent_confirm_exits_builtin_readonly",
        "skills_page::tests::readonly_hides_list_highlight_until_entry_clicked",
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

    impl Render for HeadProbe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let on_edit = page_edit_action(&self.page.downgrade());
            widgets::detail_head(
                cx,
                "skill",
                &self.entry.name,
                self.entry.origin == catalog::Origin::Builtin,
                self.entry.enabled,
                false,
                Some(on_edit),
                None,
            )
        }
    }

    #[gpui_kit::test]
    fn detail_head_has_no_install_button_or_enable_hint(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let _home = temp_forge_home();
        let entry = Entry {
            name: "disabled-skill".to_string(),
            description: "已禁用自定义技能".to_string(),
            origin: catalog::Origin::Custom,
            enabled: false,
            canonical: None,
            statuses: Vec::new(),
        };
        let (window, _) = open_page_window(cx, &PageSeed::default(), |page| HeadProbe {
            page: page.clone(),
            entry: entry.clone(),
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.try_find("skill-install-disabled-skill").map(|_| ()),
                None
            );
            let status = window.find("skill-status-disabled-skill");
            assert!(status.visible());
        })
        .expect("窗口内查询失败");
    }

    #[gpui_kit::test]
    fn scan_failed_banner_renders_with_builtin_entries_on_custom_error(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        if !require_isolated() {
            return;
        }
        let _home = temp_forge_home();
        let (window, page) = open_page_window(cx, &PageSeed::default(), |page| FullPageProbe {
            page: page.clone(),
        });
        let builtins = entries(&[("alpha", "甲"), ("beta", "乙")]);
        page.update(cx, |page, _| {
            page.scan = catalog::TwoLevelSnapshot::Ready(catalog::TwoLevelEntries {
                user: builtins,
                project: None,
                custom_error: Some("权限拒绝".to_string()),
            });
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("skills-scan-failed").visible());
            assert!(window.find("skills-scan-retry").visible());
            assert!(window.find("skill-list").visible());
        })
        .expect("窗口内查询失败");
        assert_eq!(page.read_with(cx, |page, _| page.scan_entries().len()), 2);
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

    #[gpui_kit::test]
    fn loading_skeleton_renders_when_scan_is_loading(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let _home = temp_forge_home();
        let (window, page) = open_page_window(cx, &PageSeed::default(), |page| FullPageProbe {
            page: page.clone(),
        });
        page.update(cx, |page, _| {
            page.scan = catalog::TwoLevelSnapshot::Loading;
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("skills-search-input").visible());
            assert!(window.find("skills-loading-skeleton").visible());
        })
        .expect("窗口内查询失败");
    }

    #[gpui_kit::test]
    fn empty_state_renders_when_query_matches_nothing(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let _home = temp_forge_home();
        let (window, page) = open_page_window(cx, &PageSeed::default(), |page| FullPageProbe {
            page: page.clone(),
        });
        let list = entries(&[("alpha", "甲")]);
        page.update(cx, |page, _| {
            page.scan = catalog::TwoLevelSnapshot::Ready(catalog::TwoLevelEntries {
                user: list.clone(),
                project: None,
                custom_error: None,
            });
            page.state = page
                .state
                .clone()
                .apply(SkillsEvent::Query("no-such-skill".into()), &list);
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("skills-search-input").visible());
            assert!(window.find("skills-list-empty").visible());
        })
        .expect("窗口内查询失败");
    }

    fn press_secondary_s(
        window: gpui_kit::WindowHandle<gpui_kit::component::Root>,
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let key = gpui_kit::Keystroke::parse_with_os(
                &crate::shell::secondary_keystroke_source(crate::shell::shortcuts::Action::Save),
                cx.platform_info().os,
            )
            .expect("键位表映射为合法 keystroke");
            window.dispatch_keystroke(key, cx);
        })
        .expect("⌘S 分发");
        cx.run_until_parked();
    }

    fn is_editing(page: &Entity<SkillsPage>, cx: &gpui_kit::TestAppContext) -> bool {
        page.read_with(cx, |page, _| page.is_editing())
    }

    #[gpui_kit::test]
    fn secondary_s_in_edit_saves_to_disk(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let home = catalog::forge_home();
        let (window, page) = open_page_window(cx, &PageSeed::default(), |page| FullPageProbe {
            page: page.clone(),
        });
        cx.update(|cx| cx.bind_keys(crate::shell::studio_key_bindings(cx)));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            page.update(cx, |page, cx| page.begin_new(window, cx));
        })
        .expect("进入新建编辑态");
        click_in_window(window, "skill-edit-name", cx);
        cx.update_window(window.into(), |_, window, cx| window.input("walksave", cx))
            .expect("键入技能名");
        assert!(is_editing(&page, cx), "新建后进入编辑态");
        press_secondary_s(window, cx);
        assert!(
            home.join("capabilities")
                .join("skills")
                .join("walksave")
                .join("SKILL.md")
                .is_file(),
            "⌘S 应把新技能正本落盘"
        );
        assert!(!is_editing(&page, cx), "保存成功后退出编辑态");

        press_secondary_s(window, cx);
        assert!(
            !is_editing(&page, cx) && !page.read_with(cx, |page, _| page.state().busy),
            "非编辑态 ⌘S 无副作用"
        );
    }

    #[gpui_kit::test]
    fn readonly_view_has_static_body_and_save_is_inert(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let home = temp_forge_home();
        let path = home.path().join("builtin").join("SKILL.md");
        std::fs::create_dir_all(path.parent().expect("readonly parent")).expect("建只读夹具目录");
        std::fs::write(&path, "# 只读技能\n\n只读正文").expect("写只读夹具");
        let before = std::fs::read(&path).expect("读取只读夹具");
        let seed = PageSeed {
            readonly_skill: Some(BuiltinSkillSeed {
                app: forge_agents::Agent::Codex,
                source_detail: "系统".into(),
                entry_name: "system-skill".into(),
                path: path.clone(),
            }),
            ..PageSeed::default()
        };
        let (window, page) =
            open_page_window(cx, &seed, |page| FullPageProbe { page: page.clone() });
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("skill-readonly-title").visible());
            assert!(window.find("skill-ro-body").visible());
        })
        .expect("查询只读态");
        assert_eq!(
            page.read_with(cx, |page, _| page.readonly_skill().cloned()),
            seed.readonly_skill,
            "只读态应携带触发导航的目标"
        );
        assert!(
            page.read_with(cx, |page, _| page
                .readonly_body_source()
                .is_some_and(|source| source.contains("只读正文"))),
            "只读正文应显示目标文件内容"
        );
        press_secondary_s(window, cx);
        assert!(!page.read_with(cx, |page, _| page.is_editing()));
        assert_eq!(std::fs::read(&path).expect("保存后读只读夹具"), before);
        assert!(
            !page.read_with(cx, |page, _| page.has_unsaved_changes()),
            "只读态无草稿，离开不触发未保存守卫"
        );
    }

    #[gpui_kit::test]
    fn agent_confirm_exits_builtin_readonly(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let home = temp_forge_home();
        let path = home.path().join("builtin").join("SKILL.md");
        std::fs::create_dir_all(path.parent().expect("readonly parent")).expect("建只读夹具目录");
        std::fs::write(&path, "# 只读技能").expect("写只读夹具");
        let seed = PageSeed {
            readonly_skill: Some(BuiltinSkillSeed {
                app: forge_agents::Agent::Codex,
                source_detail: "系统".into(),
                entry_name: "system-skill".into(),
                path,
            }),
            ..PageSeed::default()
        };
        let (window, page) =
            open_page_window(cx, &seed, |page| FullPageProbe { page: page.clone() });
        cx.run_until_parked();
        let picker = page.read_with(cx, |page, _| page.agent_select.clone());
        cx.update_window(window.into(), |_, window, cx| {
            page.update(cx, |page, cx| {
                page.on_agent_confirmed(
                    &picker,
                    &SelectEvent::Confirm(Some("agy".to_owned())),
                    window,
                    cx,
                );
            });
        })
        .expect("分发 Agent 确认事件");
        assert!(
            page.read_with(cx, |page, _| page.readonly_skill.is_none()),
            "Agent 确认后应退出只读态"
        );
    }

    #[gpui_kit::test]
    fn readonly_hides_list_highlight_until_entry_clicked(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let home = temp_forge_home();
        let path = home.path().join("builtin").join("SKILL.md");
        std::fs::create_dir_all(path.parent().expect("readonly parent")).expect("建只读夹具目录");
        std::fs::write(&path, "# 只读技能").expect("写只读夹具");
        let seed = PageSeed {
            readonly_skill: Some(BuiltinSkillSeed {
                app: forge_agents::Agent::Codex,
                source_detail: "系统".into(),
                entry_name: "system-skill".into(),
                path,
            }),
            ..PageSeed::default()
        };
        let (window, page) =
            open_page_window(cx, &seed, |page| FullPageProbe { page: page.clone() });
        cx.run_until_parked();
        page.update(cx, |page, _| {
            page.scan = catalog::TwoLevelSnapshot::Ready(catalog::TwoLevelEntries {
                user: entries(&[("alpha", "甲"), ("beta", "乙")]),
                project: None,
                custom_error: None,
            });
            page.state.selected = Some("alpha".into());
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("entry-card-active-0").is_none(),
                "只读态列表不高亮任何正本"
            );
            page.update(cx, |page, cx| {
                page.request_select_entry("beta".into(), window, cx);
            });
            window.render_frame(cx);
            assert!(
                page.read(cx).readonly_skill().is_none(),
                "点击正本退出只读态"
            );
            assert!(
                window.find("entry-card-active-1").visible(),
                "点击的正本高亮"
            );
            assert!(
                window.try_find("unsaved-guard-discard").is_none(),
                "只读态离开不触发未保存守卫"
            );
        })
        .expect("查询只读列表");
    }

    #[gpui_kit::test]
    fn dirty_guard_protects_cancel_and_entry_switch(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let _home = temp_forge_home();
        let (window, page) = open_page_window(cx, &PageSeed::default(), |page| FullPageProbe {
            page: page.clone(),
        });
        let list = entries(&[("alpha", "甲"), ("beta", "乙")]);
        page.update(cx, |page, _| {
            page.scan = catalog::TwoLevelSnapshot::Ready(catalog::TwoLevelEntries {
                user: list.clone(),
                project: None,
                custom_error: None,
            });
            page.state = page
                .state
                .clone()
                .apply(SkillsEvent::Select(Some("alpha".into())), &list);
        });

        // 无改动取消与切条目直接无感退出
        cx.update_window(window.into(), |_, window, cx| {
            page.update(cx, |page, cx| {
                page.begin_new(window, cx);
                page.request_cancel_edit(window, cx);
            });
            window.render_frame(cx);
            assert!(!page.read(cx).is_editing());
            assert!(window.try_find("unsaved-guard-discard").is_none());

            page.update(cx, |page, cx| {
                page.begin_new(window, cx);
                page.request_select_entry("beta".into(), window, cx);
            });
            window.render_frame(cx);
            assert!(!page.read(cx).is_editing());
            assert_eq!(page.read(cx).state.selected.as_deref(), Some("beta"));
            assert!(window.try_find("unsaved-guard-discard").is_none());
        })
        .expect("无改动退出失败");

        // 有未保存改动时取消与切条目均弹确认框，确认后退出
        cx.update_window(window.into(), |_, window, cx| {
            page.update(cx, |page, cx| {
                page.begin_new(window, cx);
                page.apply_test_draft_source("# 未保存".into(), cx);
                page.request_cancel_edit(window, cx);
            });
            window.render_frame(cx);
            assert!(page.read(cx).is_editing());
            assert!(window.find("unsaved-guard-discard").visible());
            window.click("unsaved-guard-discard", cx);
            window.render_frame(cx);
            assert!(!page.read(cx).is_editing());

            page.update(cx, |page, cx| {
                page.begin_new(window, cx);
                page.apply_test_draft_source("# 未保存切换".into(), cx);
                page.request_select_entry("alpha".into(), window, cx);
            });
            window.render_frame(cx);
            assert!(page.read(cx).is_editing());
            assert_eq!(page.read(cx).state.selected.as_deref(), Some("beta"));
            assert!(window.find("unsaved-guard-discard").visible());
            window.click("unsaved-guard-discard", cx);
            window.render_frame(cx);
            assert!(!page.read(cx).is_editing());
            assert_eq!(page.read(cx).state.selected.as_deref(), Some("alpha"));
        })
        .expect("有改动守卫失败");
    }
}
