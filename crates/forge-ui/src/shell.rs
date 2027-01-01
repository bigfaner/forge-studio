use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::Collapsible;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::TitleBar;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::dialog::DialogId;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::popover::{Popover, PopoverState};
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::sidebar::{
    Sidebar, SidebarCollapsible, SidebarItem, SidebarMenu, SidebarMenuItem,
};
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, Anchor, AnyElement, AnyView, AnyWindowHandle, App, AppContext as _, Axis, Context,
    DragMoveEvent, ElementId, Entity, EntityId, FocusHandle, Focusable as _, FontWeight, Global,
    InteractiveElement as _, IntoElement, KeyBinding, KeyBindingContextPredicate, KeystrokeEvent,
    MouseButton, MouseDownEvent, MouseUpEvent, ParentElement as _, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, WeakEntity,
    Window, div, px, relative, white,
};

use crate::catalog;
use crate::common::bug_read::{ReadDiagSink, report_degraded};
use crate::common::crumbs::{self, CrumbNode};
use crate::common::opener::{FolderOpenerHandle, system_folder_opener};
use crate::common::widgets::{self, PillVariant, chip, crumbs_bar, pill_preset, segmented};
use crate::common::wire::{
    RailRetryHandler, RowClickHandler, TREE_RAIL_KEY_CONTEXT, TreeRailModel, TreeRailState,
    TreeRowKey,
};
use crate::icons::NavIcon;
use crate::pages::{
    NavTarget, PAGES, PageGroup, PageGrouping, PageId, PageSeed, grouped_pages, load_tree_rail,
    nav_target, page_of_nav,
};
use crate::project_list::{ProjectListSource, ProjectRow};
use crate::read_cache::{Lookup, PageCache, ReadKind};
use crate::shell::nav_history::NavHistory;
use crate::shell_counts::{ShellCounts, ShellStatus};
use crate::studio_read::{
    ProjectCounts, SharedReader, ShellCountsLoad, list_projects, load_shell_counts,
    production_reader, shell_project_counts, stderr_diag_sink,
};
use crate::theme::{DOT_AMBER, DOT_GREEN, DOT_NEUTRAL, DOT_RED, dot_color};
use command_palette::{PaletteSession, PaletteTarget};
use forge_dispatch::studio_read::{PageCursor, PageCursorScope, ReadError};
use forge_infra::forge_home::{
    PlaceError, ast_grep_bundled_source, forge_cli_sibling, place_ast_grep, place_forge_cli,
};
use forge_infra::ports::SystemClock;

pub mod command_palette;
mod db_watch;
pub mod nav_history;
pub mod shortcuts;

gpui_kit::actions!(
    studio,
    [
        NavigateBack,
        NavigateForward,
        ToggleCommandPalette,
        ToggleLeftPanel,
        ToggleRightPanel,
        FocusSearch,
        RefreshPage,
        Save
    ]
);

#[derive(Default)]
struct DbWatchState {
    last_data_version: Option<i64>,
    last_scope: Option<PageCursorScope>,
    last_cursor: Option<PageCursor>,
    in_flight: bool,
}

struct DbPollOutcome {
    version: i64,
    scope: PageCursorScope,
    cursor_check: Option<(PageCursor, bool)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EscapeLayer {
    Dialog,
    Popover,
    Input,
    Edit,
    Filter,
    RightDrawer,
}

pub const ESCAPE_LAYERS: [EscapeLayer; 6] = [
    EscapeLayer::Dialog,
    EscapeLayer::Popover,
    EscapeLayer::Input,
    EscapeLayer::Edit,
    EscapeLayer::Filter,
    EscapeLayer::RightDrawer,
];

type EscapeProbe = Rc<dyn Fn(&App) -> bool>;
type EscapeAction = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct EscapeExit {
    active: EscapeProbe,
    exit: EscapeAction,
    owner: Option<EntityId>,
    dirty: Option<EscapeProbe>,
}

impl std::fmt::Debug for EscapeExit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EscapeExit")
    }
}

impl EscapeExit {
    pub fn new(
        active: impl Fn(&App) -> bool + 'static,
        exit: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            active: Rc::new(active),
            exit: Rc::new(exit),
            owner: None,
            dirty: None,
        }
    }
    #[must_use]
    pub fn for_page(mut self, owner: EntityId) -> Self {
        self.owner = Some(owner);
        self
    }

    #[must_use]
    pub fn with_dirty(mut self, dirty: impl Fn(&App) -> bool + 'static) -> Self {
        self.dirty = Some(Rc::new(dirty));
        self
    }

    fn applies_to(&self, owner: Option<EntityId>) -> bool {
        self.owner.is_none() || self.owner == owner
    }
}

#[derive(Debug)]
pub struct EscapeExitGuard(Rc<()>);

#[derive(Default)]
pub struct EscapeExits {
    exits: Vec<(EscapeLayer, Weak<()>, EscapeExit)>,
}

impl Global for EscapeExits {}

impl std::fmt::Debug for EscapeExits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EscapeExits")
            .field("len", &self.exits.len())
            .finish()
    }
}

impl EscapeExits {
    pub fn register(layer: EscapeLayer, cx: &mut App, exit: EscapeExit) -> EscapeExitGuard {
        let guard = EscapeExitGuard(Rc::new(()));
        cx.default_global::<Self>()
            .exits
            .retain(|(_, token, _)| token.strong_count() > 0);
        cx.default_global::<Self>()
            .exits
            .push((layer, Rc::downgrade(&guard.0), exit));
        guard
    }

    pub fn register_filter<T: 'static>(
        cx: &mut Context<T>,
        active: impl Fn(&T, &App) -> bool + 'static,
        exit: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
    ) -> EscapeExitGuard {
        let page = cx.weak_entity();
        let probe = page.clone();
        let owner = page.entity_id();
        Self::register(
            EscapeLayer::Filter,
            cx,
            EscapeExit::new(
                move |cx| {
                    probe
                        .upgrade()
                        .is_some_and(|page| active(page.read(cx), cx))
                },
                move |window, cx| {
                    let _ = page.update(cx, |page, cx| exit(page, window, cx));
                },
            )
            .for_page(owner),
        )
    }

    pub fn has_active(layer: EscapeLayer, owner: Option<EntityId>, cx: &App) -> bool {
        Self::live(layer, cx)
            .iter()
            .any(|exit| exit.applies_to(owner) && (exit.active)(cx))
    }

    pub fn fire(
        layer: EscapeLayer,
        owner: Option<EntityId>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let exits = Self::live(layer, cx);
        let Some(exit) = exits
            .into_iter()
            .find(|exit| exit.applies_to(owner) && (exit.active)(cx))
        else {
            return false;
        };
        (exit.exit)(window, cx);
        true
    }

    pub fn fire_all(layer: EscapeLayer, window: &mut Window, cx: &mut App) {
        for exit in Self::live(layer, cx) {
            (exit.exit)(window, cx);
        }
    }

    fn live(layer: EscapeLayer, cx: &App) -> Vec<EscapeExit> {
        let exits = cx.try_global::<Self>().map(|exits| &exits.exits);
        exits
            .into_iter()
            .flat_map(|exits| exits.iter())
            .filter(|(registered, _, _)| *registered == layer)
            .filter(|(_, token, _)| token.strong_count() > 0)
            .map(|(_, _, exit)| EscapeExit {
                active: Rc::clone(&exit.active),
                exit: Rc::clone(&exit.exit),
                owner: exit.owner,
                dirty: exit.dirty.clone(),
            })
            .collect()
    }
}

#[derive(Debug, PartialEq, Eq)]
enum EscapeVerdict {
    Exited(EscapeLayer),
    Delegated,
    Idle,
}

/// 退层动作延后到按键分发结束后执行：分发进行中改焦点/弹窗会破坏当前分发树。
fn defer_escape_exit(layer: EscapeLayer, studio: &Entity<Studio>, window: &Window, cx: &mut App) {
    let handle = window.window_handle();
    let studio = studio.clone();
    cx.defer(move |cx| {
        let _ = handle.update(cx, |_, window, cx| {
            run_escape_exit(layer, &studio, window, cx);
        });
    });
}

fn run_escape_exit(layer: EscapeLayer, studio: &Entity<Studio>, window: &mut Window, cx: &mut App) {
    if layer == EscapeLayer::Edit && Studio::has_unsaved_capability_edit(cx) {
        studio.update(cx, |studio, cx| studio.exit_dirty_edit(window, cx));
        return;
    }
    let owner = studio.read(cx).current_view_id();
    if EscapeExits::fire(layer, owner, window, cx) {
        return;
    }
    studio.update(cx, |studio, cx| studio.exit_escape_layer(layer, window, cx));
}

/// 技能 / 专家编辑器子树的键位上下文：`secondary-s` 只在此注册，编辑器不在场时按键无落点。
pub const EDITOR_KEY_CONTEXT: &str = "CapabilityEditor";

const KEY_CONTEXT: &str = "Studio";

type ActionFactory = fn() -> Box<dyn Action>;

type HistoryResume = Box<dyn FnOnce(&mut Studio, &mut Context<Studio>)>;

/// 键位 → action 注册表：快捷键只在此加行，`bind_keys` 在壳构造时一次注册。
const KEY_ACTIONS: [(NavDirection, ActionFactory); 2] = [
    (NavDirection::Back, || Box::new(NavigateBack)),
    (NavDirection::Forward, || Box::new(NavigateForward)),
];

const SECONDARY_KEY_ACTIONS: [(shortcuts::Action, ActionFactory); 5] = [
    (shortcuts::Action::CommandPalette, || {
        Box::new(ToggleCommandPalette)
    }),
    (shortcuts::Action::ToggleLeftPanel, || {
        Box::new(ToggleLeftPanel)
    }),
    (shortcuts::Action::ToggleRightPanel, || {
        Box::new(ToggleRightPanel)
    }),
    (shortcuts::Action::Find, || Box::new(FocusSearch)),
    (shortcuts::Action::Refresh, || Box::new(RefreshPage)),
];

/// 挂在特定键位上下文上的 `secondary` 系键位：(上下文, 键位表行, action)。
const CONTEXT_SECONDARY_KEY_ACTIONS: [(&str, shortcuts::Action, ActionFactory); 1] =
    [(EDITOR_KEY_CONTEXT, shortcuts::Action::Save, || {
        Box::new(Save)
    })];

/// 技能 / 专家列表（`widgets::CAPABILITY_LIST_CONTEXT` 上下文）的 ↑ / ↓ / Enter。
const LIST_KEY_ACTIONS: [(&str, ActionFactory); 3] = [
    ("up", || Box::new(widgets::ListUp)),
    ("down", || Box::new(widgets::ListDown)),
    ("enter", || Box::new(widgets::ListConfirm)),
];

/// 项目导航左树（`wire::TREE_RAIL_KEY_CONTEXT` 上下文）的 Enter；↑ / ↓ 走 gpui-kit Tree 原生绑定。
const TREE_RAIL_KEY_ACTIONS: [(&str, ActionFactory); 1] = [("enter", || {
    Box::new(gpui_kit::base::actions::Confirm { secondary: false })
})];

const KEYSTROKE_MODIFIERS: [(shortcuts::Modifiers, &str); 4] = [
    (shortcuts::Modifiers::CONTROL, "ctrl"),
    (shortcuts::Modifiers::ALT, "alt"),
    (shortcuts::Modifiers::SHIFT, "shift"),
    (shortcuts::Modifiers::COMMAND, "cmd"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavDirection {
    Back,
    Forward,
}

impl NavDirection {
    fn binding(self, platform: shortcuts::Platform) -> shortcuts::KeyBinding {
        match self {
            Self::Back => shortcuts::back_binding(platform),
            Self::Forward => shortcuts::forward_binding(platform),
        }
    }

    #[must_use]
    pub fn label(self) -> String {
        self.binding(shortcuts::Platform::current())
            .label(shortcuts::Platform::current())
    }

    #[must_use]
    pub fn keystroke_source(self) -> String {
        self.keystroke_source_for(shortcuts::Platform::current())
    }

    fn keystroke_source_for(self, platform: shortcuts::Platform) -> String {
        keystroke_source(self.binding(platform))
    }

    fn step<T: PartialEq>(self, history: &mut NavHistory<T>) -> bool {
        match self {
            Self::Back => history.back(),
            Self::Forward => history.forward(),
        }
    }

    fn button_id(self) -> &'static str {
        match self {
            Self::Back => "nav-back",
            Self::Forward => "nav-forward",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Back => IconName::ArrowLeft,
            Self::Forward => IconName::ArrowRight,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Back => "后退",
            Self::Forward => "前进",
        }
    }
}

fn keystroke_source(binding: shortcuts::KeyBinding) -> String {
    let mut parts: Vec<&str> = KEYSTROKE_MODIFIERS
        .iter()
        .filter(|(flag, _)| binding.modifiers.contains(*flag))
        .map(|(_, token)| *token)
        .collect();
    parts.push(binding.key);
    parts.join("-")
}

#[must_use]
pub fn secondary_keystroke_source(action: shortcuts::Action) -> String {
    keystroke_source(secondary_binding(action, shortcuts::Platform::current()))
}

fn secondary_binding(
    action: shortcuts::Action,
    platform: shortcuts::Platform,
) -> shortcuts::KeyBinding {
    shortcuts::secondary_bindings(platform)
        .into_iter()
        .find(|binding| binding.action == action)
        .unwrap_or_else(|| unreachable!("键位表含 {action:?} 行"))
}

pub(crate) fn studio_key_bindings(cx: &App) -> Vec<KeyBinding> {
    let context = Rc::new(match KeyBindingContextPredicate::parse(KEY_CONTEXT) {
        Ok(predicate) => predicate,
        Err(_) => unreachable!("键位上下文是静态合法语法"),
    });
    KEY_ACTIONS
        .iter()
        .map(|(direction, action)| {
            match KeyBinding::load(
                &direction.keystroke_source(),
                action(),
                Some(Rc::clone(&context)),
                false,
                None,
                cx,
            ) {
                Ok(binding) => binding,
                Err(_) => unreachable!("键位表只含合法修饰位与键名"),
            }
        })
        .chain(SECONDARY_KEY_ACTIONS.iter().map(|(action, factory)| {
            match KeyBinding::load(
                &secondary_keystroke_source(*action),
                factory(),
                Some(Rc::clone(&context)),
                false,
                None,
                cx,
            ) {
                Ok(binding) => binding,
                Err(_) => unreachable!("键位表只含合法修饰位与键名"),
            }
        }))
        .chain(LIST_KEY_ACTIONS.iter().map(|(key, action)| {
            context_key_binding(widgets::CAPABILITY_LIST_CONTEXT, key, action(), cx)
        }))
        .chain(
            TREE_RAIL_KEY_ACTIONS
                .iter()
                .map(|(key, action)| context_key_binding(TREE_RAIL_KEY_CONTEXT, key, action(), cx)),
        )
        .chain(
            CONTEXT_SECONDARY_KEY_ACTIONS
                .iter()
                .map(|(context, action, factory)| {
                    context_key_binding(
                        context,
                        &secondary_keystroke_source(*action),
                        factory(),
                        cx,
                    )
                }),
        )
        .collect()
}

fn context_key_binding(
    context_name: &str,
    key: &str,
    action: Box<dyn Action>,
    cx: &App,
) -> KeyBinding {
    let context = Rc::new(match KeyBindingContextPredicate::parse(context_name) {
        Ok(predicate) => predicate,
        Err(_) => unreachable!("键位上下文是静态合法语法"),
    });
    match KeyBinding::load(key, action, Some(context), false, None, cx) {
        Ok(binding) => binding,
        Err(_) => unreachable!("键位表只含合法键名"),
    }
}

/// 当前页视图是 `Page` 时执行其 `focus_search`。
fn focus_search_in<Page: 'static>(
    view: AnyView,
    window: &mut Window,
    cx: &mut App,
    focus_search: fn(&mut Page, &mut Window, &mut Context<Page>),
) {
    if let Ok(page) = view.downcast::<Page>() {
        page.update(cx, |page, cx| focus_search(page, window, cx));
    }
}

fn focus_skills_search(view: AnyView, window: &mut Window, cx: &mut App) {
    focus_search_in(
        view,
        window,
        cx,
        crate::skills_page::SkillsPage::focus_search,
    );
}

fn focus_experts_search(view: AnyView, window: &mut Window, cx: &mut App) {
    focus_search_in(
        view,
        window,
        cx,
        crate::experts_page::ExpertsPage::focus_search,
    );
}

fn focus_integration_search(view: AnyView, window: &mut Window, cx: &mut App) {
    focus_search_in(
        view,
        window,
        cx,
        crate::integration_page::IntegrationPage::focus_search,
    );
}

fn focus_ledger_search(view: AnyView, window: &mut Window, cx: &mut App) {
    focus_search_in(
        view,
        window,
        cx,
        crate::pages::project::ledger::LedgerPage::focus_search,
    );
}

fn focus_tree_rail_search(view: AnyView, window: &mut Window, cx: &mut App) {
    if let Ok(rail) = view.downcast::<TreeRailState>() {
        rail.update(cx, |rail, cx| rail.focus_search(window, cx));
    }
}

type FocusSearchFn = fn(AnyView, &mut Window, &mut App);

/// 一条浏览历史 = 用户当时看到的整页：页面、面包屑归属链与页内选中。
#[derive(Clone, Debug, PartialEq, Eq)]
struct HistoryEntry {
    page: PageId,
    nav_stack: Vec<NavTarget>,
    selection: Option<String>,
}

pub const SIDEBAR_DEFAULT_WIDTH: f32 = 168.;
pub const SIDEBAR_MIN_WIDTH: f32 = 54.;
pub const SIDEBAR_MAX_WIDTH: f32 = 320.;
pub const SIDEBAR_COLLAPSED_WIDTH: f32 = 48.;
/// 右栏默认宽（ui-shape §0.4 核对：既有固定宽 310，Goal 10 起可拖）。
pub const INSPECTOR_DEFAULT_WIDTH: f32 = 310.;
/// 右栏拖动最小宽（ui-shape §0.4：≥260）。
pub const INSPECTOR_MIN_WIDTH: f32 = 260.;
/// 右栏拖动上限：主区至少留出画布宽度。
pub const INSPECTOR_MAX_WIDTH: f32 = 520.;
pub const TOP_BAR_HEIGHT: f32 = 42.;
pub const STATUS_BAR_HEIGHT: f32 = 24.;
/// 折叠图标钮边长（ui-usage §1：.nav-btn 36×36）。
pub const NAV_BTN_SIZE: f32 = 36.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SidebarLayout {
    pub width: f32,
    pub collapsed: bool,
}

#[must_use]
pub fn apply_sidebar_width(dragged: f32) -> SidebarLayout {
    if dragged < SIDEBAR_MIN_WIDTH {
        SidebarLayout {
            width: SIDEBAR_COLLAPSED_WIDTH,
            collapsed: true,
        }
    } else {
        SidebarLayout {
            width: dragged.clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH),
            collapsed: false,
        }
    }
}

#[must_use]
pub fn expand_sidebar(width: f32) -> SidebarLayout {
    if width <= SIDEBAR_COLLAPSED_WIDTH {
        SidebarLayout {
            width: SIDEBAR_DEFAULT_WIDTH,
            collapsed: false,
        }
    } else {
        SidebarLayout {
            width,
            collapsed: false,
        }
    }
}

struct SidebarResize;

struct SidebarResizeGhost;

impl Render for SidebarResizeGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// 壳计数读入口类型；测试组合根经构造注入计数替身，生产路径固定为
/// `studio_read::load_shell_counts`。读面 reader 由 `SharedReader` 构造注入。
pub type CountsLoader = Arc<dyn Fn(&Path, SharedReader) -> ShellCountsLoad + Send + Sync>;

/// 单项目壳计数读入口类型（spec G5：ShellStatus 按项目粒度拆 key）；
/// 测试组合根注入计数替身，生产路径固定为 `studio_read::shell_project_counts`。
pub type ProjectCountsLoader = Arc<dyn Fn(&SharedReader, &str) -> ProjectCounts + Send + Sync>;

/// 左树读入口类型：壳层唯一装配点；测试组合根注入计数替身，
/// 生产路径固定为 `pages::load_tree_rail`。
pub type TreeRailLoader =
    Arc<dyn Fn(&SharedReader, &str) -> Result<TreeRailModel, ReadError> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PageReadonly {
    No,
    Skills,
}

pub struct Studio {
    current: PageId,
    nav_stack: Vec<NavTarget>,
    page_readonly: PageReadonly,
    /// 里程碑页回填的面包屑标签（里程碑 id → `M{seq} · 标题`）。
    milestone_crumb_labels: HashMap<String, String>,
    views: HashMap<PageId, AnyView>,
    header_actions: HashMap<PageId, crate::pages::HeaderActionsRenderer>,
    nav_collapsed: bool,
    left_tree_collapsed: bool,
    right_drawer_collapsed: bool,
    sidebar_width: f32,
    resizing: Option<(Pixels, Pixels)>,
    /// 右栏信息栏宽：Studio 持有，跨页保持。
    inspector_width: f32,
    pending_seed: Option<(PageId, PageSeed)>,
    selected_agent: Option<String>,
    project_key: Option<String>,
    projects: Vec<ProjectRow>,
    proj_search: Option<Entity<InputState>>,
    counts: ShellCounts,
    status_cache: PageCache<String, ProjectCounts>,
    /// 壳层持有的左树实体：跨页共享，页面只接线渲染，不重建。
    rail: Option<Entity<TreeRailState>>,
    tree_request: u64,
    /// 构造点固定的 forge 根：清单与聚合计数读同一根，不随环境变量漂移。
    forge_root: PathBuf,
    reader: SharedReader,
    load_counts: CountsLoader,
    load_projects: ProjectListSource,
    load_project: ProjectCountsLoader,
    load_tree: TreeRailLoader,
    reloads: u64,
    tree_sync: TreeSync,
    subscriptions: HashMap<PageId, [Subscription; 2]>,
    /// 当前项目内的浏览历史：项目切换即重置，回退/前进沿此栈走。
    history: NavHistory<HistoryEntry>,
    /// ⌘K 面板会话：打开期间在场；关闭由窗口对话框层的事实态收口（见 `render`）。
    palette: Option<PaletteSession>,
    palette_dialog: Option<DialogId>,
    focus_handle: OnceCell<FocusHandle>,
    focus_restore: OnceCell<Subscription>,
    escape_window: OnceCell<AnyWindowHandle>,
    escape_arbiter: OnceCell<Subscription>,
    db_watch_state: DbWatchState,
    window_activation_sub: OnceCell<Subscription>,
    db_watch_task: Option<gpui_kit::Task<()>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TreeSync {
    Idle,
    Pending,
}

impl std::fmt::Debug for Studio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Studio")
            .field("current", &self.current)
            .field("nav_collapsed", &self.nav_collapsed)
            .field("left_tree_collapsed", &self.left_tree_collapsed)
            .field("right_drawer_collapsed", &self.right_drawer_collapsed)
            .field("sidebar_width", &self.sidebar_width)
            .field("inspector_width", &self.inspector_width)
            .field("resizing", &self.resizing)
            .field("nav_stack", &self.nav_stack)
            .field("history", &self.history)
            .field("pending_seed", &self.pending_seed)
            .field("counts", &self.counts)
            .finish_non_exhaustive()
    }
}

fn report_placement_failure(sink: &ReadDiagSink, error: &PlaceError) {
    report_degraded(
        sink,
        "forge-cli-placement",
        "-",
        error.code.as_str(),
        &format!("{}：{}", error.path.display(), error.source),
    );
}

impl Studio {
    #[must_use]
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_loaders(
            Arc::new(|root, reader| load_shell_counts(root, &reader, stderr_diag_sink())),
            Arc::new(|root, reader| list_projects(root, &reader, stderr_diag_sink())),
            Arc::new(shell_project_counts),
            cx,
        )
    }

    /// 组合根注入计数读入口的构造入口；生产装配固定走 `new`。
    pub fn with_counts_loader(load_counts: CountsLoader, cx: &mut Context<Self>) -> Self {
        Self::with_loaders(
            load_counts,
            Arc::new(|root, reader| list_projects(root, &reader, stderr_diag_sink())),
            Arc::new(shell_project_counts),
            cx,
        )
    }

    /// 生产装配入口：注入读入口后在后台落位 Forge CLI（`with_loaders_at` 不落位）。
    pub fn with_loaders(
        load_counts: CountsLoader,
        load_projects: ProjectListSource,
        load_project: ProjectCountsLoader,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut studio = Self::with_loaders_at(
            &catalog::forge_home(),
            load_counts,
            load_projects,
            load_project,
            Arc::new(|reader, key| load_tree_rail(reader, key, stderr_diag_sink())),
            cx,
        );
        studio.spawn_bundled_bin_placement(cx);
        studio.start_db_watch(cx);
        studio
    }

    /// 同 `with_loaders`，但显式指定 forge 根：集成测试隔离环境用，
    /// 避免依赖进程环境变量。
    pub fn with_loaders_at(
        forge_root: &Path,
        load_counts: CountsLoader,
        load_projects: ProjectListSource,
        load_project: ProjectCountsLoader,
        load_tree: TreeRailLoader,
        cx: &mut Context<Self>,
    ) -> Self {
        let reader = production_reader(forge_root);
        let forge_root = forge_root.to_path_buf();
        cx.set_global(crate::studio_read::StudioReaderHandle(Arc::clone(&reader)));
        cx.set_global(crate::studio_read::StudioForgeRoot(forge_root.clone()));
        cx.set_global(FolderOpenerHandle(system_folder_opener(Arc::new(
            forge_infra::ports::SystemRunner,
        ))));
        cx.set_global(crate::common::commit_cache::CommitMetaCache::new(Arc::new(
            crate::studio_read::StudioCommitSummaryLoader::new(
                forge_root.clone(),
                Arc::new(forge_infra::ports::SystemRunner),
            ),
        )));
        cx.set_global(crate::read_cache::NodeSnapshotCache::default());
        // 应用装配点开启对话框拖动/改宽（所有对话框自动继承，common/widgets/dialog.rs）。
        widgets::dialog::enable_shell_dialogs(cx);
        let mut studio = Self {
            current: PAGES[0].meta.id,
            nav_stack: Vec::new(),
            page_readonly: PageReadonly::No,
            milestone_crumb_labels: HashMap::new(),
            views: HashMap::new(),
            header_actions: HashMap::new(),
            nav_collapsed: true,
            left_tree_collapsed: false,
            right_drawer_collapsed: false,
            sidebar_width: SIDEBAR_DEFAULT_WIDTH,
            resizing: None,
            inspector_width: INSPECTOR_DEFAULT_WIDTH,
            pending_seed: None,
            selected_agent: catalog::agent_picker_options()
                .into_iter()
                .next()
                .map(|opt| opt.display_name),
            project_key: None,
            projects: Vec::new(),
            proj_search: None,
            counts: ShellCounts::default(),
            status_cache: PageCache::new(ReadKind::ShellStatus, Arc::new(SystemClock)),
            rail: None,
            tree_request: 0,
            forge_root,
            reader,
            load_counts,
            load_projects,
            load_project,
            load_tree,
            reloads: 0,
            tree_sync: TreeSync::Idle,
            subscriptions: HashMap::new(),
            history: NavHistory::new(root_history_entry()),
            palette: None,
            palette_dialog: None,
            focus_handle: OnceCell::new(),
            focus_restore: OnceCell::new(),
            escape_window: OnceCell::new(),
            escape_arbiter: OnceCell::new(),
            db_watch_state: DbWatchState::default(),
            window_activation_sub: OnceCell::new(),
            db_watch_task: None,
        };
        let key_bindings = studio_key_bindings(cx);
        cx.bind_keys(key_bindings);
        studio.reload_projects(cx);
        studio
    }

    /// Studio 启动后在后台把随包的 `forge` 与 `ast-grep` 顺序落位到 forge 根；
    /// 首屏不等待该 Task，任何落位结果都不改变界面状态，失败只进诊断。
    fn spawn_bundled_bin_placement(&self, cx: &mut Context<Self>) {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let forge_source = forge_cli_sibling(exe.parent().unwrap_or(&exe));
        let ast_grep_source = ast_grep_bundled_source(&exe);
        let forge_home = self.forge_root.clone();
        cx.background_spawn(async move {
            if let Err(error) = place_forge_cli(&forge_source, &forge_home) {
                report_placement_failure(stderr_diag_sink(), &error);
            }
            if let Err(error) = place_ast_grep(&ast_grep_source, &forge_home) {
                report_placement_failure(stderr_diag_sink(), &error);
            }
        })
        .detach();
    }

    /// 壳级计数只在写径失效或项目切换后重读一次（无定时器、无周期刷新）；
    /// 首屏经此处按需读一次，同一返回体按项目粒度拆 key 入缓存。
    pub fn reload_counts(&mut self, cx: &mut Context<Self>) {
        self.reloads += 1;
        let load = Arc::clone(&self.load_counts);
        let reader = Arc::clone(&self.reader);
        let home = self.forge_root.clone();
        let task = cx.background_spawn(async move { load(&home, reader) });
        cx.spawn(async move |this, cx| {
            let load = task.await;
            this.update(cx, |studio, cx| {
                studio.counts = load.counts;
                for (project_key, counts) in load.projects {
                    studio.status_cache.finish(&project_key, counts);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 写径回调：内核写径完成后由写侧上报失效令牌。有当前项目时按
    /// (ShellStatus, 项目 key) 精确失效并恰重读一次该项目；在途或 300 ms
    /// 窗口内的失效合并进既已排定的那一次重读，不另起。
    /// 面包屑回填（里程碑页 `M{seq} · 标题`）只登记标签，不触发重读。
    pub fn invalidate(&mut self, status: ShellStatus, cx: &mut Context<Self>) {
        match status {
            ShellStatus::Crumb { id, label } => {
                self.milestone_crumb_labels.insert(id, label);
                cx.notify();
            }
            ShellStatus::BugCard { bug_id } => {
                crate::read_cache::NodeSnapshotCache::invalidate_all(cx);
                self.invalidate_shell_counts(cx);
                self.invalidate_bug_views(&bug_id, cx);
            }
            ShellStatus::SpecDetailCard { slug } => {
                crate::read_cache::NodeSnapshotCache::invalidate_spec(cx, &slug);
                self.invalidate_shell_counts(cx);
                self.invalidate_spec_views(&slug, cx);
            }
            ShellStatus::Pending | ShellStatus::Workers => {
                if matches!(status, ShellStatus::Pending) {
                    crate::read_cache::NodeSnapshotCache::invalidate_all(cx);
                }
                self.invalidate_shell_counts(cx);
            }
            ShellStatus::SelectAgent(agent) => {
                self.selected_agent = Some(agent);
            }
            ShellStatus::ForgeCliChanged => self.invalidate_forge_cli_views(cx),
        }
    }

    #[must_use]
    pub fn selected_agent(&self) -> Option<&str> {
        self.selected_agent.as_deref()
    }

    fn active_cursor_scope(&self, cx: &App) -> Option<PageCursorScope> {
        let project_key = self.project_key.as_ref()?.clone();
        match self.current {
            PageId::Overview => Some(PageCursorScope::Overview { project_key }),
            PageId::Ledger => Some(PageCursorScope::Ledger { project_key }),
            PageId::SpecDetail => {
                let view = self.views.get(&PageId::SpecDetail)?;
                let page = view
                    .clone()
                    .downcast::<crate::pages::project::spec_detail::SpecDetailPage>()
                    .ok()?;
                let slug = page.read(cx).current_slug()?.to_owned();
                Some(PageCursorScope::SpecDetail { project_key, slug })
            }
            PageId::RoadmapXray => {
                let view = self.views.get(&PageId::RoadmapXray)?;
                let page = view
                    .clone()
                    .downcast::<crate::pages::project::roadmap_xray::RoadmapXrayPage>()
                    .ok()?;
                let roadmap_slug = page.read(cx).current_roadmap().to_owned();
                if roadmap_slug.is_empty() {
                    return None;
                }
                Some(PageCursorScope::RoadmapXray {
                    project_key,
                    roadmap_slug,
                })
            }
            _ => None,
        }
    }

    pub fn refresh_active_page(&mut self, cx: &mut Context<Self>) {
        self.invalidate_shell_counts(cx);
        match self.current {
            PageId::Overview => {
                if let Some(view) = self.views.get(&PageId::Overview)
                    && let Ok(page) = view
                        .clone()
                        .downcast::<crate::pages::project::overview::OverviewPage>()
                {
                    page.update(cx, |page, cx| {
                        page.reload_overview(cx);
                        page.reload_decisions(cx);
                        page.reload_specs(cx);
                        page.reload_bugs(cx);
                        page.reload_schedule(cx);
                        page.reload_active(cx);
                    });
                }
            }
            PageId::SpecDetail => {
                if let Some(view) = self.views.get(&PageId::SpecDetail)
                    && let Ok(page) = view
                        .clone()
                        .downcast::<crate::pages::project::spec_detail::SpecDetailPage>()
                {
                    page.update(
                        cx,
                        crate::pages::project::spec_detail::SpecDetailPage::reload,
                    );
                }
            }
            PageId::Ledger => {
                if let Some(view) = self.views.get(&PageId::Ledger)
                    && let Ok(page) = view
                        .clone()
                        .downcast::<crate::pages::project::ledger::LedgerPage>()
                {
                    page.update(cx, crate::pages::project::ledger::LedgerPage::reload);
                }
            }
            PageId::RoadmapXray => {
                if let Some(view) = self.views.get(&PageId::RoadmapXray)
                    && let Ok(page) =
                        view.clone()
                            .downcast::<crate::pages::project::roadmap_xray::RoadmapXrayPage>()
                {
                    page.update(cx, |page, cx| {
                        page.reload_tree(cx);
                        page.reload_graph(cx);
                    });
                }
            }
            PageId::Integration | PageId::Mcp | PageId::Hooks => {
                self.invalidate_forge_cli_views(cx);
            }
            _ => {}
        }
    }

    pub fn start_db_watch(&mut self, cx: &mut Context<Self>) {
        self.db_watch_task = Some(db_watch::spawn_global_db_watch(cx));
    }

    /// 窗口激活时按需执行一次两级过滤探测。
    fn ensure_window_activation_watch(&self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.window_activation_sub.get_or_init(|| {
            cx.observe_window_activation(window, |studio, window, cx| {
                if window.is_window_active() {
                    studio.poll_db_once(true, cx);
                }
            })
        });
    }

    fn poll_db_once(&mut self, window_active: bool, cx: &mut Context<Self>) {
        if !window_active || self.db_watch_state.in_flight {
            return;
        }
        let Some(scope) = self.active_cursor_scope(cx) else {
            return;
        };
        self.db_watch_state.in_flight = true;
        let reader = Arc::clone(&self.reader);
        let prev_version = self.db_watch_state.last_data_version;
        let prev_scope = self.db_watch_state.last_scope.clone();
        let prev_cursor = self.db_watch_state.last_cursor.clone();
        let task =
            cx.background_executor()
                .spawn_with_priority(gpui_kit::Priority::Low, async move {
                    let version = reader.data_version().ok()?;
                    let same_scope = prev_scope.as_ref() == Some(&scope);
                    if prev_version == Some(version) && same_scope {
                        return Some(DbPollOutcome {
                            version,
                            scope,
                            cursor_check: None,
                        });
                    }
                    let cursor = reader.page_cursor(&scope).ok()?;
                    let changed =
                        same_scope && prev_cursor.as_ref().is_some_and(|prev| prev != &cursor);
                    Some(DbPollOutcome {
                        version,
                        scope,
                        cursor_check: Some((cursor, changed)),
                    })
                });
        cx.spawn(async move |studio, cx| {
            let outcome = task.await;
            let _ = studio.update(cx, |studio, cx| {
                studio.apply_db_poll_outcome(outcome, cx);
            });
        })
        .detach();
    }

    fn apply_db_poll_outcome(&mut self, outcome: Option<DbPollOutcome>, cx: &mut Context<Self>) {
        self.db_watch_state.in_flight = false;
        let Some(DbPollOutcome {
            version,
            scope,
            cursor_check,
        }) = outcome
        else {
            return;
        };
        self.db_watch_state.last_data_version = Some(version);
        let Some((cursor, changed)) = cursor_check else {
            return;
        };
        self.db_watch_state.last_scope = Some(scope);
        self.db_watch_state.last_cursor = Some(cursor);
        if changed {
            self.refresh_active_page(cx);
        }
    }

    fn invalidate_shell_counts(&mut self, cx: &mut Context<Self>) {
        match self.project_key.clone() {
            Some(key) => {
                self.status_cache.invalidate(&key);
                self.ensure_project_counts(&key, cx);
                self.reload_tree(cx);
            }
            None => self.reload_counts(cx),
        }
    }

    fn invalidate_bug_views(&self, bug_id: &str, cx: &mut Context<Self>) {
        if let Some(view) = self.views.get(&PageId::Ledger)
            && let Ok(page) = view
                .clone()
                .downcast::<crate::pages::project::ledger::LedgerPage>()
        {
            page.update(cx, |page, cx| page.invalidate_bug(bug_id, cx));
        }
        if let Some(view) = self.views.get(&PageId::Overview)
            && let Ok(page) = view
                .clone()
                .downcast::<crate::pages::project::overview::OverviewPage>()
        {
            page.update(cx, |page, cx| page.invalidate_bug(bug_id, cx));
        }
        if let Some(view) = self.views.get(&PageId::SpecDetail)
            && let Ok(page) = view
                .clone()
                .downcast::<crate::pages::project::spec_detail::SpecDetailPage>()
        {
            page.update(cx, |page, cx| page.invalidate_bug(bug_id, cx));
        }
    }

    fn invalidate_forge_cli_views(&self, cx: &mut Context<Self>) {
        if let Some(view) = self.views.get(&PageId::Integration)
            && let Ok(page) = view
                .clone()
                .downcast::<crate::integration_page::IntegrationPage>()
        {
            page.update(
                cx,
                crate::integration_page::IntegrationPage::rescan_after_forge_cli_change,
            );
        }
        if let Some(view) = self.views.get(&PageId::Mcp)
            && let Ok(page) = view.clone().downcast::<crate::mcp_page::McpPage>()
        {
            page.update(cx, crate::mcp_page::McpPage::reload_views);
        }
        if let Some(view) = self.views.get(&PageId::Hooks)
            && let Ok(page) = view.clone().downcast::<crate::hooks_page::HooksPage>()
        {
            page.update(cx, crate::hooks_page::HooksPage::reload_hook_views);
        }
    }

    fn invalidate_spec_views(&self, slug: &str, cx: &mut Context<Self>) {
        if let Some(view) = self.views.get(&PageId::SpecDetail)
            && let Ok(page) = view
                .clone()
                .downcast::<crate::pages::project::spec_detail::SpecDetailPage>()
        {
            page.update(cx, |page, cx| page.invalidate_spec(slug, cx));
        }
        if self.current != PageId::Overview
            && let Some(view) = self.views.get(&PageId::Overview)
            && let Ok(page) = view
                .clone()
                .downcast::<crate::pages::project::overview::OverviewPage>()
        {
            page.update(cx, |page, cx| {
                page.reload_decisions(cx);
                page.reload_specs(cx);
                page.reload_overview(cx);
            });
        }
    }

    /// 事件驱动的单项目重读：命中或在途不重读（在途读即合并的那一次），
    /// 未命中恰读一次，完成后按旧值增量校正聚合计数。
    fn ensure_project_counts(&mut self, project_key: &str, cx: &mut Context<Self>) {
        let key = project_key.to_owned();
        match self.status_cache.lookup(&key) {
            Lookup::Hit(_) | Lookup::InFlight => {}
            Lookup::Miss => {
                let previous = self
                    .status_cache
                    .begin(&key)
                    .map_or(0, |counts| counts.pending);
                self.reloads += 1;
                let load = Arc::clone(&self.load_project);
                let reader = Arc::clone(&self.reader);
                let bg_key = key.clone();
                let task = cx.background_spawn(async move { load(&reader, &bg_key) });
                cx.spawn(async move |this, cx| {
                    let counts = task.await;
                    this.update(cx, |studio, cx| {
                        studio.apply_project_counts(&key, previous, counts);
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
        }
    }

    fn apply_project_counts(
        &mut self,
        project_key: &str,
        previous_pending: u64,
        counts: ProjectCounts,
    ) {
        self.status_cache.finish(&project_key.to_owned(), counts);
        if let Some(row) = self.projects.iter_mut().find(|row| row.key == project_key) {
            row.pending = counts.pending;
            row.bugs = counts.open_bugs;
            row.running = counts.running_workers;
        }
        self.counts.pending = self
            .counts
            .pending
            .saturating_sub(previous_pending)
            .saturating_add(counts.pending);
    }

    /// 项目切换清单读入口：弹层打开时按需读一次，无定时器、无周期刷新。
    pub fn reload_projects(&mut self, cx: &mut Context<Self>) {
        let load = Arc::clone(&self.load_projects);
        let reader = Arc::clone(&self.reader);
        let home = self.forge_root.clone();
        let task = cx.background_spawn(async move { load(&home, reader) });
        cx.spawn(async move |this, cx| {
            let projects = task.await;
            this.update(cx, |studio, cx| {
                studio.projects = projects;
                studio.refresh_palette(cx);
                studio.select_first_project_if_unset(cx);
                // 清单空时无人承担首读，在此读一次；非空则由
                // select_project_default 的重读承担，聚合计数启动恰读一次。
                if studio.project_key.is_none() {
                    studio.reload_counts(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 启动无选中项目时默认选中清单第一个并触发概览加载（复用
    /// switch_project 的重置路径，但项目清单刚装载，不再重读清单）。
    fn select_first_project_if_unset(&mut self, cx: &mut Context<Self>) {
        if self.project_key.is_some() {
            return;
        }
        let Some(first) = self.projects.first() else {
            return;
        };
        let key = first.key.clone();
        self.select_project_default(&key, cx);
    }

    /// 壳层持有的左树实体（跨页共享；集成测试按实体身份断言不重建）。
    #[must_use]
    pub fn rail(&self) -> Option<Entity<TreeRailState>> {
        self.rail.clone()
    }

    /// 惰性创建左树实体：行点击与读失败重试回调在此装配一次，
    /// 项目切换只换模型不重建实体（折叠 / 展开集合跨页、跨项目保持）。
    fn ensure_rail(&mut self, cx: &mut Context<Self>) -> Entity<TreeRailState> {
        if let Some(rail) = &self.rail {
            return rail.clone();
        }
        let studio = cx.entity().downgrade();
        let click_studio = studio.clone();
        let on_row_click: RowClickHandler = Rc::new(move |key, _, cx| {
            let target = nav_target(key);
            click_studio
                .update(cx, |studio, cx| {
                    studio.navigate(target, None);
                    cx.notify();
                })
                .ok();
        });
        let on_retry: RailRetryHandler = Rc::new(move |_, cx| {
            studio.update(cx, Studio::reload_tree).ok();
        });
        let rail = cx.new(|cx| {
            TreeRailState::new(TreeRailModel::default(), on_row_click, cx).on_retry(on_retry)
        });
        let collapsed = self.left_tree_collapsed;
        rail.update(cx, |rail, cx| rail.set_collapsed(collapsed, cx));
        self.rail = Some(rail.clone());
        rail
    }

    pub fn reload_tree(&mut self, cx: &mut Context<Self>) {
        if self.rail.is_none() {
            return;
        }
        let Some(project_key) = self.project_key.clone() else {
            return;
        };
        self.tree_request += 1;
        let request = self.tree_request;
        let load = Arc::clone(&self.load_tree);
        let reader = Arc::clone(&cx.global::<crate::studio_read::StudioReaderHandle>().0);
        let task = cx.background_spawn(async move {
            let model = load(&reader, &project_key).unwrap_or_else(|_| TreeRailModel {
                read_failed: true,
                ..TreeRailModel::default()
            });
            (project_key, model)
        });
        cx.spawn(async move |studio, cx| {
            let (project_key, model) = task.await;
            studio
                .update(cx, |studio, cx| {
                    studio.apply_tree_result(request, &project_key, model, cx);
                })
                .ok();
        })
        .detach();
    }

    fn apply_tree_result(
        &mut self,
        request: u64,
        project_key: &str,
        model: TreeRailModel,
        cx: &mut Context<Self>,
    ) {
        if self.tree_request != request || self.project_key() != Some(project_key) {
            return;
        }
        let rail = self.ensure_rail(cx);
        rail.update(cx, |rail, cx| rail.set_model(model, cx));
        self.tree_sync = TreeSync::Pending;
        self.refresh_palette(cx);
        cx.notify();
    }

    fn reset_project_tree(&mut self, project_key: &str, cx: &mut Context<Self>) {
        self.project_key = Some(project_key.to_owned());
        self.tree_request += 1;
        let rail = self.ensure_rail(cx);
        rail.update(cx, |rail, cx| rail.set_model(TreeRailModel::default(), cx));
        self.refresh_palette(cx);
    }

    /// 首个项目的默认选中：与 `switch_project` 同一重置语义（清视图、回概览、
    /// 重读壳计数），但不重读项目清单；查看口径一律回「生效」。
    fn select_project_default(&mut self, project_key: &str, cx: &mut Context<Self>) {
        self.reset_project_tree(project_key, cx);
        self.views.clear();
        self.header_actions.clear();
        self.subscriptions.clear();
        self.nav_stack.clear();
        self.milestone_crumb_labels.clear();
        self.tree_sync = TreeSync::Pending;
        let in_capability = PAGES
            .iter()
            .any(|entry| entry.meta.id == self.current && entry.meta.group == PageGroup::Main);
        let target_page = if in_capability {
            self.current
        } else {
            PAGES[0].meta.id
        };
        self.goto_page(target_page, None, None);
        self.reset_history();
        let rail = self.ensure_rail(cx);
        rail.update(cx, |rail, cx| {
            rail.set_selected(Some(TreeRowKey::Overview), cx);
        });
        self.reload_tree(cx);
        self.reload_counts(cx);
    }

    /// 项目切换 = 重建即重置：清空已挂载视图、重置各页 state、面包屑回「概览」。
    pub fn switch_project(&mut self, project_key: &str, cx: &mut Context<Self>) {
        crate::read_cache::NodeSnapshotCache::invalidate_all(cx);
        self.select_project_default(project_key, cx);
        self.reload_projects(cx);
        cx.notify();
    }

    /// toast 跳转专用入口：落到目标项目的发起页。清旧项目视图与导航栈、
    /// 重读壳计数；不重读项目清单、不回概览、不 park 概览 seed，
    /// 查看口径停在「项目级」（switch_project 回落「生效」之外的唯一例外）。
    pub fn jump_for_toast(&mut self, project_key: &str, page: PageId, cx: &mut Context<Self>) {
        crate::read_cache::NodeSnapshotCache::invalidate_all(cx);
        self.reset_project_tree(project_key, cx);
        self.views.clear();
        self.header_actions.clear();
        self.subscriptions.clear();
        self.nav_stack.clear();
        self.milestone_crumb_labels.clear();
        self.tree_sync = TreeSync::Pending;
        self.goto_page(page, None, None);
        self.reset_history();
        let rail = self.ensure_rail(cx);
        let selected = tree_key_for_state(page, &self.nav_stack, rail.read(cx).model());
        rail.update(cx, |rail, cx| rail.set_selected(selected, cx));
        self.reload_tree(cx);
        self.reload_counts(cx);
        cx.notify();
    }

    #[must_use]
    pub fn project_key(&self) -> Option<&str> {
        self.project_key.as_deref()
    }

    #[must_use]
    pub fn projects(&self) -> &[ProjectRow] {
        &self.projects
    }

    #[must_use]
    pub fn reload_count(&self) -> u64 {
        self.reloads
    }

    #[must_use]
    pub fn counts(&self) -> ShellCounts {
        self.counts
    }

    #[must_use]
    pub fn current_page(&self) -> PageId {
        self.current
    }

    #[must_use]
    pub fn nav_collapsed(&self) -> bool {
        self.nav_collapsed
    }

    #[must_use]
    pub fn left_tree_collapsed(&self) -> bool {
        self.left_tree_collapsed
    }

    #[must_use]
    pub fn right_drawer_collapsed(&self) -> bool {
        self.right_drawer_collapsed
    }

    pub fn toggle_left_tree(&mut self, cx: &mut Context<Self>) {
        self.left_tree_collapsed = !self.left_tree_collapsed;
        let collapsed = self.left_tree_collapsed;
        if let Some(rail) = &self.rail {
            rail.update(cx, |rail, cx| rail.set_collapsed(collapsed, cx));
        }
        cx.notify();
    }

    pub fn toggle_right_drawer(&mut self, cx: &mut Context<Self>) {
        self.right_drawer_collapsed = !self.right_drawer_collapsed;
        cx.notify();
    }

    #[must_use]
    pub fn sidebar_width(&self) -> f32 {
        if self.nav_collapsed {
            SIDEBAR_COLLAPSED_WIDTH
        } else {
            self.sidebar_width
        }
    }

    /// 右栏信息栏当前宽（Studio 持有，跨页保持）。
    #[must_use]
    pub fn inspector_width(&self) -> f32 {
        self.inspector_width
    }

    /// 右栏左缘拖宽：钳 [INSPECTOR_MIN_WIDTH, INSPECTOR_MAX_WIDTH]。
    pub fn drag_inspector_width(&mut self, width: f32, cx: &mut Context<Self>) {
        let clamped = width.clamp(INSPECTOR_MIN_WIDTH, INSPECTOR_MAX_WIDTH);
        if (self.inspector_width - clamped).abs() > f32::EPSILON {
            self.inspector_width = clamped;
            cx.notify();
        }
    }

    #[must_use]
    pub fn page_view(&self, page: PageId) -> Option<AnyView> {
        self.views.get(&page).cloned()
    }

    #[must_use]
    pub fn nav_stack(&self) -> &[NavTarget] {
        &self.nav_stack
    }

    /// 里程碑页回填的面包屑标签（里程碑 id → `M{seq} · 标题`）。
    #[must_use]
    pub fn milestone_crumb_labels(&self) -> &HashMap<String, String> {
        &self.milestone_crumb_labels
    }

    /// 图标栏点击的同义入口：切换当前页（不记导航栈）。
    /// 顶级导航跳转清栈：面包屑只反映当前页，不残留上一页路径。
    pub fn open_page(&mut self, page: PageId) {
        self.nav_stack.clear();
        self.tree_sync = TreeSync::Pending;
        self.goto_page(page, None, None);
        self.record_history();
    }

    #[must_use]
    pub fn palette_open(&self) -> bool {
        self.palette.is_some()
    }

    #[must_use]
    pub fn palette_focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        self.palette
            .as_ref()
            .map(|session| session.state.read(cx).focus_handle(cx))
    }

    fn focus_page_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let project_page = matches!(
            self.current_page(),
            PageId::Overview | PageId::RoadmapXray | PageId::SpecDetail
        );
        let (view, focus_search): (Option<AnyView>, FocusSearchFn) = if project_page {
            (self.rail().map(Entity::into), focus_tree_rail_search)
        } else {
            let focus_search = match self.current_page() {
                PageId::Skills => focus_skills_search,
                PageId::Experts => focus_experts_search,
                PageId::Integration => focus_integration_search,
                PageId::Ledger => focus_ledger_search,
                _ => return,
            };
            (self.page_view(self.current_page()), focus_search)
        };
        if let Some(view) = view {
            focus_search(view, window, cx);
        }
    }

    fn escape_interceptor(
        studio: WeakEntity<Self>,
    ) -> impl FnMut(&KeystrokeEvent, &mut Window, &mut App) + 'static {
        move |event, window, cx| {
            if event.keystroke.key != "escape"
                || event.keystroke.modifiers.number_of_modifiers() != 0
            {
                return;
            }
            let Some(studio) = studio.upgrade() else {
                return;
            };
            let owns_window = studio
                .read(cx)
                .escape_window
                .get()
                .is_some_and(|handle| *handle == window.window_handle());
            if !owns_window {
                return;
            }
            let (owner, right_drawer_open) = studio.read(cx).escape_facts();
            let verdict = Self::arbitrate_escape(owner, right_drawer_open, window, cx);
            if let EscapeVerdict::Exited(layer) = verdict {
                cx.stop_propagation();
                defer_escape_exit(layer, &studio, window, cx);
            }
        }
    }

    fn current_view_id(&self) -> Option<EntityId> {
        self.views.get(&self.current).map(AnyView::entity_id)
    }

    fn escape_facts(&self) -> (Option<EntityId>, bool) {
        (
            self.current_view_id(),
            matches!(self.current, PageId::Overview | PageId::SpecDetail)
                && !self.right_drawer_collapsed,
        )
    }

    fn arbitrate_escape(
        owner: Option<EntityId>,
        right_drawer_open: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> EscapeVerdict {
        for layer in ESCAPE_LAYERS {
            if EscapeExits::has_active(layer, owner, cx) {
                return EscapeVerdict::Exited(layer);
            }
            let verdict = match layer {
                EscapeLayer::Dialog => {
                    if crate::common::dialog_stack::has_back(cx) && window.has_active_dialog(cx) {
                        EscapeVerdict::Exited(layer)
                    } else if window.has_active_dialog(cx) {
                        EscapeVerdict::Delegated
                    } else {
                        EscapeVerdict::Idle
                    }
                }
                EscapeLayer::Popover => {
                    if gpui_kit::component::GlobalState::is_in_deferred_context(cx) {
                        EscapeVerdict::Delegated
                    } else {
                        EscapeVerdict::Idle
                    }
                }
                EscapeLayer::Input => {
                    if window.has_focused_input(cx) {
                        EscapeVerdict::Exited(layer)
                    } else {
                        EscapeVerdict::Idle
                    }
                }
                EscapeLayer::RightDrawer => {
                    if right_drawer_open {
                        EscapeVerdict::Exited(layer)
                    } else {
                        EscapeVerdict::Idle
                    }
                }
                EscapeLayer::Edit | EscapeLayer::Filter => EscapeVerdict::Idle,
            };
            if verdict != EscapeVerdict::Idle {
                return verdict;
            }
        }
        EscapeVerdict::Idle
    }

    fn exit_escape_layer(
        &mut self,
        layer: EscapeLayer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match layer {
            EscapeLayer::Dialog => {
                crate::common::dialog_stack::try_pop(window, cx);
            }
            EscapeLayer::Input => window.blur(cx),
            EscapeLayer::RightDrawer => self.toggle_right_drawer(cx),
            EscapeLayer::Popover | EscapeLayer::Edit | EscapeLayer::Filter => {}
        }
    }

    fn has_unsaved_capability_edit(cx: &App) -> bool {
        EscapeExits::live(EscapeLayer::Edit, cx)
            .iter()
            .any(|exit| (exit.dirty.as_ref().unwrap_or(&exit.active))(cx))
    }

    fn discard_capability_edit(window: &mut Window, cx: &mut App) {
        EscapeExits::fire_all(EscapeLayer::Edit, window, cx);
    }

    fn exit_dirty_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.with_unsaved_guard(window, cx, Box::new(|_, _| {}));
    }

    /// 持焦元素随页面切换或编辑器退出被卸载后，焦点落到最近的存活祖先，
    /// 否则按键分发只剩窗口根节点，壳级键位全部失效。
    fn restore_focus_after_focus_lost(window: &mut Window, cx: &mut Context<Self>) {
        if let Some(target) = window.focus_lost_restore_target(cx) {
            window.focus(&target, cx);
        }
    }

    pub fn can_go(&self, direction: NavDirection) -> bool {
        match direction {
            NavDirection::Back => self.history.can_back(),
            NavDirection::Forward => self.history.can_forward(),
        }
    }

    pub fn navigate_history(
        &mut self,
        direction: NavDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.history_target(direction) else {
            return;
        };
        self.with_unsaved_guard(
            window,
            cx,
            Box::new(move |studio, cx| {
                studio.step_history(direction, target);
                cx.notify();
            }),
        );
    }

    fn history_target(&self, direction: NavDirection) -> Option<HistoryEntry> {
        let mut ahead = self.history.clone();
        direction.step(&mut ahead).then(|| ahead.current().clone())
    }

    fn step_history(&mut self, direction: NavDirection, target: HistoryEntry) {
        direction.step(&mut self.history);
        self.nav_stack = target.nav_stack;
        self.tree_sync = TreeSync::Pending;
        let nav = self.nav_stack.last().cloned();
        self.goto_page(target.page, nav, target.selection);
    }

    fn with_unsaved_guard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        resume: HistoryResume,
    ) {
        if !Self::has_unsaved_capability_edit(cx) {
            Self::discard_capability_edit(window, cx);
            resume(self, cx);
            return;
        }
        let studio = cx.entity().downgrade();
        let resume = RefCell::new(Some(resume));
        widgets::open_unsaved_guard_dialog(
            window,
            cx,
            Rc::new(move |window, cx| {
                let _ = studio.upgrade().map(|studio| {
                    studio.update(cx, |studio, cx| {
                        studio.discard_then_resume(window, &resume, cx);
                    });
                });
            }),
        );
    }

    fn discard_then_resume(
        &mut self,
        window: &mut Window,
        resume: &RefCell<Option<HistoryResume>>,
        cx: &mut Context<Self>,
    ) {
        Self::discard_capability_edit(window, cx);
        if let Some(resume) = resume.borrow_mut().take() {
            resume(self, cx);
        }
    }

    fn history_entry(&self) -> HistoryEntry {
        HistoryEntry {
            page: self.current,
            nav_stack: self.nav_stack.clone(),
            selection: self
                .pending_seed
                .as_ref()
                .filter(|(page, _)| *page == self.current)
                .and_then(|(_, seed)| seed.selection.clone()),
        }
    }

    fn record_history(&mut self) {
        let entry = self.history_entry();
        self.history.push(entry);
    }

    fn reset_history(&mut self) {
        let entry = self.history_entry();
        self.history = NavHistory::new(entry);
    }

    fn palette_entries(&self, cx: &App) -> Vec<command_palette::PaletteEntry> {
        let rail = self.rail.as_ref().map(|rail| rail.read(cx).model());
        command_palette::index(self.projects(), self.project_key(), rail)
    }

    fn refresh_palette(&self, cx: &App) {
        if let Some(session) = &self.palette {
            session.replace_entries(self.palette_entries(cx));
        }
    }

    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = self.palette.as_ref().map(|session| session.state.clone()) {
            state.update(cx, |state, cx| state.focus(window, cx));
            return;
        }
        let entries = self.palette_entries(cx);
        let session = PaletteSession::new(window, cx, entries);
        let studio = cx.entity().downgrade();
        let state = session.state.clone();
        let entries = Rc::clone(&session.entries);
        self.palette_dialog = Some(window.open_dialog(cx, move |dialog, _, cx| {
            let snapshot = Rc::clone(&entries.borrow());
            dialog
                .w(px(560.))
                .title("快速跳转")
                .keyboard(true)
                .overlay(true)
                .margin_top(px(80.))
                .child(command_palette::command(&state, &snapshot, &studio, cx))
        }));
        self.palette = Some(session);
        cx.notify();
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.palette_dialog.take() else {
            return;
        };
        self.palette = None;
        window.close_dialog_by_id(dialog, cx);
        cx.notify();
    }

    fn confirm_palette(
        &mut self,
        entries: &Rc<[command_palette::PaletteEntry]>,
        target: PaletteTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .palette
            .as_ref()
            .is_some_and(|session| session.has_entries(entries))
        {
            return;
        }
        self.close_palette(window, cx);
        self.jump_from_palette(target, window, cx);
    }

    fn jump_from_palette(
        &mut self,
        target: PaletteTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            PaletteTarget::Project(key) => self.guarded_switch_project(key, window, cx),
            PaletteTarget::Nav(nav) => self.guarded_navigate(nav, None, window, cx),
        }
    }

    fn guarded_open_page(&mut self, page: PageId, window: &mut Window, cx: &mut Context<Self>) {
        if page == self.current {
            return;
        }
        if !Self::has_unsaved_capability_edit(cx) {
            Self::discard_capability_edit(window, cx);
            self.open_page(page);
            cx.notify();
            return;
        }
        let studio = cx.entity().downgrade();
        widgets::open_unsaved_guard_dialog(
            window,
            cx,
            Rc::new(move |window, cx| {
                let _ = studio.upgrade().map(|studio| {
                    studio.update(cx, |studio, cx| {
                        Studio::discard_capability_edit(window, cx);
                        studio.open_page(page);
                        cx.notify();
                    });
                });
            }),
        );
    }

    fn guarded_switch_project(
        &mut self,
        project_key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !Self::has_unsaved_capability_edit(cx) {
            Self::discard_capability_edit(window, cx);
            self.switch_project(&project_key, cx);
            return;
        }
        let studio = cx.entity().downgrade();
        widgets::open_unsaved_guard_dialog(
            window,
            cx,
            Rc::new(move |window, cx| {
                let project_key = project_key.clone();
                let _ = studio.upgrade().map(|studio| {
                    studio.update(cx, |studio, cx| {
                        Studio::discard_capability_edit(window, cx);
                        studio.switch_project(&project_key, cx);
                    });
                });
            }),
        );
    }

    fn guarded_jump_back(&mut self, depth: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !Self::has_unsaved_capability_edit(cx) {
            Self::discard_capability_edit(window, cx);
            self.jump_back(depth, cx);
            return;
        }
        let studio = cx.entity().downgrade();
        widgets::open_unsaved_guard_dialog(
            window,
            cx,
            Rc::new(move |window, cx| {
                let _ = studio.upgrade().map(|studio| {
                    studio.update(cx, |studio, cx| {
                        Studio::discard_capability_edit(window, cx);
                        studio.jump_back(depth, cx);
                    });
                });
            }),
        );
    }

    fn guarded_navigate(
        &mut self,
        target: NavTarget,
        selection: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !Self::has_unsaved_capability_edit(cx) {
            Self::discard_capability_edit(window, cx);
            self.navigate(target, selection);
            cx.notify();
            return;
        }
        let studio = cx.entity().downgrade();
        widgets::open_unsaved_guard_dialog(
            window,
            cx,
            Rc::new(move |window, cx| {
                let target = target.clone();
                let selection = selection.clone();
                let _ = studio.upgrade().map(|studio| {
                    studio.update(cx, |studio, cx| {
                        Studio::discard_capability_edit(window, cx);
                        studio.navigate(target, selection);
                        cx.notify();
                    });
                });
            }),
        );
    }

    /// 切页统一出口：所有改 `current` 的入口都经此落笔， park 同页 seed。
    /// Root cause: open_page 等入口只改 current 不 park seed，Agent 页首访
    /// 经 view() 以 `PageSeed::default()` 挂载，页面与壳状态分叉。
    fn goto_page(&mut self, page: PageId, nav: Option<NavTarget>, selection: Option<String>) {
        if self.page_readonly == PageReadonly::Skills
            && self.current == PageId::Skills
            && page != PageId::Skills
        {
            self.views.remove(&PageId::Skills);
            self.header_actions.remove(&PageId::Skills);
            self.subscriptions.remove(&PageId::Skills);
        }
        self.page_readonly = if crate::pages::readonly_skill(nav.as_ref()).is_some() {
            PageReadonly::Skills
        } else {
            PageReadonly::No
        };
        self.current = page;
        self.pending_seed = Some((page, self.current_seed(nav, selection)));
    }

    /// 当前项目行（项目清单投影）。
    fn current_project_row(&self) -> Option<&ProjectRow> {
        let key = self.project_key.as_deref()?;
        self.projects.iter().find(|row| row.key == key)
    }

    /// 壳状态 → 页面种子：口径、项目根与清单快照随导航一并下发。
    fn current_seed(&self, nav: Option<NavTarget>, selection: Option<String>) -> PageSeed {
        let row = self.current_project_row();
        let readonly_skill = crate::pages::readonly_skill(nav.as_ref());
        PageSeed {
            project_key: self.project_key.clone(),
            project_name: row.map(|row| row.title.clone()),
            project_root: row
                .map(|row| PathBuf::from(&row.path))
                .filter(|root| !root.as_os_str().is_empty()),
            projects: self.projects.clone(),
            nav,
            readonly_skill,
            selection,
            selected_agent: self.selected_agent.clone(),
            rail: None,
        }
    }

    pub fn navigate(&mut self, target: NavTarget, selection: Option<String>) {
        let page = page_of_nav(&target);
        push_nav(&mut self.nav_stack, target.clone());
        self.tree_sync = TreeSync::Pending;
        self.goto_page(page, Some(target), selection);
        self.record_history();
    }

    fn view(&mut self, page: PageId, window: &mut Window, cx: &mut Context<Self>) -> AnyView {
        let seed = match &self.pending_seed {
            Some((target, _)) if *target == page => self.pending_seed.take().map(|(_, seed)| seed),
            _ => None,
        };
        if seed.is_some() {
            self.views.remove(&page);
            self.header_actions.remove(&page);
            self.subscriptions.remove(&page);
        }
        if let Some(view) = self.views.get(&page) {
            return view.clone();
        }
        let Some(entry) = PAGES.iter().find(|entry| entry.meta.id == page) else {
            unreachable!("page is registered")
        };
        // 无 pending seed 的重建（项目切换清视图、首帧挂载）按当前选中装配种子：
        // 页面挂载读径读「当前 project_key」，选中即装载，不需再点页面行。
        let mut seed = seed.unwrap_or_else(|| self.current_seed(None, None));
        seed.rail = self.rail.as_ref().map(Entity::downgrade);
        let mount = (entry.build)(window, cx, &seed);
        if let Some(renderer) = mount.header_actions {
            self.header_actions.insert(page, renderer);
        } else {
            self.header_actions.remove(&page);
        }
        self.subscriptions
            .insert(page, [mount.nav_events, mount.shell_status]);
        self.views.insert(page, mount.view.clone());
        mount.view
    }

    /// 拖右缘改宽：收起态（48px）越过展开阈值（SIDEBAR_MIN_WIDTH）即拉宽
    /// 展开并显示菜单文字，拖回阈值之下回收起（裁决 20）。
    /// 收起时起点是 48 宽（getter），展开后沿用 apply_sidebar_width 既有钳制。
    fn drag_sidebar_width(&mut self, dragged: f32) {
        let layout = apply_sidebar_width(dragged);
        self.sidebar_width = layout.width;
        self.nav_collapsed = layout.collapsed;
    }

    fn render_top_bar(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let mono = theme.mono_font_family.clone();
        TitleBar::new()
            .h(px(TOP_BAR_HEIGHT))
            .bg(theme.title_bar)
            .border_color(theme.border)
            .text_color(theme.foreground)
            .child(
                h_flex()
                    .id("topbar")
                    .test_support()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .size(px(20.))
                                    .rounded(px(5.))
                                    .bg(theme.foreground)
                                    .items_center()
                                    .justify_center()
                                    .font_family(mono.clone())
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.background)
                                    .child("F"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Forge Studio"),
                            ),
                    )
                    .child(div().w(px(1.)).h(px(16.)).flex_shrink_0().bg(theme.border))
                    .child(titlebar_control(self.render_project_switch(cx)))
                    .child(titlebar_control(palette_trigger(cx)))
                    .child(titlebar_control(self.render_nav_history(cx)))
                    .child(titlebar_control(self.render_left_tree_toggle(cx)))
                    .child(titlebar_control(self.render_crumbs(window, cx))),
            )
            .child(titlebar_control(self.render_right_drawer_toggle(cx)))
    }

    fn render_nav_history(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        h_flex()
            .items_center()
            .gap(px(2.))
            .flex_shrink_0()
            .child(self.nav_history_button(NavDirection::Back, cx))
            .child(self.nav_history_button(NavDirection::Forward, cx))
    }

    fn nav_history_button(
        &self,
        direction: NavDirection,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        Button::new(direction.button_id())
            .ghost()
            .small()
            .icon(Icon::new(direction.icon()))
            .disabled(!self.can_go(direction))
            .tooltip(format!("{} {}", direction.name(), direction.label()))
            .on_click(cx.listener(move |studio, _, window, cx| {
                studio.navigate_history(direction, window, cx);
            }))
    }

    fn render_left_tree_toggle(&self, cx: &Context<Self>) -> AnyElement {
        let has_left_tree = matches!(
            self.current,
            PageId::Overview | PageId::RoadmapXray | PageId::SpecDetail | PageId::Ledger
        );
        if !has_left_tree {
            return div().into_any_element();
        }
        let left_open = !self.left_tree_collapsed;
        Button::new("toggle-left-tree")
            .ghost()
            .small()
            .icon(Icon::new(IconName::PanelLeft))
            .selected(left_open)
            .tooltip(if left_open {
                "收起项目导航"
            } else {
                "展开项目导航"
            })
            .on_click(cx.listener(|studio, _, _, cx| studio.toggle_left_tree(cx)))
            .into_any_element()
    }

    fn render_right_drawer_toggle(&self, cx: &Context<Self>) -> AnyElement {
        let has_right_drawer = matches!(self.current, PageId::Overview | PageId::SpecDetail);
        if !has_right_drawer {
            return div().into_any_element();
        }
        let right_open = !self.right_drawer_collapsed;
        Button::new("toggle-right-drawer")
            .mr(px(15.))
            .ghost()
            .small()
            .icon(Icon::new(IconName::PanelRight))
            .selected(right_open)
            .tooltip(if right_open {
                "收起信息栏"
            } else {
                "展开信息栏"
            })
            .on_click(cx.listener(|studio, _, _, cx| studio.toggle_right_drawer(cx)))
            .into_any_element()
    }

    /// 项目切换入口（§2.2）：状态点（有待裁决琥珀 / 否则绿）+ 当前项目名等宽 12px + ▾，
    /// 弹层 324（§2.1）——每项目一行名称 / 描述 / 三类 pill，当前项目高亮，
    /// 点击切换并关闭，点外部关闭（gpui-kit Popover overlay_closable 默认真）。
    fn render_project_switch(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let mono = theme.mono_font_family.clone();
        let dot = dot_color(
            self.current_project_row()
                .map_or(DOT_NEUTRAL, |row| project_status_dot(row.pending, row.bugs)),
        );
        let label = self.current_project_label();
        let trigger = Button::new("proj-switch")
            .outline()
            .h(px(26.))
            .rounded_full()
            .child(
                h_flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().size(px(7.)).rounded_full().bg(dot))
                    .child(
                        div()
                            .id("proj-switch-label")
                            .test_support()
                            .font_family(mono.clone())
                            .text_size(px(12.))
                            .test_text(label.clone())
                            .child(label),
                    )
                    .child(Icon::new(IconName::ChevronDown).size_3()),
            );
        let projects = self.projects.clone();
        let current_key = self.project_key.clone();
        let search_input = self.proj_search.clone();
        let studio = cx.entity().downgrade();
        Popover::new("proj-pop")
            .anchor(Anchor::TopLeft)
            .offset(px(6.))
            .trigger(trigger)
            .content(move |_state: &mut PopoverState, _, cx| {
                render_project_popover_body(
                    &projects,
                    current_key.as_deref(),
                    search_input.as_ref(),
                    &studio,
                    cx,
                )
            })
    }

    fn current_project_label(&self) -> String {
        let Some(key) = &self.project_key else {
            return "项目".to_owned();
        };
        self.projects
            .iter()
            .find(|row| &row.key == key)
            .filter(|row| !row.title.is_empty())
            .map_or_else(|| key.clone(), |row| row.title.clone())
    }

    /// 面包屑（§2.3）：导航栈 → 序列，首项恒「概览」；项目切换清栈后回「概览」。
    /// 点击回跳经 `CrumbsBar`（common/widgets）包装的 gpui-kit `Breadcrumb`。
    fn render_crumbs(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement + use<> {
        let labels = self.milestone_crumb_labels.clone();
        let nodes = crumb_nodes(&self.nav_stack, self.current, move |id| {
            labels.get(id).cloned()
        });
        let items = crumbs::crumbs(&nodes);
        let studio = cx.entity().downgrade();
        let window_handle = window.window_handle();
        div()
            .id("crumbs")
            .test_support()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .child(crumbs_bar(cx, &items, move |depth, cx| {
                window_handle
                    .update(cx, |_, window, cx| {
                        let _ = studio.update(cx, |studio, cx| {
                            studio.guarded_jump_back(depth, window, cx);
                        });
                    })
                    .ok();
            }))
    }

    /// 回跳：栈截到目标深度并重放 seed（项目 = 清栈回首页；Agent = 回集成总览）。
    pub fn jump_back(&mut self, depth: usize, cx: &mut Context<Self>) {
        self.tree_sync = TreeSync::Pending;
        if depth == 0 || depth > self.nav_stack.len() {
            self.nav_stack.clear();
            let root = if is_agent_page(self.current) {
                PageId::Integration
            } else {
                PAGES[0].meta.id
            };
            self.goto_page(root, None, None);
            self.record_history();
            cx.notify();
            return;
        }
        let target = self.nav_stack[depth - 1].clone();
        self.nav_stack.truncate(depth);
        self.goto_page(page_of_nav(&target), Some(target), None);
        self.record_history();
        cx.notify();
    }

    fn sync_tree_and_crumbs(&mut self, cx: &mut Context<Self>) {
        self.tree_sync = TreeSync::Idle;
        let Some(rail) = self.rail.clone() else {
            return;
        };
        let selected = {
            let model = rail.read(cx).model();
            resolve_nav_ownership(&mut self.nav_stack, &mut self.milestone_crumb_labels, model);
            tree_key_for_state(self.current, &self.nav_stack, model)
        };
        rail.update(cx, |rail, cx| rail.set_selected(selected, cx));
    }

    /// 折叠图标钮 36×36：gpui-kit `SidebarMenuItem` 折叠行是 32px（行 p_2 ×
    /// 侧栏 p_2 常量、无样式钩子），36×36 与原型覆盖徽标不可达，故自绘。
    fn render_rail_icon_button(
        id: impl Into<ElementId>,
        icon: Icon,
        active: bool,
        badge: usize,
        label: &'static str,
        on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let page_active_bg = theme.list_active;
        let page_hover_bg = theme.list_hover;
        let page_fg = theme.sidebar_foreground;
        let accent_fg = theme.sidebar_accent_foreground;
        div()
            .relative()
            .flex_shrink_0()
            .child(
                div()
                    .id(id)
                    .size(px(NAV_BTN_SIZE))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(page_fg)
                    .when(active, |this| this.bg(page_active_bg).text_color(accent_fg))
                    .when(!active, |this| {
                        this.hover(move |this| this.bg(page_hover_bg))
                    })
                    .child(icon)
                    .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
                    .on_click(on_click)
                    .test_support(),
            )
            .when(badge > 0, |this| {
                this.child(
                    div()
                        .id("nav-badge-rail")
                        .test_support()
                        .absolute()
                        .top(px(0.))
                        .right(px(2.))
                        .child(nav_badge_chip(badge)),
                )
            })
            .into_any_element()
    }

    fn render_rail_button(
        id: impl Into<ElementId>,
        icon: NavIcon,
        active: bool,
        badge: usize,
        label: &'static str,
        on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        Self::render_rail_icon_button(
            id,
            Icon::new(icon).size(px(17.)),
            active,
            badge,
            label,
            on_click,
            cx,
        )
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let collapsed = self.nav_collapsed;
        let footer = if collapsed {
            Button::new("toggle-nav")
                .ghost()
                .small()
                .icon(Icon::new(NavIcon::Expand))
                .on_click(cx.listener(|studio, _, _, _| {
                    let layout = expand_sidebar(studio.sidebar_width);
                    studio.sidebar_width = layout.width;
                    studio.nav_collapsed = layout.collapsed;
                }))
        } else {
            Button::new("toggle-nav")
                .ghost()
                .w_full()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(8.))
                        .child(Icon::new(NavIcon::Collapse).size(px(15.)))
                        .child("收起"),
                )
                .on_click(cx.listener(|studio, _, _, _| studio.nav_collapsed = true))
        };
        let groups = grouped_pages();
        let badge = usize::try_from(self.counts.pending).unwrap_or(0);
        if collapsed {
            Self::render_collapsed_rail(&groups, badge, self.current, &theme, footer, cx)
                .into_any_element()
        } else {
            Self::render_expanded_menu(&groups, badge, self.current, footer, self.sidebar_width, cx)
                .into_any_element()
        }
    }

    /// 自绘 48 图标栏：gpui-kit `Sidebar` 只接受 `SidebarItem` 子元素（菜单行折叠态
    /// 32px、无 36×36 样式钩子），折叠面整体自绘；展开面仍用官方 `Sidebar` +
    /// `SidebarMenu`。
    fn render_collapsed_rail(
        groups: &[PageGrouping],
        badge: usize,
        current: PageId,
        theme: &gpui_kit::component::theme::Theme,
        footer: Button,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let mut rail = v_flex()
            .w(px(SIDEBAR_COLLAPSED_WIDTH))
            .h_full()
            .flex_shrink_0()
            .pt(px(8.))
            .pb(px(8.))
            .px(px(6.))
            .gap(px(4.))
            .items_center()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.border);
        for (group_ix, group) in groups.iter().enumerate() {
            if group_ix > 0 {
                rail = rail.child(
                    div()
                        .my(px(2.))
                        .w(px(22.))
                        .h(px(1.))
                        .flex_shrink_0()
                        .bg(theme.border),
                );
            }
            for entry in group.sidebar_entries() {
                let page = entry.meta.id;
                rail = rail.child(Self::render_rail_button(
                    rail_button_id(group.group, entry.meta.order),
                    entry.meta.icon,
                    group.highlights(entry, current),
                    group_badge(group.group, badge),
                    group.entry_label(entry),
                    cx.listener(move |studio, _, window, cx| {
                        studio.guarded_open_page(page, window, cx);
                    }),
                    cx,
                ));
            }
        }
        rail.child(div().flex_1())
            .child(Self::render_rail_icon_button(
                "nav-rail-settings",
                Icon::new(gpui_kit::assets::IconName::Settings).size(px(17.)),
                current == PageId::Settings,
                0,
                "设置",
                cx.listener(|studio, _, window, cx| {
                    studio.guarded_open_page(PageId::Settings, window, cx);
                }),
                cx,
            ))
            .child(div().flex().items_center().justify_center().child(footer))
    }

    fn render_expanded_menu(
        groups: &[PageGrouping],
        badge: usize,
        current: PageId,
        footer: Button,
        sidebar_width: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let mut project_menu = SidebarMenu::new();
        let mut main_menu = SidebarMenu::new();
        for group in groups {
            for entry in group.sidebar_entries() {
                let page = entry.meta.id;
                let mut item = SidebarMenuItem::new(group.entry_label(entry))
                    .id(SharedString::from(format!("nav-{}", entry.meta.order)))
                    .icon(Icon::new(entry.meta.icon))
                    .active(group.highlights(entry, current))
                    .on_click(cx.listener(move |studio, _, window, cx| {
                        studio.guarded_open_page(page, window, cx);
                    }));
                let entry_badge = group_badge(group.group, badge);
                if entry_badge > 0 {
                    item = item.suffix(move |_, _| nav_badge_suffix(entry_badge));
                }
                if group.group == PageGroup::Project {
                    project_menu = project_menu.child(item);
                } else {
                    main_menu = main_menu.child(item);
                }
            }
        }
        let settings_btn = Button::new("nav-settings")
            .ghost()
            .w_full()
            .selected(current == PageId::Settings)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(8.))
                    .child(Icon::new(gpui_kit::assets::IconName::Settings).size(px(15.)))
                    .child("设置"),
            )
            .on_click(cx.listener(|studio, _, window, cx| {
                studio.guarded_open_page(PageId::Settings, window, cx);
            }));
        let footer_stack = v_flex()
            .w_full()
            .gap(px(4.))
            .child(settings_btn)
            .child(footer);
        Sidebar::new("studio-sidebar")
            .collapsible(SidebarCollapsible::Icon)
            .collapsed(false)
            .w(px(sidebar_width))
            .footer(footer_stack)
            .child(NavItem::Menu(Box::new(project_menu)))
            .child(NavItem::Separator)
            .child(NavItem::Menu(Box::new(main_menu)))
    }

    fn render_status_bar(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let counts = self.counts;
        let has_pending = counts.pending > 0;
        let pending_label = format!("{} 项待裁决", counts.pending);
        let warn_fill = theme.warning;
        let warn_text = theme.warning_foreground;
        let workers_label = format!("{} 个任务执行中 · {} 槽位", counts.workers, counts.slots);
        let workers_dot = if counts.workers > 0 {
            dot_color(DOT_GREEN)
        } else {
            dot_color(DOT_NEUTRAL)
        };
        div().id("statusbar").test_support().child(
            StatusBar::new()
                .h(px(STATUS_BAR_HEIGHT))
                .text_size(px(11.5))
                .text_color(muted)
                .left(
                    h_flex()
                        .items_center()
                        .gap(px(10.))
                        .when(has_pending, |row| {
                            row.child(
                                Button::new("statusbar-pending")
                                    .ghost()
                                    .xsmall()
                                    .text_color(warn_text)
                                    .bg(warn_fill)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap(px(6.))
                                            .child(
                                                div()
                                                    .size(px(7.))
                                                    .rounded_full()
                                                    .bg(dot_color(DOT_AMBER)),
                                            )
                                            .child(
                                                div()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(pending_label),
                                            ),
                                    )
                                    .on_click(cx.listener(|studio, _, window, cx| {
                                        studio.guarded_navigate(
                                            NavTarget::Overview,
                                            None,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                        })
                        .child(
                            div().id("statusbar-workers").test_support().child(
                                h_flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .child(div().size(px(7.)).rounded_full().bg(workers_dot))
                                    .child(
                                        div()
                                            .test_text(SharedString::from(workers_label.clone()))
                                            .child(workers_label),
                                    ),
                            ),
                        ),
                ),
        )
    }
}

fn project_status_dot(pending: u64, bugs: u64) -> u32 {
    if pending > 0 {
        DOT_AMBER
    } else if bugs > 0 {
        DOT_RED
    } else {
        DOT_NEUTRAL
    }
}

/// 徽标只挂项目管理入口（待裁决聚合），主导航组无徽标。
fn group_badge(group: PageGroup, pending: usize) -> usize {
    if group == PageGroup::Project {
        pending
    } else {
        0
    }
}

/// 弹层行（§2.1）：首行名称（等宽 600 12.5，title 空回退 key）+ 次行工作目录路径
/// （11px --tx-3，空时「—」），右 pill 仅在计数非零时渲染（零行无摘要）；
fn render_project_popover_body(
    projects: &[ProjectRow],
    current_key: Option<&str>,
    search_input: Option<&Entity<InputState>>,
    studio: &WeakEntity<Studio>,
    cx: &mut Context<PopoverState>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let popover = cx.entity();
    if projects.is_empty() {
        return v_flex()
            .id("proj-pop-content")
            .test_support()
            .w(px(324.))
            .py(px(14.))
            .px(px(12.))
            .gap(px(4.))
            .child(
                div()
                    .id("proj-pop-empty")
                    .test_support()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child("还没有登记项目"),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme.muted_foreground)
                    .child("在项目目录运行 dsh init 后即可在此切换。"),
            )
            .into_any_element();
    }
    let query = search_input.map_or_default(|input| input.read(cx).value().trim().to_lowercase());
    let rows: Vec<AnyElement> = projects
        .iter()
        .filter(|row| {
            query.is_empty()
                || row.title.to_lowercase().contains(&query)
                || row.key.to_lowercase().contains(&query)
                || row.path.to_lowercase().contains(&query)
        })
        .map(|row| project_row(row, current_key, &theme, &popover, studio))
        .collect();
    let mut container = v_flex()
        .id("proj-pop-content")
        .test_support()
        .w(px(324.))
        .gap(px(6.));
    if let Some(input) = search_input {
        container = container.child(Input::new(input).id("proj-pop-search").small().w_full());
    }
    if rows.is_empty() {
        container
            .child(
                div()
                    .py(px(12.))
                    .px(px(8.))
                    .text_size(px(12.))
                    .text_color(theme.muted_foreground)
                    .child("没有匹配的项目"),
            )
            .into_any_element()
    } else {
        container
            .child(
                div()
                    .max_h(px(320.))
                    .overflow_y_scrollbar()
                    .child(v_flex().gap(px(2.)).children(rows)),
            )
            .into_any_element()
    }
}

/// 当前项目 `--bg-active` 高亮，点击切换并关闭弹层。
fn project_row(
    row: &ProjectRow,
    current_key: Option<&str>,
    theme: &gpui_kit::component::theme::Theme,
    popover: &Entity<PopoverState>,
    studio: &WeakEntity<Studio>,
) -> AnyElement {
    let active = current_key == Some(row.key.as_str());
    let hover_bg = theme.list_hover;
    let active_bg = theme.list_active;
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let row_id = ElementId::Name(SharedString::from(format!("proj-row-{}", row.key)));
    let mut pills = h_flex().items_center().gap(px(4.)).flex_shrink_0();
    if row.pending > 0 {
        pills = pills.child(chip(
            format!("proj-pill-{}-pending", row.key),
            pill_preset(PillVariant::Amber),
            format!("{} 待裁决", row.pending),
        ));
    }
    if row.bugs > 0 {
        pills = pills.child(chip(
            format!("proj-pill-{}-bugs", row.key),
            pill_preset(PillVariant::Red),
            format!("{} Bug", row.bugs),
        ));
    }
    if row.running > 0 {
        pills = pills.child(chip(
            format!("proj-pill-{}-running", row.key),
            pill_preset(PillVariant::Gray),
            format!("{} ⟳", row.running),
        ));
    }
    let popover = popover.clone();
    let studio = studio.clone();
    let key = row.key.clone();
    h_flex()
        .id(row_id)
        .test_support()
        .items_center()
        .justify_between()
        .w_full()
        .gap(px(8.))
        .py(px(8.))
        .px(px(10.))
        .rounded(px(7.))
        .cursor_pointer()
        .when(active, |this| this.bg(active_bg))
        .when(!active, |this| this.hover(move |this| this.bg(hover_bg)))
        .on_click(move |_, window, cx| {
            popover.update(cx, |state, cx| state.dismiss(window, cx));
            studio
                .update(cx, |studio, cx| {
                    studio.guarded_switch_project(key.clone(), window, cx);
                })
                .ok();
        })
        .child(
            v_flex()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .font_family(mono.clone())
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .test_text(if row.title.is_empty() {
                            row.key.clone()
                        } else {
                            row.title.clone()
                        })
                        .child(if row.title.is_empty() {
                            row.key.clone()
                        } else {
                            row.title.clone()
                        }),
                )
                .child(
                    div()
                        .id(ElementId::Name(SharedString::from(format!(
                            "proj-path-{}",
                            row.key
                        ))))
                        .test_support()
                        .font_family(mono)
                        .text_size(px(11.))
                        .text_color(muted)
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .test_text(if row.path.is_empty() {
                            "—".to_owned()
                        } else {
                            row.path.clone()
                        })
                        .child(if row.path.is_empty() {
                            "—".to_owned()
                        } else {
                            row.path.clone()
                        }),
                ),
        )
        .child(pills)
        .into_any_element()
}

/// 导航层级：面包屑链固定 `概览 › Roadmap › Milestone › Spec` 四级，
/// 选中更低对象不追加。None = 一级菜单目标（清栈重进）；
/// Some = 下钻层号，同层目标替换该层并截去更深层级。
fn nav_level(target: &NavTarget) -> Option<u8> {
    match target {
        NavTarget::Roadmap { .. } => Some(2),
        NavTarget::Milestone { .. } => Some(3),
        NavTarget::SpecDetail { .. } => Some(4),
        NavTarget::Overview
        | NavTarget::Ledger
        | NavTarget::Selection(_)
        | NavTarget::Settings
        | NavTarget::AgentIntegration { .. }
        | NavTarget::AgentHooks { .. }
        | NavTarget::AgentMcp
        | NavTarget::BuiltinSkill(_) => None,
    }
}

fn palette_trigger(cx: &Context<Studio>) -> impl IntoElement + use<> {
    Button::new("palette-trigger")
        .ghost()
        .small()
        .tooltip("快速跳转")
        .child(command_palette::shortcut_kbd(cx.platform_info().os))
        .on_click(cx.listener(|studio, _, window, cx| studio.toggle_palette(window, cx)))
}

/// TitleBar 整行是窗口拖拽区：Windows 下按下经 HTCAPTION 走非客户区消息，
/// 传播未截断即交 DefWindowProc 进入系统移动循环、吞掉释放，按钮 click 永不触发；
/// 顶栏交互子元素统一包一层按下即截断传播的 wrapper。
fn titlebar_control(child: impl IntoElement) -> AnyElement {
    div()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(child)
        .into_any_element()
}

fn root_history_entry() -> HistoryEntry {
    HistoryEntry {
        page: PAGES[0].meta.id,
        nav_stack: Vec::new(),
        selection: None,
    }
}

/// 导航压栈规则：重复目标截回该处；同层目标替换；一级菜单清栈。
fn push_nav(stack: &mut Vec<NavTarget>, target: NavTarget) {
    if let Some(pos) = stack.iter().position(|t| *t == target) {
        stack.truncate(pos + 1);
        return;
    }
    if let Some(level) = nav_level(&target) {
        match stack.iter().position(|t| nav_level(t) == Some(level)) {
            Some(pos) => {
                stack.truncate(pos);
                stack.push(target);
            }
            None => stack.push(target),
        }
    } else {
        stack.clear();
        stack.push(target);
    }
}

const AGENT_SEGMENTS: [(PageId, &str); 5] = [
    (PageId::Integration, "集成总览"),
    (PageId::Skills, "技能"),
    (PageId::Experts, "专家"),
    (PageId::Mcp, "MCP"),
    (PageId::Hooks, "Hooks"),
];

fn is_agent_page(page: PageId) -> bool {
    AGENT_SEGMENTS.iter().any(|(id, _)| *id == page)
}

fn top_nav_entry(current: PageId) -> Option<(PageGroup, &'static str)> {
    PAGES
        .iter()
        .find(|entry| entry.meta.id == current)
        .filter(|entry| entry.meta.group != PageGroup::Project)
        .map(|entry| (entry.meta.group, entry.meta.label))
}

#[must_use]
pub fn crumb_nodes(
    stack: &[NavTarget],
    current: PageId,
    milestone_label: impl Fn(&str) -> Option<String>,
) -> Vec<CrumbNode> {
    if let Some((group, label)) = top_nav_entry(current) {
        return match group {
            PageGroup::Main => vec![
                CrumbNode::TopNav {
                    label: group.label().to_owned(),
                },
                CrumbNode::TopNav {
                    label: label.to_owned(),
                },
            ],
            PageGroup::System => vec![CrumbNode::TopNav {
                label: label.to_owned(),
            }],
            PageGroup::Project => unreachable!("filtered out above"),
        };
    }
    let mut nodes = vec![CrumbNode::Overview];
    for target in stack {
        match target {
            NavTarget::Overview
            | NavTarget::Selection(_)
            | NavTarget::Settings
            | NavTarget::AgentIntegration { .. }
            | NavTarget::AgentHooks { .. }
            | NavTarget::AgentMcp
            | NavTarget::BuiltinSkill(_) => {}
            NavTarget::Roadmap { slug } => nodes.push(CrumbNode::Roadmap { slug: slug.clone() }),
            NavTarget::Milestone { id, .. } => {
                let label = milestone_label(id).unwrap_or_else(|| id.clone());
                nodes.push(CrumbNode::Milestone { label });
            }
            NavTarget::SpecDetail { slug, .. } => nodes.push(CrumbNode::Spec {
                slug: slug.clone(),
                standalone: false,
            }),
            NavTarget::Ledger => nodes.push(CrumbNode::Ledger),
        }
    }
    nodes
}

#[cfg(test)]
mod shell_crumbs_tests {
    use super::{crumb_nodes, push_nav};
    use crate::common::crumbs::crumbs;
    use crate::pages::{NavTarget, PageId, SelectionKind, SpecView};

    fn labels_of(stack: &[NavTarget]) -> Vec<String> {
        labels_with(stack, PageId::Overview, no_labels)
    }

    fn labels_with(
        stack: &[NavTarget],
        current: PageId,
        milestone_label: impl Fn(&str) -> Option<String>,
    ) -> Vec<String> {
        crumbs(&crumb_nodes(stack, current, milestone_label))
            .into_iter()
            .map(|c| c.label)
            .collect()
    }

    fn no_labels(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn empty_stack_leads_with_overview() {
        let items = crumbs(&crumb_nodes(&[], PageId::Overview, no_labels));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "项目");
        assert!(!items[0].clickable);
    }

    #[test]
    fn stack_maps_targets_and_marks_last_unclickable() {
        let stack = vec![
            NavTarget::Ledger,
            NavTarget::SpecDetail {
                slug: "spec-a".into(),
                view: SpecView::AcLink,
            },
        ];
        let items = crumbs(&crumb_nodes(&stack, PageId::Overview, no_labels));
        let labels: Vec<&str> = items.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, vec!["项目", "Bug 台账", "spec-a"]);
        assert!(items[0].clickable && items[1].clickable && !items[2].clickable);
    }

    #[test]
    fn overview_and_selection_targets_do_not_duplicate_crumbs() {
        let stack = vec![
            NavTarget::Overview,
            NavTarget::Selection(SelectionKind::Skill),
            NavTarget::Ledger,
        ];
        assert_eq!(labels_of(&stack), vec!["项目", "Bug 台账"]);
    }

    #[test]
    fn agent_group_shows_agent_and_segment_crumbs() {
        let stack = vec![NavTarget::Ledger];
        assert_eq!(
            labels_with(&stack, PageId::Hooks, no_labels),
            vec!["Agent".to_owned(), "Hooks".to_owned()],
            "Agent 域面包屑应显示 Agent › {{分段}}"
        );
        assert_eq!(
            labels_with(&stack, PageId::Integration, no_labels),
            vec!["Agent".to_owned(), "集成总览".to_owned()]
        );
        assert_eq!(
            labels_with(&stack, PageId::Settings, no_labels),
            vec!["设置".to_owned()]
        );
    }

    #[test]
    fn push_nav_spec_to_spec_replaces_tail_level() {
        let mut stack = vec![
            NavTarget::Roadmap { slug: "r1".into() },
            NavTarget::Milestone {
                roadmap: "r1".into(),
                id: "m1".into(),
            },
            NavTarget::SpecDetail {
                slug: "spec-a".into(),
                view: SpecView::AcLink,
            },
        ];
        push_nav(
            &mut stack,
            NavTarget::SpecDetail {
                slug: "spec-b".into(),
                view: SpecView::AcLink,
            },
        );
        assert_eq!(
            stack,
            vec![
                NavTarget::Roadmap { slug: "r1".into() },
                NavTarget::Milestone {
                    roadmap: "r1".into(),
                    id: "m1".into(),
                },
                NavTarget::SpecDetail {
                    slug: "spec-b".into(),
                    view: SpecView::AcLink,
                },
            ],
            "同层下钻替换该层，面包屑仍四级"
        );
    }

    #[test]
    fn push_nav_menu_target_clears_stack() {
        let mut stack = vec![
            NavTarget::Roadmap { slug: "r1".into() },
            NavTarget::SpecDetail {
                slug: "spec-a".into(),
                view: SpecView::AcLink,
            },
        ];
        push_nav(&mut stack, NavTarget::Ledger);
        assert_eq!(stack, vec![NavTarget::Ledger], "一级菜单清栈重进");
    }

    #[test]
    fn push_nav_repeated_target_truncates_back() {
        let mut stack = vec![
            NavTarget::Roadmap { slug: "r1".into() },
            NavTarget::Milestone {
                roadmap: "r1".into(),
                id: "m1".into(),
            },
        ];
        push_nav(&mut stack, NavTarget::Roadmap { slug: "r1".into() });
        assert_eq!(stack, vec![NavTarget::Roadmap { slug: "r1".into() }]);
    }

    #[test]
    fn milestone_crumb_prefers_reported_label_over_id() {
        let stack = vec![NavTarget::Milestone {
            roadmap: "r1".into(),
            id: "ms-uuid".into(),
        }];
        let reported = |id: &str| (id == "ms-uuid").then(|| "M2 · 支付通道重构".to_owned());
        assert_eq!(
            labels_with(&stack, PageId::RoadmapXray, reported),
            vec!["项目".to_owned(), "M2 · 支付通道重构".to_owned()]
        );
        assert_eq!(
            labels_with(&stack, PageId::RoadmapXray, no_labels),
            vec!["项目".to_owned(), "ms-uuid".to_owned()],
            "无回填时回落 id"
        );
    }
}

fn rail_button_id(group: PageGroup, order: u32) -> ElementId {
    if group == PageGroup::Project {
        ElementId::from("nav-btn-project")
    } else {
        ElementId::from(SharedString::from(format!("nav-btn-{order}")))
    }
}

/// 展开侧栏菜单行计数 chip 右缘距行右缘的内边距（行内边距 p_2 = 8 ≥ 此值，ui-usage §4.3）。
pub const NAV_BADGE_ROW_INSET: f32 = 6.;

/// 行内计数 chip：按内容定宽、琥珀底白字，在布局流内右对齐，
/// 不依赖 absolute 徽标的溢出补位（两位数以上不再被行缘裁切）。
fn nav_badge_chip(count: usize) -> impl IntoElement {
    let label = if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    };
    h_flex()
        .id("nav-badge-chip")
        .test_support()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(dot_color(DOT_AMBER))
        .text_color(white())
        .text_size(px(10.))
        .line_height(relative(1.))
        .py_0p5()
        .px_0p5()
        .min_w_3p5()
        .child(label)
}

/// 展开侧栏菜单行的待裁决计数 suffix：chip 作行内元素随行布局，可被走查 `find` 命中。
fn nav_badge_suffix(count: usize) -> AnyElement {
    div()
        .id("nav-badge")
        .test_support()
        .flex_shrink_0()
        .child(nav_badge_chip(count))
        .into_any_element()
}

/// `Sidebar` 内容只收 `SidebarItem`：菜单与组分隔线打包成单一项型注入。
#[derive(Clone)]
enum NavItem {
    Menu(Box<SidebarMenu>),
    Separator,
}

impl Collapsible for NavItem {
    fn collapsed(self, collapsed: bool) -> Self {
        match self {
            Self::Menu(menu) => Self::Menu(Box::new(menu.collapsed(collapsed))),
            Self::Separator => Self::Separator,
        }
    }

    fn is_collapsed(&self) -> bool {
        match self {
            Self::Menu(menu) => menu.is_collapsed(),
            Self::Separator => false,
        }
    }
}

impl SidebarItem for NavItem {
    fn render(
        self,
        id: impl Into<ElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        match self {
            Self::Menu(menu) => menu.render(id, window, cx).into_any_element(),
            Self::Separator => div()
                .id(id.into())
                .test_support()
                .mx(px(10.))
                .my(px(4.))
                .h(px(1.))
                .rounded_full()
                .bg(cx.theme().border)
                .into_any_element(),
        }
    }
}

fn resolve_nav_ownership(
    nav_stack: &mut Vec<NavTarget>,
    milestone_labels: &mut HashMap<String, String>,
    model: &TreeRailModel,
) {
    match nav_stack.last().cloned() {
        Some(NavTarget::Milestone { roadmap, id }) => {
            if let Some(rm) = model.roadmaps.iter().find(|r| r.slug == roadmap)
                && let Some(ms) = rm.milestones.iter().find(|m| m.id == id)
            {
                milestone_labels
                    .entry(id.clone())
                    .or_insert_with(|| format!("M{} · {}", ms.seq, ms.title));
            }
            let has_roadmap = nav_stack
                .iter()
                .any(|t| matches!(t, NavTarget::Roadmap { slug } if slug == &roadmap));
            if !has_roadmap {
                *nav_stack = vec![
                    NavTarget::Roadmap {
                        slug: roadmap.clone(),
                    },
                    NavTarget::Milestone { roadmap, id },
                ];
            }
        }
        Some(NavTarget::SpecDetail { slug, view })
            if !nav_stack
                .iter()
                .any(|t| matches!(t, NavTarget::Milestone { .. })) =>
        {
            if let Some((rm, ms)) = find_spec_owner(model, &slug) {
                milestone_labels
                    .entry(ms.id.clone())
                    .or_insert_with(|| format!("M{} · {}", ms.seq, ms.title));
                *nav_stack = vec![
                    NavTarget::Roadmap {
                        slug: rm.slug.clone(),
                    },
                    NavTarget::Milestone {
                        roadmap: rm.slug.clone(),
                        id: ms.id.clone(),
                    },
                    NavTarget::SpecDetail { slug, view },
                ];
            } else if model.standalone.iter().any(|s| s.slug == slug) {
                *nav_stack = vec![NavTarget::SpecDetail { slug, view }];
            }
        }
        _ => {}
    }
}

fn find_spec_owner<'a>(
    model: &'a TreeRailModel,
    slug: &str,
) -> Option<(
    &'a crate::common::wire::RoadmapNode,
    &'a crate::common::wire::MilestoneNode,
)> {
    model.roadmaps.iter().find_map(|rm| {
        rm.milestones
            .iter()
            .find(|ms| ms.specs.iter().any(|s| s.slug == slug))
            .map(|ms| (rm, ms))
    })
}

fn tree_key_for_state(
    current: PageId,
    nav_stack: &[NavTarget],
    model: &TreeRailModel,
) -> Option<TreeRowKey> {
    match current {
        PageId::Overview => Some(TreeRowKey::Overview),
        PageId::Ledger => Some(TreeRowKey::Ledger),
        PageId::RoadmapXray => nav_stack.iter().rev().find_map(|target| match target {
            NavTarget::Milestone { roadmap, id } => Some(TreeRowKey::Milestone {
                roadmap: roadmap.clone(),
                id: id.clone(),
            }),
            NavTarget::Roadmap { slug } => Some(TreeRowKey::Roadmap(slug.clone())),
            _ => None,
        }),
        PageId::SpecDetail => nav_stack.iter().rev().find_map(|target| match target {
            NavTarget::SpecDetail { slug, .. } => {
                let standalone = model.standalone.iter().any(|s| s.slug == *slug);
                Some(TreeRowKey::Spec {
                    slug: slug.clone(),
                    standalone,
                })
            }
            _ => None,
        }),
        _ => None,
    }
}

impl Studio {
    fn render_agent_subnav(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let selected = AGENT_SEGMENTS
            .iter()
            .position(|(id, _)| *id == self.current)?;
        let theme = cx.theme();
        let studio = cx.entity().downgrade();
        let labels: Vec<&'static str> = AGENT_SEGMENTS.iter().map(|(_, label)| *label).collect();
        let trailing = self.render_agent_subnav_actions(cx);
        Some(
            h_flex()
                .id("agent-subnav-bar")
                .test_support()
                .px(px(16.))
                .py(px(8.))
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.background)
                .items_center()
                .justify_between()
                .child(segmented(
                    "agent-subnav",
                    &labels,
                    selected,
                    move |index, window, cx| {
                        let Some(&(page, _)) = AGENT_SEGMENTS.get(*index) else {
                            return;
                        };
                        let _ = studio.update(cx, |studio, cx| {
                            studio.guarded_open_page(page, window, cx);
                        });
                    },
                ))
                .when_some(trailing, gpui_kit::ParentElement::child)
                .into_any_element(),
        )
    }

    fn render_agent_subnav_actions(&self, cx: &Context<Self>) -> Option<AnyElement> {
        self.header_actions
            .get(&self.current)
            .and_then(|render| render(cx))
    }
}

impl Render for Studio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.tree_sync == TreeSync::Pending {
            self.sync_tree_and_crumbs(cx);
        }
        if self.palette.is_some() && !window.has_active_dialog(cx) {
            self.palette = None;
            self.palette_dialog = None;
        }
        let theme = cx.theme().clone();
        let focus_handle = self.focus_handle.get_or_init(|| cx.focus_handle()).clone();
        self.focus_restore.get_or_init(|| {
            cx.on_focus_lost(window, |_, window, cx| {
                Self::restore_focus_after_focus_lost(window, cx);
            })
        });
        self.escape_window.get_or_init(|| window.window_handle());
        let studio = cx.entity().downgrade();
        self.escape_arbiter
            .get_or_init(|| cx.intercept_keystrokes(Self::escape_interceptor(studio)));
        if window.focused(cx).is_none() {
            window.focus(&focus_handle, cx);
        }
        if self.proj_search.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索项目名称或路径…"));
            self.proj_search = Some(input);
        }
        let current = self.current;
        let view = self.view(current, window, cx);
        let agent_subnav = self.render_agent_subnav(cx);
        let top_bar = self.render_top_bar(window, cx);
        let status_bar = self.render_status_bar(cx);
        let sidebar = self.render_sidebar(cx);
        let resizer = resize_handle("sidebar-resizer", Axis::Horizontal)
            .inside(HandleEdge::Leading)
            .on_drag(SidebarResize, |_, _, _, cx| cx.new(|_| SidebarResizeGhost))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|studio, event: &MouseDownEvent, _, _| {
                    // 收起态起点取实际宽 48，拖动越过展开阈值即拉宽展开。
                    studio.resizing = Some((event.position.x, px(studio.sidebar_width())));
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|studio, _: &MouseUpEvent, _, _| studio.resizing = None),
            );
        self.ensure_window_activation_watch(window, cx);
        v_flex()
            .key_context(KEY_CONTEXT)
            .track_focus(&focus_handle)
            .on_action(cx.listener(|studio, _: &NavigateBack, window, cx| {
                studio.navigate_history(NavDirection::Back, window, cx);
            }))
            .on_action(cx.listener(|studio, _: &NavigateForward, window, cx| {
                studio.navigate_history(NavDirection::Forward, window, cx);
            }))
            .on_action(cx.listener(|studio, _: &ToggleCommandPalette, window, cx| {
                studio.toggle_palette(window, cx);
            }))
            .on_action(cx.listener(|studio, _: &ToggleLeftPanel, _, cx| {
                studio.toggle_left_tree(cx);
            }))
            .on_action(cx.listener(|studio, _: &ToggleRightPanel, _, cx| {
                studio.toggle_right_drawer(cx);
            }))
            .on_action(cx.listener(|studio, _: &FocusSearch, window, cx| {
                studio.focus_page_search(window, cx);
            }))
            .on_action(cx.listener(|studio, _: &RefreshPage, _, cx| {
                studio.refresh_active_page(cx);
            }))
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(top_bar)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .on_drag_move(cx.listener(
                        |studio, event: &DragMoveEvent<SidebarResize>, _, _| {
                            let Some((origin_x, start_width)) = studio.resizing else {
                                return;
                            };
                            let dragged = start_width + (event.event.position.x - origin_x);
                            studio.drag_sidebar_width(dragged.as_f32());
                        },
                    ))
                    .child(sidebar)
                    .child(
                        v_flex()
                            .flex_1()
                            .self_stretch()
                            .min_w_0()
                            .min_h_0()
                            .relative()
                            .child(resizer)
                            .when_some(agent_subnav, gpui_kit::ParentElement::child)
                            .child(view),
                    ),
            )
            .child(status_bar)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use gpui_kit::Keystroke;
    use gpui_kit::component::IndexPath;

    use gpui_kit::test::TestWindowExt as _;

    use super::*;
    use crate::pages::{BuiltinSkillSeed, SelectionKind, SpecView};

    struct TestClock;

    impl forge_infra::ports::Clock for TestClock {
        fn now(&self) -> chrono::DateTime<chrono::Utc> {
            chrono::Utc::now()
        }
    }

    fn studio() -> Studio {
        Studio {
            current: PAGES[0].meta.id,
            nav_stack: Vec::new(),
            page_readonly: PageReadonly::No,
            milestone_crumb_labels: HashMap::new(),
            views: HashMap::new(),
            header_actions: HashMap::new(),
            nav_collapsed: false,
            left_tree_collapsed: false,
            right_drawer_collapsed: false,
            sidebar_width: SIDEBAR_DEFAULT_WIDTH,
            resizing: None,
            inspector_width: INSPECTOR_DEFAULT_WIDTH,
            pending_seed: None,
            selected_agent: catalog::agent_picker_options()
                .into_iter()
                .next()
                .map(|opt| opt.display_name),
            project_key: None,
            projects: Vec::new(),
            proj_search: None,
            counts: ShellCounts::default(),
            status_cache: PageCache::new(ReadKind::ShellStatus, Arc::new(TestClock)),
            forge_root: Path::new("test-unused").to_path_buf(),
            reader: production_reader(Path::new("test-unused")),
            load_counts: Arc::new(|root, reader| {
                load_shell_counts(root, &reader, stderr_diag_sink())
            }),
            load_projects: Arc::new(|root, reader| {
                list_projects(root, &reader, stderr_diag_sink())
            }),
            load_project: Arc::new(shell_project_counts),
            load_tree: Arc::new(|reader, key| load_tree_rail(reader, key, stderr_diag_sink())),
            rail: None,
            tree_request: 0,
            reloads: 0,
            tree_sync: TreeSync::Idle,
            subscriptions: HashMap::new(),
            history: NavHistory::new(root_history_entry()),
            palette: None,
            palette_dialog: None,
            focus_handle: OnceCell::new(),
            focus_restore: OnceCell::new(),
            escape_window: OnceCell::new(),
            escape_arbiter: OnceCell::new(),
            db_watch_state: DbWatchState::default(),
            window_activation_sub: OnceCell::new(),
            db_watch_task: None,
        }
    }

    fn nav(selection: SelectionKind, _name: &str) -> NavTarget {
        NavTarget::Selection(selection)
    }

    #[test]
    fn navigation_switches_page_and_parks_selection_by_registry() {
        let mut studio = studio();
        studio.navigate(
            nav(SelectionKind::Expert, "grilling"),
            Some("grilling".into()),
        );
        assert_eq!(studio.current, PageId::Experts);
        let (_, seed) = studio.pending_seed.as_ref().expect("seed parked");
        assert_eq!(seed.selection.as_deref(), Some("grilling"));
        assert_eq!(seed.nav, Some(NavTarget::Selection(SelectionKind::Expert)));
    }

    #[test]
    fn builtin_readonly_maps_without_new_crumb_and_history_restores_it() {
        let mut studio = studio();
        let seed = BuiltinSkillSeed {
            app: forge_agents::Agent::Codex,
            source_detail: "系统".into(),
            entry_name: "system-skill".into(),
            path: PathBuf::from("builtin/SKILL.md"),
        };
        let target = NavTarget::BuiltinSkill(seed.clone());
        studio.navigate(target, None);
        assert_eq!(studio.current, PageId::Skills);
        let (_, parked) = studio.pending_seed.as_ref().expect("readonly seed parked");
        assert_eq!(parked.readonly_skill.as_ref(), Some(&seed));
        let labels: Vec<String> =
            crumbs::crumbs(&crumb_nodes(&studio.nav_stack, PageId::Skills, |_| None))
                .into_iter()
                .map(|crumb| crumb.label)
                .collect();
        assert_eq!(labels, vec!["Agent", "技能"]);

        studio.open_page(PageId::Experts);
        assert!(
            studio.page_view(PageId::Skills).is_none(),
            "离开只读页卸载旧视图"
        );
        back(&mut studio);
        assert_eq!(studio.current, PageId::Skills);
        let (_, restored) = studio
            .pending_seed
            .as_ref()
            .expect("history parks readonly");
        assert_eq!(restored.readonly_skill.as_ref(), Some(&seed));
    }

    #[gpui_kit::test]
    fn project_switch_resets_builtin_readonly_seed(cx: &mut gpui_kit::TestAppContext) {
        let (_window, studio) = open_studio(cx, counting_loader(&Arc::new(AtomicU64::new(0))));
        cx.run_until_parked();
        let seed = BuiltinSkillSeed {
            app: forge_agents::Agent::Codex,
            source_detail: "系统".into(),
            entry_name: "system-skill".into(),
            path: PathBuf::from("builtin/SKILL.md"),
        };
        studio.update(cx, |studio, _| {
            studio.navigate(NavTarget::BuiltinSkill(seed), None);
            assert_eq!(studio.current_page(), PageId::Skills);
        });
        studio.update(cx, |studio, cx| {
            studio.switch_project("proj-b", cx);
            assert_eq!(studio.current_page(), PageId::Skills);
            assert!(
                studio
                    .pending_seed
                    .as_ref()
                    .is_some_and(|(_, seed)| seed.readonly_skill.is_none()),
                "切项目后技能页 seed 不携带只读目标"
            );
        });
    }

    #[test]
    fn navigation_to_skill_page_parks_selection() {
        let mut studio = studio();
        studio.navigate(nav(SelectionKind::Skill, "to-spec"), Some("to-spec".into()));
        assert_eq!(studio.current, PageId::Skills);
        let (_, seed) = studio.pending_seed.as_ref().expect("seed parked");
        assert_eq!(seed.selection.as_deref(), Some("to-spec"));
    }

    #[test]
    fn pending_seed_is_consumed_once_per_navigation() {
        let mut studio = studio();
        studio.navigate(nav(SelectionKind::Skill, "to-spec"), Some("to-spec".into()));
        let seed = studio.pending_seed.take().expect("seed parked").1;
        assert_eq!(seed.selection.as_deref(), Some("to-spec"));
        assert!(studio.pending_seed.is_none());
    }

    #[test]
    fn pending_seed_stays_for_other_pages() {
        let mut studio = studio();
        studio.navigate(
            nav(SelectionKind::Expert, "grilling"),
            Some("grilling".into()),
        );
        assert_eq!(studio.current, PageId::Experts);
        let (_, seed) = studio.pending_seed.as_ref().expect("seed parked");
        assert_eq!(seed.selection.as_deref(), Some("grilling"));
        assert_eq!(seed.nav, Some(NavTarget::Selection(SelectionKind::Expert)));
    }

    #[test]
    fn navigation_records_nav_stack_and_seed_payload() {
        let mut studio = studio();
        studio.navigate(
            NavTarget::SpecDetail {
                slug: "studio-shell-common".into(),
                view: SpecView::AcLink,
            },
            None,
        );
        assert_eq!(studio.current, PageId::SpecDetail);
        assert_eq!(
            studio.nav_stack(),
            &[NavTarget::SpecDetail {
                slug: "studio-shell-common".into(),
                view: SpecView::AcLink,
            }]
        );
        let (_, seed) = studio.pending_seed.as_ref().expect("seed parked");
        assert_eq!(
            seed.nav,
            Some(NavTarget::SpecDetail {
                slug: "studio-shell-common".into(),
                view: SpecView::AcLink,
            })
        );
        studio.navigate(NavTarget::Ledger, None);
        assert_eq!(studio.nav_stack().len(), 1, "一级菜单清栈重进，不追加层级");
        assert_eq!(studio.current, PageId::Ledger);
    }

    #[test]
    fn bug_renavigating_to_a_stacked_target_does_not_duplicate_crumbs() {
        let mut studio = studio();
        studio.navigate(NavTarget::Ledger, None);
        studio.navigate(NavTarget::Ledger, None);
        studio.navigate(NavTarget::Ledger, None);
        let labels: Vec<String> = crumbs::crumbs(&crumb_nodes(
            studio.nav_stack(),
            studio.current_page(),
            |id: &str| studio.milestone_crumb_labels().get(id).cloned(),
        ))
        .into_iter()
        .map(|c| c.label)
        .collect();
        assert_eq!(labels, vec!["项目", "Bug 台账"]);

        studio.navigate(
            NavTarget::SpecDetail {
                slug: "spec-a".into(),
                view: SpecView::AcLink,
            },
            None,
        );
        studio.navigate(NavTarget::Ledger, None);
        assert_eq!(studio.nav_stack().len(), 1, "回到栈内已有层级而非追加");
        assert_eq!(studio.current, PageId::Ledger);
        assert_eq!(
            studio.pending_seed.as_ref().map(|(page, _)| *page),
            Some(PageId::Ledger),
            "仍注入 seed 以重放目标页"
        );
    }

    #[test]
    fn open_page_parks_seed_with_current_shell_state() {
        let mut studio = studio();
        studio.project_key = Some("proj-a".into());
        studio.projects = vec![ProjectRow {
            key: "proj-a".to_owned(),
            title: "项目甲".to_owned(),
            path: "Z:\\proj-a".to_owned(),
            pending: 0,
            bugs: 0,
            running: 0,
        }];
        studio.open_page(PageId::Skills);
        let (page, seed) = studio
            .pending_seed
            .as_ref()
            .expect("切页必 park seed：首访挂载不得落 PageSeed::default()");
        assert_eq!(*page, PageId::Skills);
        assert_eq!(seed.project_key.as_deref(), Some("proj-a"));
        assert_eq!(seed.project_name.as_deref(), Some("项目甲"));
        assert_eq!(
            seed.project_root.as_deref(),
            Some(Path::new("Z:\\proj-a")),
            "项目根随壳选中项目下发"
        );
        assert_eq!(seed.nav, None, "侧栏/图标栏切页不带导航目标");
    }

    #[test]
    fn dragging_below_collapse_threshold_collapses_to_icon_width() {
        let layout = apply_sidebar_width(SIDEBAR_MIN_WIDTH - 0.1);
        assert_eq!(
            layout,
            SidebarLayout {
                width: SIDEBAR_COLLAPSED_WIDTH,
                collapsed: true
            }
        );
    }

    #[test]
    fn dragging_above_threshold_stays_expanded_in_range() {
        let layout = apply_sidebar_width(200.);
        assert_eq!(
            layout,
            SidebarLayout {
                width: 200.,
                collapsed: false
            }
        );
    }

    #[test]
    fn dragging_over_max_width_clamps() {
        let layout = apply_sidebar_width(SIDEBAR_MAX_WIDTH + 100.);
        assert_eq!(
            layout,
            SidebarLayout {
                width: SIDEBAR_MAX_WIDTH,
                collapsed: false
            }
        );
    }

    #[test]
    fn expanding_from_drag_collapse_restores_default_width() {
        let layout = expand_sidebar(SIDEBAR_COLLAPSED_WIDTH);
        assert_eq!(
            layout,
            SidebarLayout {
                width: SIDEBAR_DEFAULT_WIDTH,
                collapsed: false
            }
        );
    }

    #[test]
    fn expanding_keeps_a_user_resized_width() {
        let layout = expand_sidebar(240.);
        assert_eq!(
            layout,
            SidebarLayout {
                width: 240.,
                collapsed: false
            }
        );
    }

    #[test]
    fn collapsed_width_query_reports_icon_width() {
        let mut studio = studio();
        studio.nav_collapsed = true;
        studio.sidebar_width = 240.;
        assert_eq!(studio.sidebar_width(), SIDEBAR_COLLAPSED_WIDTH);
        studio.nav_collapsed = false;
        assert_eq!(studio.sidebar_width(), 240.);
    }

    #[test]
    fn dragging_below_threshold_collapses_and_past_threshold_expands() {
        let mut studio = studio();
        studio.sidebar_width = 240.;
        studio.drag_sidebar_width(SIDEBAR_MIN_WIDTH - 0.1);
        assert!(studio.nav_collapsed);
        assert_eq!(studio.sidebar_width, SIDEBAR_COLLAPSED_WIDTH);
        // 收起态拖右缘越过展开阈值：拉宽展开。
        studio.drag_sidebar_width(200.);
        assert!(!studio.nav_collapsed);
        assert_eq!(studio.sidebar_width, 200.);
        // 阈值之下拖回：回收起。
        studio.drag_sidebar_width(SIDEBAR_COLLAPSED_WIDTH + 2.);
        assert!(studio.nav_collapsed);
        assert_eq!(studio.sidebar_width, SIDEBAR_COLLAPSED_WIDTH);
    }

    fn counting_loader(calls: &Arc<AtomicU64>) -> CountsLoader {
        let calls = Arc::clone(calls);
        Arc::new(move |_, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            ShellCountsLoad {
                counts: ShellCounts {
                    pending: 7,
                    ..ShellCounts::default()
                },
                projects: Vec::new(),
            }
        })
    }

    fn open_studio(
        cx: &mut gpui_kit::TestAppContext,
        loader: CountsLoader,
    ) -> (gpui_kit::WindowHandle<Studio>, Entity<Studio>) {
        // 项目清单替身固定为空：计数重读断言不随环境 forge 根里的项目数漂移。
        // 空清单走 reload_projects 兜底首读；非空清单由默认选中承担首读，
        // 两者启动都恰读一次。
        open_studio_with_projects(cx, loader, Arc::new(|_, _| Vec::new()))
    }

    #[gpui_kit::test]
    fn drawer_toggles_flip_state_and_default_rail_is_icon_width(cx: &mut gpui_kit::TestAppContext) {
        let (_, studio) = open_studio(cx, counting_loader(&Arc::new(AtomicU64::new(0))));
        cx.run_until_parked();
        studio.read_with(cx, |studio, _| {
            assert!(studio.nav_collapsed());
            assert_eq!(studio.sidebar_width(), SIDEBAR_COLLAPSED_WIDTH);
            assert!(!studio.left_tree_collapsed());
            assert!(!studio.right_drawer_collapsed());
        });
        studio.update(cx, |studio, cx| {
            studio.toggle_left_tree(cx);
            studio.toggle_right_drawer(cx);
        });
        studio.read_with(cx, |studio, _| {
            assert!(studio.left_tree_collapsed());
            assert!(studio.right_drawer_collapsed());
        });
    }

    #[gpui_kit::test]
    fn secondary_b_and_shift_b_toggle_drawers_from_any_page(cx: &mut gpui_kit::TestAppContext) {
        let (window, studio) = open_studio(cx, counting_loader(&Arc::new(AtomicU64::new(0))));
        cx.run_until_parked();
        for (action, (left, right)) in [
            (shortcuts::Action::ToggleRightPanel, (false, true)),
            (shortcuts::Action::ToggleLeftPanel, (true, true)),
            (shortcuts::Action::ToggleLeftPanel, (false, true)),
            (shortcuts::Action::ToggleRightPanel, (false, false)),
        ] {
            let source = secondary_binding(action, shortcuts::Platform::current());
            let source = keystroke_source(source);
            cx.update_window(window.into(), |_, window, cx| {
                let key = Keystroke::parse_with_os(&source, cx.platform_info().os)
                    .expect("键位表映射为合法 keystroke");
                window.dispatch_keystroke(key, cx);
                window.render_frame(cx);
            })
            .expect("按键分发");
            studio.read_with(cx, |studio, _| {
                assert_eq!(studio.left_tree_collapsed(), left, "{action:?}");
                assert_eq!(studio.right_drawer_collapsed(), right, "{action:?}");
            });
        }
    }

    #[test]
    fn toggle_panel_keystrokes_follow_secondary_on_both_platforms() {
        assert_eq!(
            keystroke_source(secondary_binding(
                shortcuts::Action::ToggleLeftPanel,
                shortcuts::Platform::Macos
            )),
            "cmd-b"
        );
        assert_eq!(
            keystroke_source(secondary_binding(
                shortcuts::Action::ToggleLeftPanel,
                shortcuts::Platform::WindowsOrLinux
            )),
            "ctrl-b"
        );
        assert_eq!(
            keystroke_source(secondary_binding(
                shortcuts::Action::ToggleRightPanel,
                shortcuts::Platform::Macos
            )),
            "shift-cmd-b"
        );
        assert_eq!(
            keystroke_source(secondary_binding(
                shortcuts::Action::ToggleRightPanel,
                shortcuts::Platform::WindowsOrLinux
            )),
            "ctrl-shift-b"
        );
    }

    #[gpui_kit::test]
    fn statusbar_has_no_command_palette_hint_but_top_bar_does(cx: &mut gpui_kit::TestAppContext) {
        let calls = Arc::new(AtomicU64::new(0));
        let (window, _) = open_studio(cx, counting_loader(&calls));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let status_bar = window.find(ElementId::from("statusbar")).bounds();
            let palette_hint_in_status_bar = gpui_kit::base::test_support::texts(window)
                .into_iter()
                .filter(|text| text.visible() && status_bar.contains(&text.bounds().origin))
                .any(|text| {
                    let value = text.text();
                    value == "⌘K" || value == "命令面板" || value == "forge.db"
                });
            assert!(
                !palette_hint_in_status_bar,
                "状态栏不应显示「⌘K 命令面板」提示或常驻 forge.db"
            );
            let trigger = window.find(ElementId::from("palette-trigger"));
            assert!(trigger.visible(), "顶栏应常驻 ⌘K 快速跳转按钮");
            let trigger_bounds = trigger.bounds();
            assert!(
                trigger_bounds.origin.y < status_bar.origin.y,
                "⌘K 按钮应在顶栏而非状态栏"
            );
        })
        .expect("渲染失败");
    }

    #[test]
    fn project_status_dot_reflects_health_pending_and_bugs() {
        assert_eq!(project_status_dot(0, 0), DOT_NEUTRAL);
        assert_eq!(project_status_dot(1, 0), DOT_AMBER);
        assert_eq!(project_status_dot(0, 2), DOT_RED);
        assert_eq!(project_status_dot(1, 2), DOT_AMBER);
    }

    #[gpui_kit::test]
    fn statusbar_hides_cleared_pending_label_when_zero(cx: &mut gpui_kit::TestAppContext) {
        let zero_loader: CountsLoader = Arc::new(|_, _| ShellCountsLoad::default());
        let (window, _) = open_studio(cx, zero_loader);
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let has_cleared = gpui_kit::base::test_support::texts(window)
                .into_iter()
                .filter(gpui_kit::base::test_support::TextSnapshot::visible)
                .any(|text| text.text() == "待裁决已清空" || text.text() == "forge.db");
            assert!(
                !has_cleared,
                "待裁决为 0 时底栏不显示「待裁决已清空」或 forge.db"
            );
        })
        .expect("渲染失败");
    }

    #[gpui_kit::test]
    fn invalidate_reloads_exactly_once(cx: &mut gpui_kit::TestAppContext) {
        let calls = Arc::new(AtomicU64::new(0));
        let (window, studio) = open_studio(cx, counting_loader(&calls));
        cx.run_until_parked();
        studio.update(cx, |studio, _| {
            assert_eq!(studio.reload_count(), 1);
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            assert_eq!(studio.counts().pending, 7);
        });
        studio.update(cx, |studio, cx| {
            studio.invalidate(ShellStatus::Pending, cx);
        });
        cx.run_until_parked();
        studio.update(cx, |studio, _| {
            assert_eq!(studio.reload_count(), 2, "一次失效恰一次重读");
            assert_eq!(calls.load(Ordering::SeqCst), 2);
        });
        let _ = window;
    }

    #[gpui_kit::test]
    fn idle_five_seconds_reloads_nothing(cx: &mut gpui_kit::TestAppContext) {
        let calls = Arc::new(AtomicU64::new(0));
        let (window, studio) = open_studio(cx, counting_loader(&calls));
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("渲染失败");
        studio.update(cx, |studio, _| {
            assert_eq!(
                studio.reload_count(),
                1,
                "静置 5 s 无定时器无周期刷新，重读数不变"
            );
            assert_eq!(calls.load(Ordering::SeqCst), 1);
        });
    }

    #[gpui_kit::test]
    fn page_shell_status_emission_routes_to_invalidate(cx: &mut gpui_kit::TestAppContext) {
        let calls = Arc::new(AtomicU64::new(0));
        let (window, studio) = open_studio(cx, counting_loader(&calls));
        cx.run_until_parked();
        studio.update(cx, |studio, _| {
            studio.navigate(NavTarget::Overview, None);
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("渲染失败");
        studio.update(cx, |studio, cx| {
            let page = studio
                .page_view(PageId::Overview)
                .and_then(|view| {
                    view.downcast::<crate::pages::project::overview::OverviewPage>()
                        .ok()
                })
                .expect("概览页已挂载");
            page.update(cx, |_, cx| cx.emit(ShellStatus::Pending));
        });
        cx.run_until_parked();
        studio.update(cx, |studio, _| {
            assert_eq!(
                studio.reload_count(),
                2,
                "页面写径失效经订阅路由到 invalidate，恰 +1"
            );
        });
    }

    #[gpui_kit::test]
    fn switch_project_clears_views_and_resets_breadcrumb(cx: &mut gpui_kit::TestAppContext) {
        let calls = Arc::new(AtomicU64::new(0));
        let (window, studio) = open_studio(cx, counting_loader(&calls));
        cx.run_until_parked();
        studio.update(cx, |studio, _| {
            studio.navigate(NavTarget::Ledger, None);
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("渲染失败");
        studio.update(cx, |studio, _| {
            studio
                .page_view(PageId::Ledger)
                .expect("切换前台账页已挂载");
            assert_eq!(studio.current_page(), PageId::Ledger);
        });
        studio.update(cx, |studio, cx| {
            studio.switch_project("proj-b", cx);
        });
        cx.run_until_parked();
        studio.update(cx, |studio, _| {
            assert_eq!(studio.project_key(), Some("proj-b"));
            assert!(
                studio.page_view(PageId::Ledger).is_none(),
                "切换后已挂载视图被清空"
            );
            assert!(studio.nav_stack().is_empty(), "切换后导航栈清空");
            assert_eq!(studio.current_page(), PageId::Overview, "重建即回概览");
            let labels: Vec<String> = crumbs::crumbs(&crumb_nodes(
                studio.nav_stack(),
                studio.current_page(),
                |id: &str| studio.milestone_crumb_labels().get(id).cloned(),
            ))
            .into_iter()
            .map(|crumb| crumb.label)
            .collect();
            assert_eq!(labels, vec!["项目"], "面包屑回「项目」");
        });
    }

    #[gpui_kit::test]
    fn startup_defaults_to_first_project_and_loads_overview(cx: &mut gpui_kit::TestAppContext) {
        let calls = Arc::new(AtomicU64::new(0));
        let projects = vec![
            ProjectRow {
                key: "proj-a".to_owned(),
                title: "项目甲".to_owned(),
                path: String::new(),
                pending: 1,
                bugs: 0,
                running: 0,
            },
            ProjectRow {
                key: "proj-b".to_owned(),
                title: "项目乙".to_owned(),
                path: String::new(),
                pending: 0,
                bugs: 0,
                running: 0,
            },
        ];
        let projects = Arc::new(projects);
        let (window, studio) = open_studio_with_projects(cx, counting_loader(&calls), {
            let projects = Arc::clone(&projects);
            Arc::new(move |_, _| projects.as_ref().clone())
        });
        cx.run_until_parked();
        studio.update(cx, |studio, _| {
            assert_eq!(
                studio.project_key(),
                Some("proj-a"),
                "启动无选中项目时默认选中清单第一个"
            );
            assert_eq!(studio.current_page(), PageId::Overview, "默认加载概览页");
            assert_eq!(
                studio.reload_count(),
                1,
                "默认选中承担首读，启动后聚合计数恰读一次"
            );
        });
        let _ = window;
    }

    #[gpui_kit::test]
    fn switch_entries_all_park_seed_for_their_target_page(cx: &mut gpui_kit::TestAppContext) {
        let calls = Arc::new(AtomicU64::new(0));
        let (window, studio) = open_studio(cx, counting_loader(&calls));
        cx.run_until_parked();

        studio.update(cx, |studio, _| {
            studio.navigate(NavTarget::Ledger, None);
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("渲染失败");
        studio.update(cx, |studio, _| {
            studio
                .page_view(PageId::Ledger)
                .expect("台账页已挂载，制造待重置的旧视图");
        });

        // 路径一：面包屑回概览（jump_back(0)）。
        studio.update(cx, |studio, cx| {
            studio.jump_back(0, cx);
            let (page, seed) = studio
                .pending_seed
                .as_ref()
                .expect("jump_back 回概览也必 park seed");
            assert_eq!(*page, PageId::Overview);
            assert_eq!(seed.nav, None);
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("渲染失败");
        studio.update(cx, |studio, _| {
            assert_eq!(studio.pending_seed, None, "概览 seed 被挂载消费");
        });

        // 路径二：项目切换（switch_project → 回概览）。
        studio.update(cx, |studio, cx| {
            studio.switch_project("proj-b", cx);
            let (page, seed) = studio
                .pending_seed
                .as_ref()
                .expect("项目切换重建必 park 概览 seed");
            assert_eq!(*page, PageId::Overview);
            assert_eq!(seed.project_key.as_deref(), Some("proj-b"));
        });
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("渲染失败");
        studio.update(cx, |studio, _| {
            assert_eq!(studio.pending_seed, None, "概览 seed 被挂载消费");
        });

        // 路径三：toast 跳转（jump_for_toast → 落发起页）。
        studio.update(cx, |studio, cx| {
            studio.jump_for_toast("proj-a", PageId::Hooks, cx);
            let (page, seed) = studio
                .pending_seed
                .as_ref()
                .expect("toast 跳转落页必 park seed");
            assert_eq!(*page, PageId::Hooks);
            assert_eq!(seed.project_key.as_deref(), Some("proj-a"));
        });
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("渲染失败");
        studio.update(cx, |studio, _| {
            assert_eq!(studio.pending_seed, None, "发起页 seed 被挂载消费");
        });
        let _ = window;
    }

    #[gpui_kit::test]
    fn jump_for_toast_lands_on_project_page_without_project_reload(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let calls = Arc::new(AtomicU64::new(0));
        let project_reads = Arc::new(AtomicU64::new(0));
        let projects = vec![
            ProjectRow {
                key: "proj-a".to_owned(),
                title: "项目甲".to_owned(),
                path: String::new(),
                pending: 0,
                bugs: 0,
                running: 0,
            },
            ProjectRow {
                key: "proj-b".to_owned(),
                title: "项目乙".to_owned(),
                path: String::new(),
                pending: 0,
                bugs: 0,
                running: 0,
            },
        ];
        let projects = Arc::new(projects);
        let reads = Arc::clone(&project_reads);
        let (window, studio) = open_studio_with_projects(cx, counting_loader(&calls), {
            Arc::new(move |_, _| {
                reads.fetch_add(1, Ordering::SeqCst);
                projects.as_ref().clone()
            })
        });
        cx.run_until_parked();
        studio.update(cx, |studio, _| {
            studio.navigate(NavTarget::Ledger, None);
        });
        let mut reloads_before = 0;
        studio.update(cx, |studio, _| {
            studio.navigate(NavTarget::Ledger, None);
            reloads_before = studio.reload_count();
        });
        let reads_before = project_reads.load(Ordering::SeqCst);
        studio.update(cx, |studio, cx| {
            studio.jump_for_toast("proj-b", PageId::Hooks, cx);
        });
        cx.run_until_parked();
        studio.update(cx, |studio, _| {
            assert_eq!(studio.project_key(), Some("proj-b"), "落到目标项目");
            assert_eq!(studio.current_page(), PageId::Hooks, "落在发起页");
            assert!(
                studio.page_view(PageId::Overview).is_none(),
                "不回概览、不挂概览视图"
            );
            assert!(studio.page_view(PageId::Ledger).is_none(), "旧项目视图作废");
            assert!(studio.nav_stack().is_empty(), "导航栈清空");
            assert_eq!(
                studio.reload_count(),
                reloads_before + 1,
                "jump 触发一次壳计数重读"
            );
            assert_eq!(
                project_reads.load(Ordering::SeqCst),
                reads_before,
                "不重读项目清单"
            );
        });
        let _ = window;
    }

    fn open_studio_with_projects(
        cx: &mut gpui_kit::TestAppContext,
        loader: CountsLoader,
        load_projects: ProjectListSource,
    ) -> (gpui_kit::WindowHandle<Studio>, Entity<Studio>) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut entity = None;
        let window = cx.add_window(|_, cx| {
            let studio = Studio::with_loaders(
                loader,
                load_projects,
                Arc::new(|_, _| ProjectCounts::default()),
                cx,
            );
            entity = Some(cx.entity());
            studio
        });
        let entity = entity.expect("壳实体应在开窗时构造");
        (window, entity)
    }

    #[gpui_kit::test]
    fn sync_tree_and_crumbs_resolves_ownership_and_highlights_rail(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use crate::common::wire::{MilestoneNode, RoadmapNode, SpecNode, TreeStatus};

        let calls = Arc::new(AtomicU64::new(0));
        let (window, studio) = open_studio(cx, counting_loader(&calls));
        cx.run_until_parked();
        studio.update(cx, |studio, cx| {
            let rail = studio.ensure_rail(cx);
            rail.update(cx, |rail, cx| {
                rail.set_model(
                    TreeRailModel {
                        roadmaps: vec![RoadmapNode {
                            slug: "rm-1".to_owned(),
                            title: "路线图 1".to_owned(),
                            status: TreeStatus::Running,
                            milestones: vec![MilestoneNode {
                                id: "ms-1".to_owned(),
                                seq: 1,
                                title: "首阶段".to_owned(),
                                status: TreeStatus::Running,
                                specs: vec![SpecNode {
                                    slug: "spec-1".to_owned(),
                                    title: "规格 1".to_owned(),
                                    status: TreeStatus::Running,
                                    ac_done: 1,
                                    ac_total: 2,
                                }],
                            }],
                        }],
                        ..TreeRailModel::default()
                    },
                    cx,
                );
            });
            studio.navigate(
                NavTarget::SpecDetail {
                    slug: "spec-1".to_owned(),
                    view: SpecView::AcLink,
                },
                None,
            );
            studio.sync_tree_and_crumbs(cx);
            let labels: Vec<String> = crumbs::crumbs(&crumb_nodes(
                studio.nav_stack(),
                studio.current_page(),
                |id: &str| studio.milestone_crumb_labels().get(id).cloned(),
            ))
            .into_iter()
            .map(|crumb| crumb.label)
            .collect();
            assert_eq!(labels, vec!["项目", "rm-1", "M1 · 首阶段", "spec-1"]);
            let selected = studio
                .rail()
                .and_then(|rail| rail.read(cx).selected().cloned());
            assert_eq!(
                selected,
                Some(TreeRowKey::Spec {
                    slug: "spec-1".to_owned(),
                    standalone: false,
                })
            );
        });
        let _ = window;
    }

    #[gpui_kit::test]
    fn subscriptions_do_not_leak_across_page_rebuilds(cx: &mut gpui_kit::TestAppContext) {
        let calls = Arc::new(AtomicU64::new(0));
        let (window, studio) = open_studio(cx, counting_loader(&calls));
        cx.run_until_parked();
        for _ in 0..3 {
            studio.update(cx, |studio, _| {
                studio.navigate(NavTarget::Overview, None);
            });
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
            })
            .expect("渲染失败");
            studio.update(cx, |studio, _| {
                studio.navigate(NavTarget::Ledger, None);
            });
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
            })
            .expect("渲染失败");
        }
        studio.update(cx, |studio, _| {
            assert!(
                studio.subscriptions.len() <= 2,
                "按 PageId 覆盖订阅，不随重建累积"
            );
        });
    }

    #[gpui_kit::test]
    fn switch_project_clears_milestone_crumb_labels(cx: &mut gpui_kit::TestAppContext) {
        let calls = Arc::new(AtomicU64::new(0));
        let (_window, studio) = open_studio(cx, counting_loader(&calls));
        cx.run_until_parked();
        studio.update(cx, |studio, cx| {
            studio.invalidate(
                ShellStatus::Crumb {
                    id: "ms-1".to_owned(),
                    label: "M1 · 首阶段".to_owned(),
                },
                cx,
            );
            assert_eq!(
                studio
                    .milestone_crumb_labels()
                    .get("ms-1")
                    .map(String::as_str),
                Some("M1 · 首阶段")
            );
            studio.switch_project("proj-b", cx);
        });
        cx.run_until_parked();
        studio.read_with(cx, |studio, _| {
            assert!(studio.milestone_crumb_labels().is_empty());
        });
    }

    fn press_list_key(
        window: gpui_kit::WindowHandle<Studio>,
        key: &'static str,
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update_window(window.into(), |_, window, cx| {
            let key = Keystroke::parse_with_os(key, cx.platform_info().os)
                .expect("列表键位映射为合法 keystroke");
            window.dispatch_keystroke(key, cx);
            window.render_frame(cx);
        })
        .expect("列表按键分发");
    }

    fn visible_cards(
        window: gpui_kit::WindowHandle<Studio>,
        cx: &mut gpui_kit::TestAppContext,
    ) -> (usize, Option<usize>) {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let mut count = 0;
            let mut selected = None;
            while window.try_find(card_id(count)).is_some() {
                if selected.is_none()
                    && window
                        .try_find(ElementId::from(SharedString::from(format!(
                            "entry-card-active-{count}"
                        ))))
                        .is_some()
                {
                    selected = Some(count);
                }
                count += 1;
            }
            (count, selected)
        })
        .expect("读取列表可见条目")
    }

    fn click_card(
        window: gpui_kit::WindowHandle<Studio>,
        ix: usize,
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(card_id(ix), cx);
            window.render_frame(cx);
        })
        .expect("点击条目卡");
    }

    fn card_id(ix: usize) -> ElementId {
        ElementId::from(SharedString::from(format!("entry-card-{ix}")))
    }

    fn expect_card_inside_list(
        window: gpui_kit::WindowHandle<Studio>,
        list: &'static str,
        ix: usize,
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let list = window.find(ElementId::from(list)).bounds();
            let card = window.find(card_id(ix)).bounds();
            assert!(
                card.origin.y >= list.origin.y
                    && card.origin.y + card.size.height <= list.origin.y + list.size.height,
                "焦点项 {ix} 应滚入视口：list {list:?} card {card:?}"
            );
        })
        .expect("焦点项视口断言");
    }

    #[gpui_kit::test]
    fn skills_list_arrow_keys_move_focus_and_enter_opens_only_when_list_focused(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (window, studio) = open_studio(cx, counting_loader(&Arc::new(AtomicU64::new(0))));
        cx.run_until_parked();
        studio.update(cx, |studio, _| studio.open_page(PageId::Skills));
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .expect("首帧渲染");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .expect("扫描回流后渲染");
        let (count, _) = visible_cards(window, cx);
        assert!(count >= 4, "断言需可回绕列表，实际 {count} 项");
        let last = count - 1;

        click_card(window, 0, cx);
        assert_eq!(visible_cards(window, cx).1, Some(0));
        press_list_key(window, "down", cx);
        assert_eq!(visible_cards(window, cx).1, Some(1));
        expect_card_inside_list(window, "skill-list", 1, cx);
        press_list_key(window, "up", cx);
        assert_eq!(visible_cards(window, cx).1, Some(0));
        press_list_key(window, "up", cx);
        assert_eq!(visible_cards(window, cx).1, Some(last), "端点回绕");
        expect_card_inside_list(window, "skill-list", last, cx);
        press_list_key(window, "enter", cx);
        assert_eq!(
            visible_cards(window, cx).1,
            Some(last),
            "回车打开当前焦点项"
        );

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("skills-search-input", cx);
            window.render_frame(cx);
        })
        .expect("聚焦搜索框");
        press_list_key(window, "down", cx);
        assert_eq!(
            visible_cards(window, cx).1,
            Some(last),
            "搜索框内的方向键归输入框，不移动列表焦点"
        );
    }

    #[gpui_kit::test]
    fn experts_list_arrow_keys_move_focus(cx: &mut gpui_kit::TestAppContext) {
        let (window, studio) = open_studio(cx, counting_loader(&Arc::new(AtomicU64::new(0))));
        cx.run_until_parked();
        studio.update(cx, |studio, _| studio.open_page(PageId::Experts));
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .expect("首帧渲染");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .expect("扫描回流后渲染");
        let (count, _) = visible_cards(window, cx);
        assert!(count >= 2, "断言需至少两项，实际 {count} 项");

        click_card(window, 0, cx);
        assert_eq!(visible_cards(window, cx).1, Some(0));
        press_list_key(window, "down", cx);
        assert_eq!(visible_cards(window, cx).1, Some(1));
        expect_card_inside_list(window, "expert-list", 1, cx);
    }

    fn open_studio_for_home(
        home: &Path,
        cx: &mut gpui_kit::TestAppContext,
    ) -> (
        gpui_kit::WindowHandle<gpui_kit::component::Root>,
        Entity<Studio>,
        SharedReader,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let reader = production_reader(home);
        let mut studio_entity = None;
        let window = cx.add_window(|window, cx| {
            let studio = cx.new(|cx| {
                Studio::with_loaders(
                    counting_loader(&Arc::new(AtomicU64::new(0))),
                    Arc::new(|_, _| Vec::new()),
                    Arc::new(|_, _| ProjectCounts::default()),
                    cx,
                )
            });
            studio_entity = Some(studio.clone());
            gpui_kit::component::Root::new(studio, window, cx)
        });
        let studio = studio_entity.expect("壳实体应在开窗时构造");
        cx.update(|cx| {
            cx.set_global(crate::studio_read::StudioReaderHandle(Arc::clone(&reader)));
        });
        cx.run_until_parked();
        (window, studio, reader)
    }

    fn seed_open_bug(home: &Path) -> (forge_project::service::BugService, String) {
        use forge_infra::ports::{CommandRunner, RunError, RunOutput};
        use forge_project::service::{BugService, RecordBugInput, SessionContext};

        struct NoopRunner;
        impl CommandRunner for NoopRunner {
            fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
                Err(RunError {
                    message: "unused".to_owned(),
                    timed_out: false,
                })
            }
        }

        let conn = forge_compose::open_forge_db(home, &TestClock).expect("建临时库");
        conn.lock()
            .expect("连接锁")
            .execute(
                "INSERT OR IGNORE INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
                 VALUES ('p-a', 'proj-a', '项目甲', '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                [],
            )
            .expect("预置项目行");
        let bugs =
            BugService::from_parts(Arc::clone(&conn), Arc::new(NoopRunner), Arc::new(TestClock));
        let recorded = bugs
            .record_bug(
                &RecordBugInput {
                    branch: None,
                    commit_hash: None,
                    project_key: "proj-a".to_owned(),
                    summary: "缓存失效测试缺陷".to_owned(),
                    bug_desc: "描述".to_owned(),
                    trigger_desc: "触发".to_owned(),
                    expected: "预期".to_owned(),
                    actual: "实际".to_owned(),
                    suspected: None,
                    error_type: None,
                    recurrence_of: None,
                    source_task_id: None,
                    container_slug: None,
                },
                &SessionContext::default(),
            )
            .expect("记 bug");
        (bugs, recorded.card.row.id)
    }

    #[gpui_kit::test]
    fn bug_card_invalidation_reloads_updated_status_on_reopen(cx: &mut gpui_kit::TestAppContext) {
        use forge_project::service::{BugOutcome, ResolveBugInput, SessionContext};

        let home = tempfile::tempdir().expect("临时根");
        let (bugs, bug_id) = seed_open_bug(home.path());

        let (window, studio, reader) = open_studio_for_home(home.path(), cx);
        studio.update(cx, |studio, _| {
            studio.forge_root = home.path().to_path_buf();
            studio.reader = Arc::clone(&reader);
            studio.project_key = Some("proj-a".to_owned());
            studio.navigate(NavTarget::Ledger, None);
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("渲染台账页");
        cx.run_until_parked();

        let ledger = studio.read_with(cx, |studio, _| {
            studio
                .page_view(PageId::Ledger)
                .expect("台账页已挂载")
                .downcast::<crate::pages::project::ledger::LedgerPage>()
                .expect("类型匹配")
        });
        ledger.update(cx, |page, cx| {
            page.open_bug_target(&bug_id, cx);
            assert_eq!(
                page.bug_detail()
                    .expect("首次打开应命中读面")
                    .card
                    .row
                    .bug_status,
                forge_project::BugStatus::Open
            );
        });

        bugs.resolve_bug(
            &ResolveBugInput {
                project_key: "proj-a".to_owned(),
                bug_id: bug_id.clone(),
                outcome: BugOutcome::Fixed,
                commit_hash: Some("0123456789abcdef0123456789abcdef01234567".to_owned()),
                fix_approach: Some("修复并验证".to_owned()),
                unresolved_reason: None,
                close_kind: None,
                close_reason: None,
                duplicate_of: None,
            },
            &SessionContext::default(),
        )
        .expect("解决 bug");

        ledger.update(cx, |_, cx| {
            cx.emit(ShellStatus::BugCard {
                bug_id: bug_id.clone(),
            });
        });
        cx.run_until_parked();

        ledger.update(cx, |page, cx| {
            page.open_bug_target(&bug_id, cx);
            assert_eq!(
                page.bug_detail()
                    .expect("失效后重开应读取新状态")
                    .card
                    .row
                    .bug_status,
                forge_project::BugStatus::Fixed
            );
        });
    }

    #[gpui_kit::test]
    fn escape_clears_clicked_milestone_pin(cx: &mut gpui_kit::TestAppContext) {
        use crate::pages::project::milestone::MilestonePage;
        use crate::pages::project::milestone_data::module_ac_node;
        use forge_infra::ports::Clock as _;
        use forge_spec::milestone::CreateMilestoneInput;
        use forge_spec::roadmap::{AcEntryInput, CreateRoadmapInput};
        use forge_spec::service::SpecService;

        let home = tempfile::tempdir().expect("临时根");
        let conn = forge_compose::open_forge_db(home.path(), &TestClock).expect("建临时库");
        let specs = SpecService::from_shared(conn);
        let roadmap = specs
            .create_roadmap(
                &CreateRoadmapInput {
                    project_key: "proj-a".to_owned(),
                    slug: "rm-a".to_owned(),
                    title: "路线图".to_owned(),
                    brief: None,
                    ac_entries: Some(vec![AcEntryInput {
                        id: Some("R-AC1".to_owned()),
                        criterion: "产品判据".to_owned(),
                        address: None,
                    }]),
                },
                TestClock.now(),
            )
            .expect("建路线图");
        let milestone = specs
            .create_milestone(
                &CreateMilestoneInput {
                    roadmap_id: roadmap.id,
                    title: "里程碑".to_owned(),
                    brief: None,
                    ac_entries: Some(vec![forge_spec::milestone::AcEntryInput {
                        id: Some("M1-AC1".to_owned()),
                        criterion: "模块判据".to_owned(),
                        address: Some("R-AC1".to_owned()),
                    }]),
                },
                TestClock.now(),
            )
            .expect("建里程碑");

        let (window, studio, reader) = open_studio_for_home(home.path(), cx);
        studio.update(cx, |studio, cx| {
            studio.forge_root = home.path().to_path_buf();
            studio.reader = reader;
            studio.project_key = Some("proj-a".to_owned());
            studio.navigate(
                NavTarget::Milestone {
                    roadmap: "rm-a".to_owned(),
                    id: milestone.id,
                },
                None,
            );
            cx.notify();
        });
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .expect("渲染里程碑");
        cx.run_until_parked();

        let page = studio.read_with(cx, |studio, _| {
            studio
                .page_view(PageId::RoadmapXray)
                .expect("里程碑页已挂载")
                .downcast::<MilestonePage>()
                .expect("类型匹配")
        });
        assert_eq!(page.read_with(cx, |page, _| page.milestone().pin), None);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("ms-node-1000000", cx);
            window.render_frame(cx);
        })
        .expect("点击模块 AC");
        assert_eq!(
            page.read_with(cx, |page, _| page.milestone().pin),
            Some(module_ac_node(0))
        );

        press_in_window(window, "escape", cx);
        assert_eq!(page.read_with(cx, |page, _| page.milestone().pin), None);
        assert_eq!(
            page.read_with(cx, |page, _| page.milestone().hover_anchor),
            None
        );
        assert!(!studio.read_with(cx, |studio, _| studio.right_drawer_collapsed()));
        press_in_window(window, "escape", cx);
        assert!(!studio.read_with(cx, |studio, _| studio.right_drawer_collapsed()));
    }

    fn assert_spec_escape_layers(
        window: gpui_kit::WindowHandle<gpui_kit::component::Root>,
        studio: &Entity<Studio>,
        spec_page: &Entity<crate::pages::project::spec_detail::SpecDetailPage>,
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("node-ac-1", cx);
            window.render_frame(cx);
        })
        .expect("点击 AC 锁定高亮");
        assert!(spec_page.read_with(
            cx,
            crate::pages::project::spec_detail::SpecDetailPage::has_pin
        ));
        press_in_window(window, "escape", cx);
        assert!(!spec_page.read_with(
            cx,
            crate::pages::project::spec_detail::SpecDetailPage::has_pin
        ));
        assert!(!studio.read_with(cx, |studio, _| studio.right_drawer_collapsed()));

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("sd-kpi-done", cx);
            window.render_frame(cx);
        })
        .expect("点击规格 KPI");
        assert_eq!(
            spec_page.read_with(cx, |page, _| page.kpi_filter()),
            Some(crate::pages::project::detail_data::KpiKind::Done)
        );
        press_in_window(window, "escape", cx);
        assert!(spec_page.read_with(cx, |page, _| page.kpi_filter().is_none()));
        assert!(!studio.read_with(cx, |studio, _| studio.right_drawer_collapsed()));
        press_in_window(window, "escape", cx);
        assert!(studio.read_with(cx, |studio, _| studio.right_drawer_collapsed()));
    }

    #[gpui_kit::test]
    fn spec_detail_card_invalidation_reloads_updated_status_on_reopen(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use forge_infra::ports::Clock as _;
        use forge_spec::doc_writer::FsDocWriter;
        use forge_spec::machines::SpecStatus;
        use forge_spec::service::SpecService;
        use forge_spec::specs::{CreateSpecInput, GoalInput, TransitionActor, TransitionSpecInput};

        let home = tempfile::tempdir().expect("临时根");
        let conn = forge_compose::open_forge_db(home.path(), &TestClock).expect("建临时库");
        let specs = SpecService::from_shared(conn);
        let writer = FsDocWriter {
            project_root: home.path().join("project"),
        };
        specs
            .create_spec(
                &CreateSpecInput {
                    project_key: "proj-a".to_owned(),
                    slug: "spec-a".to_owned(),
                    title: "缓存失效测试规格".to_owned(),
                    tiers: None,
                    goals: vec![GoalInput {
                        title: "G1".to_owned(),
                        brief: None,
                        acs: vec!["AC1".to_owned()],
                    }],
                    doc_rel_path: None,
                    doc_content: None,
                    milestone_id: None,
                },
                &writer,
                TestClock.now(),
            )
            .expect("建 spec");

        let (window, studio, reader) = open_studio_for_home(home.path(), cx);
        studio.update(cx, |studio, _| {
            studio.forge_root = home.path().to_path_buf();
            studio.reader = Arc::clone(&reader);
            studio.project_key = Some("proj-a".to_owned());
            studio.navigate(
                NavTarget::SpecDetail {
                    slug: "spec-a".to_owned(),
                    view: SpecView::AcLink,
                },
                None,
            );
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("渲染规格详情页");
        cx.run_until_parked();

        let spec_page = studio.read_with(cx, |studio, _| {
            studio
                .page_view(PageId::SpecDetail)
                .expect("规格详情页已挂载")
                .downcast::<crate::pages::project::spec_detail::SpecDetailPage>()
                .expect("类型匹配")
        });
        spec_page.read_with(cx, |page, _| {
            assert_eq!(
                page.spec().expect("首次打开应读到规格").head.status,
                "draft"
            );
        });

        assert_spec_escape_layers(window, &studio, &spec_page, cx);

        specs
            .transition_spec(
                &TransitionSpecInput {
                    project_key: "proj-a".to_owned(),
                    slug: "spec-a".to_owned(),
                    to: SpecStatus::AwaitingApproval,
                    note: None,
                    actor: TransitionActor::PluginTool,
                },
                &writer,
                TestClock.now(),
            )
            .expect("流转 spec");

        studio.update(cx, |studio, cx| {
            studio.invalidate(
                ShellStatus::SpecDetailCard {
                    slug: "spec-a".to_owned(),
                },
                cx,
            );
        });
        cx.run_until_parked();

        spec_page.read_with(cx, |page, _| {
            assert_eq!(
                page.spec().expect("失效后重读应取到新状态").head.status,
                "awaiting_approval"
            );
        });
    }

    #[gpui_kit::test]
    fn sidebar_settings_opens_readonly_page(cx: &mut gpui_kit::TestAppContext) {
        let calls = Arc::new(AtomicU64::new(0));
        let (window, studio) = open_studio(cx, counting_loader(&calls));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(ElementId::from("nav-rail-settings"), cx);
            window.render_frame(cx);
        })
        .expect("点击设置后渲染");
        cx.run_until_parked();
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.current_page(), PageId::Settings);
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let page = window
                .try_find(ElementId::from("settings-page"))
                .expect("设置页应挂载并可查询");
            assert!(page.bounds().size.width > px(0.));
        })
        .expect("查询设置页");
    }

    #[gpui_kit::test]
    fn switch_project_in_agent_domain_stays_on_current_page(cx: &mut gpui_kit::TestAppContext) {
        let calls = Arc::new(AtomicU64::new(0));
        let (window, studio) = open_studio(cx, counting_loader(&calls));
        cx.run_until_parked();
        let agent_pages = [
            PageId::Integration,
            PageId::Skills,
            PageId::Experts,
            PageId::Mcp,
            PageId::Hooks,
        ];
        for (ix, page) in agent_pages.into_iter().enumerate() {
            let next_project = if ix % 2 == 0 { "proj-b" } else { "proj-a" };
            studio.update(cx, |studio, cx| {
                studio.open_page(page);
                studio.switch_project(next_project, cx);
                assert_eq!(
                    studio.current_page(),
                    page,
                    "Agent 域页面 {page:?} 切项目应留在当前页"
                );
                let (seeded_page, seed) = studio
                    .pending_seed
                    .as_ref()
                    .expect("切项目后应为当前 Agent 页准备刷新上下文的 seed");
                assert_eq!(*seeded_page, page);
                assert_eq!(seed.project_key.as_deref(), Some(next_project));
            });
            cx.run_until_parked();
            let _ = window;
        }
    }

    #[gpui_kit::test]
    fn agent_sidebar_collapses_to_one_entry_and_subnav_switches_segments(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let calls = Arc::new(AtomicU64::new(0));
        let (window, studio) = open_studio(cx, counting_loader(&calls));
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let agent_btn = window
                .try_find(ElementId::from("nav-btn-10"))
                .expect("Agent 侧栏入口应在场");
            assert!(agent_btn.bounds().size.width > px(0.));
            assert!(window.try_find(ElementId::from("nav-btn-20")).is_none());
            assert!(window.try_find(ElementId::from("nav-btn-30")).is_none());
            assert!(window.try_find(ElementId::from("nav-btn-40")).is_none());
            assert!(window.try_find(ElementId::from("nav-btn-50")).is_none());
            window.click(ElementId::from("nav-btn-10"), cx);
            window.render_frame(cx);
        })
        .expect("点击 Agent 侧栏入口");
        cx.run_until_parked();

        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.current_page(), PageId::Integration);
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let subnav_bar = window
                .try_find(ElementId::from("agent-subnav-bar"))
                .expect("Agent 页应显示五段切换栏");
            assert!(subnav_bar.bounds().size.width > px(0.));
        })
        .expect("Agent 页应显示五段切换");

        studio.update(cx, |studio, cx| {
            studio.navigate(
                NavTarget::AgentIntegration {
                    highlight: Some("my-skill".to_owned()),
                },
                None,
            );
            assert_eq!(studio.current_page(), PageId::Integration);
            let (page, seed) = studio.pending_seed.as_ref().expect("应携带高亮 seed");
            assert_eq!(*page, PageId::Integration);
            assert_eq!(
                seed.nav,
                Some(NavTarget::AgentIntegration {
                    highlight: Some("my-skill".to_owned())
                })
            );
            studio.open_page(PageId::Skills);
            studio.jump_back(0, cx);
            assert_eq!(studio.current_page(), PageId::Integration);
        });
    }

    #[gpui_kit::test]
    fn selected_agent_propagates_across_five_agent_segments(cx: &mut gpui_kit::TestAppContext) {
        let calls = Arc::new(AtomicU64::new(0));
        let (_window, studio) = open_studio(cx, counting_loader(&calls));
        cx.run_until_parked();
        studio.update(cx, |studio, cx| {
            studio.invalidate(ShellStatus::SelectAgent("Codex".to_string()), cx);
            assert_eq!(studio.selected_agent(), Some("Codex"));
            for target in [
                NavTarget::AgentIntegration { highlight: None },
                NavTarget::Selection(SelectionKind::Skill),
                NavTarget::Selection(SelectionKind::Expert),
                NavTarget::AgentMcp,
                NavTarget::AgentHooks { expand: None },
            ] {
                studio.navigate(target, None);
                let seed = studio.current_seed(None, None);
                assert_eq!(seed.selected_agent.as_deref(), Some("Codex"));
            }
        });
    }

    #[gpui_kit::test]
    fn agent_subnav_renders_import_and_new_and_guards_dirty_leave(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let home = tempfile::tempdir().expect("临时根");
        forge_compose::open_forge_db(home.path(), &TestClock).expect("建临时库");
        let (window, studio, _reader) = open_studio_for_home(home.path(), cx);
        studio.update(cx, |studio, _| {
            studio.open_page(PageId::Skills);
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find(ElementId::from("skill-import")).visible());
            assert!(window.find(ElementId::from("skill-new")).visible());
        })
        .expect("技能页分段栏应渲染导入与新建按钮");

        cx.update_window(window.into(), |_, window, cx| {
            window.click(ElementId::from("skill-new"), cx);
            window.render_frame(cx);
            studio.update(cx, |studio, cx| {
                studio.guarded_open_page(PageId::Experts, window, cx);
            });
            window.render_frame(cx);
        })
        .expect("无改动切换分段");
        studio.read_with(cx, |studio, cx| {
            assert_eq!(studio.current_page(), PageId::Experts);
            assert!(!EscapeExits::has_active(EscapeLayer::Edit, None, cx));
        });

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find(ElementId::from("expert-import")).visible());
            assert!(window.find(ElementId::from("expert-new")).visible());
            window.click(ElementId::from("expert-new"), cx);
            window.render_frame(cx);
            window.click(ElementId::from("expert-edit-name"), cx);
            window.input("dirty-expert", cx);
        })
        .expect("输入未保存专家草稿");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            studio.update(cx, |studio, cx| {
                studio.guarded_open_page(PageId::Skills, window, cx);
            });
            window.render_frame(cx);
            assert!(
                window
                    .find(ElementId::from("unsaved-guard-discard"))
                    .visible(),
                "有未保存改动时应弹出确认框"
            );
        })
        .expect("有改动切换分段应弹出确认框");
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.current_page(), PageId::Experts);
        });
    }

    #[gpui_kit::test]
    fn crumbs_bar_and_statusbar_pending_guard_dirty_capability_edit(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let home = tempfile::tempdir().expect("临时根");
        forge_compose::open_forge_db(home.path(), &TestClock).expect("建临时库");
        let (window, studio, _reader) = open_studio_for_home(home.path(), cx);
        studio.update(cx, |studio, _| {
            studio.counts.pending = 1;
            studio.open_page(PageId::Experts);
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("首帧渲染专家页");

        cx.update_window(window.into(), |_, window, cx| {
            window.click(ElementId::from("expert-new"), cx);
            window.render_frame(cx);
            window.click(ElementId::from("expert-edit-name"), cx);
            window.input("dirty-expert", cx);
        })
        .expect("输入未保存专家草稿");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            studio.update(cx, |studio, cx| {
                studio.guarded_jump_back(0, window, cx);
            });
            window.render_frame(cx);
            assert!(
                window
                    .find(ElementId::from("unsaved-guard-discard"))
                    .visible(),
                "面包屑回跳遇到脏编辑态应弹出确认框"
            );
        })
        .expect("面包屑脏检查弹框");
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.current_page(), PageId::Experts);
        });

        cx.update_window(window.into(), |_, window, cx| {
            window.click(ElementId::from("unsaved-guard-discard"), cx);
            window.render_frame(cx);
        })
        .expect("确认放弃后回到集成页");
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.current_page(), PageId::Integration);
        });

        studio.update(cx, |studio, _| {
            studio.open_page(PageId::Experts);
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(ElementId::from("expert-new"), cx);
            window.render_frame(cx);
            window.click(ElementId::from("expert-edit-name"), cx);
            window.input("dirty-expert", cx);
        })
        .expect("再次输入未保存专家草稿");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.click(ElementId::from("statusbar-pending"), cx);
            window.render_frame(cx);
            assert!(
                window
                    .find(ElementId::from("unsaved-guard-discard"))
                    .visible(),
                "状态栏待裁决点击遇到脏编辑态应弹出确认框"
            );
        })
        .expect("状态栏待裁决脏检查弹框");
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.current_page(), PageId::Experts);
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.click(ElementId::from("unsaved-guard-discard"), cx);
            window.render_frame(cx);
        })
        .expect("确认放弃后切到概览");
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.current_page(), PageId::Overview);
        });
    }

    #[gpui_kit::test]
    fn project_switch_guards_dirty_capability_edit(cx: &mut gpui_kit::TestAppContext) {
        let home = tempfile::tempdir().expect("临时根");
        forge_compose::open_forge_db(home.path(), &TestClock).expect("建临时库");
        let (window, studio, _reader) = open_studio_for_home(home.path(), cx);
        studio.update(cx, |studio, _| {
            studio.projects = vec![
                ProjectRow {
                    key: "proj-a".into(),
                    title: "甲项目".into(),
                    path: "/tmp/proj-a".into(),
                    ..ProjectRow::default()
                },
                ProjectRow {
                    key: "proj-b".into(),
                    title: "乙项目".into(),
                    path: "/tmp/proj-b".into(),
                    ..ProjectRow::default()
                },
            ];
            studio.project_key = Some("proj-a".into());
            studio.open_page(PageId::Skills);
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
        })
        .expect("首帧渲染技能页");

        cx.update_window(window.into(), |_, window, cx| {
            window.click(ElementId::from("skill-new"), cx);
            window.render_frame(cx);
            studio.update(cx, |studio, cx| {
                studio.guarded_switch_project("proj-b".into(), window, cx);
            });
            window.render_frame(cx);
        })
        .expect("无改动切项目");
        studio.read_with(cx, |studio, cx| {
            assert_eq!(studio.project_key.as_deref(), Some("proj-b"));
            assert!(!EscapeExits::has_active(EscapeLayer::Edit, None, cx));
        });

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(ElementId::from("skill-new"), cx);
            window.render_frame(cx);
            window.click(ElementId::from("skill-edit-name"), cx);
            window.input("dirty-skill", cx);
        })
        .expect("输入未保存技能草稿");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            studio.update(cx, |studio, cx| {
                studio.guarded_switch_project("proj-a".into(), window, cx);
            });
            window.render_frame(cx);
            assert!(
                window
                    .find(ElementId::from("unsaved-guard-discard"))
                    .visible(),
                "有未保存改动切项目应弹出确认框"
            );
        })
        .expect("有改动切项目弹确认框");
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.project_key.as_deref(), Some("proj-b"));
        });

        cx.update_window(window.into(), |_, window, cx| {
            window.click(ElementId::from("unsaved-guard-discard"), cx);
            window.render_frame(cx);
        })
        .expect("确认放弃后切到目标项目");
        studio.read_with(cx, |studio, cx| {
            assert_eq!(studio.project_key.as_deref(), Some("proj-a"));
            assert!(!EscapeExits::has_active(EscapeLayer::Edit, None, cx));
        });
    }

    #[test]
    fn report_placement_failure_emits_one_line_per_error_code() {
        use std::sync::Mutex;

        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink: ReadDiagSink = Arc::new({
            let lines = Arc::clone(&lines);
            move |line: &str| lines.lock().expect("诊断捕获锁").push(line.to_owned())
        });
        for (code, expected_code) in [
            (
                forge_infra::forge_home::PlaceErrorCode::RootNotWritable,
                "root-not-writable",
            ),
            (
                forge_infra::forge_home::PlaceErrorCode::SourceRead,
                "source-read",
            ),
            (forge_infra::forge_home::PlaceErrorCode::Digest, "digest"),
            (forge_infra::forge_home::PlaceErrorCode::Replace, "replace"),
        ] {
            let error = PlaceError {
                code,
                path: Path::new("/forge-home/bin").join("forge"),
                source: std::io::Error::other("disk full"),
            };
            report_placement_failure(&sink, &error);
            let lines = lines.lock().expect("诊断捕获锁");
            let last = lines.last().expect("每个错误码恰记一条");
            assert_eq!(
                last,
                &format!(
                    "studio-read degraded: face=forge-cli-placement project=- code={expected_code} detail={}：disk full\n",
                    error.path.display()
                )
            );
        }
        assert_eq!(lines.lock().expect("诊断捕获锁").len(), 4);
    }

    fn back(studio: &mut Studio) {
        let target = studio
            .history_target(NavDirection::Back)
            .expect("有后退目标");
        studio.step_history(NavDirection::Back, target);
    }

    fn forward(studio: &mut Studio) {
        let target = studio
            .history_target(NavDirection::Forward)
            .expect("有前进目标");
        studio.step_history(NavDirection::Forward, target);
    }

    #[test]
    fn history_starts_empty_and_repeated_page_click_adds_no_entry() {
        let mut studio = studio();
        assert!(!studio.can_go(NavDirection::Back));
        assert!(!studio.can_go(NavDirection::Forward));
        assert!(studio.history_target(NavDirection::Back).is_none());

        studio.open_page(PageId::Ledger);
        studio.open_page(PageId::Ledger);
        assert!(studio.can_go(NavDirection::Back));

        back(&mut studio);
        assert_eq!(studio.current, PageId::Overview, "重复点同一页只记一条");
        assert!(!studio.can_go(NavDirection::Back));
    }

    #[test]
    fn history_back_and_forward_restore_page_crumbs_and_selection() {
        let mut studio = studio();
        let spec = NavTarget::SpecDetail {
            slug: "studio-shell-common".into(),
            view: SpecView::AcLink,
        };
        studio.navigate(spec.clone(), None);
        studio.navigate(nav(SelectionKind::Skill, "to-spec"), Some("to-spec".into()));
        assert!(!studio.can_go(NavDirection::Forward));

        back(&mut studio);
        assert_eq!(studio.current, PageId::SpecDetail);
        assert_eq!(studio.nav_stack(), std::slice::from_ref(&spec));
        assert_eq!(
            studio
                .pending_seed
                .as_ref()
                .map(|(_, seed)| seed.nav.clone()),
            Some(Some(spec.clone())),
            "回退按历史快照 park seed"
        );
        assert!(studio.can_go(NavDirection::Forward));

        forward(&mut studio);
        assert_eq!(studio.current, PageId::Skills);
        assert_eq!(studio.nav_stack(), &[nav(SelectionKind::Skill, "to-spec")]);
        assert_eq!(
            studio
                .pending_seed
                .as_ref()
                .and_then(|(_, seed)| seed.selection.clone()),
            Some("to-spec".into()),
            "页内选中随历史恢复"
        );
        assert!(!studio.can_go(NavDirection::Forward));
    }

    #[test]
    fn navigation_after_back_drops_the_forward_branch() {
        let mut studio = studio();
        studio.open_page(PageId::Ledger);
        studio.open_page(PageId::Skills);
        back(&mut studio);
        studio.open_page(PageId::Settings);
        assert!(!studio.can_go(NavDirection::Forward));

        back(&mut studio);
        assert_eq!(studio.current, PageId::Ledger);
        back(&mut studio);
        assert_eq!(studio.current, PageId::Overview);
    }

    #[test]
    fn history_keystrokes_follow_the_platform_binding_table() {
        for platform in [
            shortcuts::Platform::Macos,
            shortcuts::Platform::WindowsOrLinux,
        ] {
            assert_eq!(
                NavDirection::Back.keystroke_source_for(platform),
                platform_keystroke(platform, "[")
            );
            assert_eq!(
                NavDirection::Forward.keystroke_source_for(platform),
                platform_keystroke(platform, "]")
            );
        }
    }

    fn platform_keystroke(platform: shortcuts::Platform, mac_key: &str) -> String {
        if platform.is_mac() {
            format!("cmd-{mac_key}")
        } else {
            format!("alt-{}", if mac_key == "[" { "left" } else { "right" })
        }
    }

    /// 首帧顶栏有后退/前进按钮且均禁用；切页一次后后退可用、前进禁用。
    fn open_studio_with_history(
        cx: &mut gpui_kit::TestAppContext,
    ) -> (
        gpui_kit::WindowHandle<gpui_kit::component::Root>,
        Entity<Studio>,
    ) {
        let home = tempfile::tempdir().expect("临时根");
        forge_compose::open_forge_db(home.path(), &TestClock).expect("建临时库");
        let (window, studio, _reader) = open_studio_for_home(home.path(), cx);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.find(ElementId::from("nav-back")).visible(),
                "顶栏常驻后退按钮"
            );
            assert!(
                window.find(ElementId::from("nav-forward")).visible(),
                "顶栏常驻前进按钮"
            );
            window.click(ElementId::from("nav-back"), cx);
            window.render_frame(cx);
        })
        .expect("首帧渲染顶栏后退/前进按钮");
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.current_page(), PageId::Overview);
            assert!(!studio.can_go(NavDirection::Back), "无历史时后退禁用");
            assert!(!studio.can_go(NavDirection::Forward), "无历史时前进禁用");
        });
        studio.update(cx, |studio, cx| {
            studio.open_page(PageId::Ledger);
            cx.notify();
        });
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .expect("进入 Bug 台账");
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.current_page(), PageId::Ledger);
            assert!(studio.can_go(NavDirection::Back));
            assert!(!studio.can_go(NavDirection::Forward));
        });
        (window, studio)
    }

    #[gpui_kit::test]
    fn nav_history_buttons_and_keys_walk_history(cx: &mut gpui_kit::TestAppContext) {
        let (window, studio) = open_studio_with_history(cx);
        cx.update_window(window.into(), |_, window, cx| {
            window.click(ElementId::from("nav-back"), cx);
            window.render_frame(cx);
        })
        .expect("点击后退");
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.current_page(), PageId::Overview);
            assert!(!studio.can_go(NavDirection::Back));
            assert!(studio.can_go(NavDirection::Forward));
        });

        // 键位 ⌘] / Alt+→ 前进，⌘[ / Alt+← 后退
        for (direction, expected) in [
            (NavDirection::Forward, PageId::Ledger),
            (NavDirection::Back, PageId::Overview),
        ] {
            cx.update_window(window.into(), |_, window, cx| {
                let key =
                    Keystroke::parse_with_os(&direction.keystroke_source(), cx.platform_info().os)
                        .expect("键位表映射为合法 keystroke");
                window.dispatch_keystroke(key, cx);
                window.render_frame(cx);
            })
            .expect("按键触发导航历史");
            studio.read_with(cx, |studio, _| {
                assert_eq!(studio.current_page(), expected, "{direction:?}");
            });
        }
    }

    fn press_in_window(
        window: gpui_kit::WindowHandle<gpui_kit::component::Root>,
        source: &str,
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update_window(window.into(), |_, window, cx| {
            let key = Keystroke::parse_with_os(source, cx.platform_info().os)
                .unwrap_or_else(|_| panic!("按键 {source} 应是合法 keystroke"));
            window.dispatch_keystroke(key, cx);
            window.render_frame(cx);
        })
        .expect("按键分发");
    }

    fn palette_row_labels(window: &mut Window, cx: &mut App) -> Vec<String> {
        window.render_frame(cx);
        (0..64)
            .map(|row| window.try_find(IndexPath::new(row)))
            .take_while(Option::is_some)
            .filter_map(|row| row.and_then(|row| row.label().map(str::to_owned)))
            .collect()
    }

    fn visible_texts(window: &mut Window, cx: &mut App) -> Vec<String> {
        window.render_frame(cx);
        gpui_kit::base::test_support::texts(window)
            .into_iter()
            .filter(gpui_kit::base::test_support::TextSnapshot::visible)
            .map(|text| text.text().to_owned())
            .collect()
    }

    #[test]
    fn escape_layers_follow_the_spec_order() {
        assert_eq!(
            ESCAPE_LAYERS,
            [
                EscapeLayer::Dialog,
                EscapeLayer::Popover,
                EscapeLayer::Input,
                EscapeLayer::Edit,
                EscapeLayer::Filter,
                EscapeLayer::RightDrawer,
            ]
        );
    }

    fn register_exit(
        studio: &Entity<Studio>,
        cx: &mut gpui_kit::TestAppContext,
        layer: EscapeLayer,
        label: &'static str,
        fired: &Rc<RefCell<Vec<&'static str>>>,
    ) -> EscapeExitGuard {
        let fired = Rc::clone(fired);
        let pending = Rc::new(std::cell::Cell::new(true));
        let armed = Rc::clone(&pending);
        studio.update(cx, |_, cx| {
            EscapeExits::register(
                layer,
                cx,
                EscapeExit::new(
                    move |_| armed.get(),
                    move |_, _| {
                        pending.set(false);
                        fired.borrow_mut().push(label);
                    },
                ),
            )
        })
    }

    #[gpui_kit::test]
    fn escape_peels_registered_layers_one_per_press_then_collapses_drawer(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, studio) = open_studio_with_history(cx);
        studio.update(cx, |studio, cx| {
            studio.open_page(PageId::Overview);
            cx.notify();
        });
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .expect("进入概览");
        let fired = Rc::new(RefCell::new(Vec::new()));
        let _filter = register_exit(&studio, cx, EscapeLayer::Filter, "filter", &fired);
        let edit = register_exit(&studio, cx, EscapeLayer::Edit, "edit", &fired);

        press_in_window(window, "escape", cx);
        cx.run_until_parked();
        assert!(fired.borrow().is_empty(), "确认前不执行出口");
        cx.update_window(window.into(), |_, window, cx| {
            assert!(
                window
                    .find(ElementId::from("unsaved-guard-discard"))
                    .visible(),
                "Edit 层有在场出口时 Esc 先弹放弃确认"
            );
            window.click(ElementId::from("unsaved-guard-discard"), cx);
            window.render_frame(cx);
        })
        .expect("确认放弃");
        assert_eq!(*fired.borrow(), ["edit"], "确认后执行 Edit 层出口");
        studio.read_with(cx, |studio, _| assert!(!studio.right_drawer_collapsed()));

        press_in_window(window, "escape", cx);
        cx.run_until_parked();
        assert_eq!(*fired.borrow(), ["edit", "filter"], "再按退 Filter 层");
        studio.read_with(cx, |studio, _| assert!(!studio.right_drawer_collapsed()));

        press_in_window(window, "escape", cx);
        cx.run_until_parked();
        assert_eq!(
            *fired.borrow(),
            ["edit", "filter"],
            "登记层已空，不重复触发"
        );
        studio.read_with(cx, |studio, _| assert!(studio.right_drawer_collapsed()));

        drop(edit);
        studio.update(cx, Studio::toggle_right_drawer);
        press_in_window(window, "escape", cx);
        cx.run_until_parked();
        assert_eq!(
            *fired.borrow(),
            ["edit", "filter"],
            "凭证丢弃即注销，Edit 层不再拦键"
        );
        studio.read_with(cx, |studio, _| assert!(studio.right_drawer_collapsed()));
    }

    #[gpui_kit::test]
    fn escape_blurs_focused_element_before_lower_layers(cx: &mut gpui_kit::TestAppContext) {
        let (window, studio) = open_studio_with_history(cx);
        studio.update(cx, |studio, cx| {
            studio.open_page(PageId::Skills);
            cx.notify();
        });
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .expect("技能页");
        cx.run_until_parked();
        let fired = Rc::new(RefCell::new(Vec::new()));
        let _filter = register_exit(&studio, cx, EscapeLayer::Filter, "filter", &fired);
        cx.update_window(window.into(), |_, window, cx| {
            window.click("skills-search-input", cx);
            window.render_frame(cx);
            assert!(window.has_focused_input(cx));
        })
        .expect("聚焦技能搜索");
        press_in_window(window, "escape", cx);
        cx.update_window(window.into(), |_, window, cx| {
            assert!(!window.has_focused_input(cx));
        })
        .expect("搜索失焦");
        assert!(fired.borrow().is_empty());
        press_in_window(window, "escape", cx);
        assert_eq!(*fired.borrow(), ["filter"]);
    }

    #[gpui_kit::test]
    fn escape_pops_dialog_back_stack_then_closes_before_lower_layers(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, studio) = open_studio_with_history(cx);
        let fired = Rc::new(RefCell::new(Vec::new()));
        let _filter = register_exit(&studio, cx, EscapeLayer::Filter, "filter", &fired);
        let reopened = Rc::new(std::cell::Cell::new(0_u32));

        cx.update_window(window.into(), |_, window, cx| {
            crate::common::dialog_stack::clear_in(cx);
            window.open_dialog(cx, |dialog, _, _| dialog.title("来源弹窗").child(div()));
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
        })
        .expect("打开来源弹窗");

        cx.update_window(window.into(), |_, window, cx| {
            window.close_dialog(cx);
            let hit = Rc::clone(&reopened);
            crate::common::dialog_stack::push_frame(cx, move |window, cx| {
                hit.set(hit.get() + 1);
                window.open_dialog(cx, |dialog, _, _| dialog.title("来源弹窗").child(div()));
            });
            window.open_dialog(cx, |dialog, _, _| dialog.title("目标弹窗").child(div()));
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
        })
        .expect("压栈打开目标弹窗");

        press_in_window(window, "escape", cx);
        cx.run_until_parked();
        assert_eq!(reopened.get(), 1, "有返回栈时 Esc 退回来源弹窗而非关闭");
        cx.update_window(window.into(), |_, window, cx| {
            assert!(window.has_active_dialog(cx), "来源弹窗在场");
            assert!(!crate::common::dialog_stack::has_back(cx));
        })
        .expect("退回来源弹窗");
        assert!(fired.borrow().is_empty(), "弹窗层在场时不穿透到 Filter 层");

        press_in_window(window, "escape", cx);
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            assert!(!window.has_active_dialog(cx), "无返回栈时 Esc 关闭顶层弹窗");
        })
        .expect("关闭弹窗");
        assert_eq!(reopened.get(), 1);
        assert!(
            fired.borrow().is_empty(),
            "关闭弹窗那一按不穿透到 Filter 层"
        );

        press_in_window(window, "escape", cx);
        cx.run_until_parked();
        if fired.borrow().is_empty() {
            press_in_window(window, "escape", cx);
            cx.run_until_parked();
        }
        assert_eq!(*fired.borrow(), ["filter"], "弹窗层清空后才轮到 Filter 层");
    }

    #[gpui_kit::test]
    fn palette_rejects_stale_project_and_request_results(cx: &mut gpui_kit::TestAppContext) {
        use crate::common::wire::{RoadmapNode, TreeStatus};

        fn model(slug: &str) -> TreeRailModel {
            TreeRailModel {
                roadmaps: vec![RoadmapNode {
                    slug: slug.to_owned(),
                    title: slug.to_owned(),
                    status: TreeStatus::Waiting,
                    milestones: Vec::new(),
                }],
                ..TreeRailModel::default()
            }
        }

        let (window, studio) = open_studio_with_history(cx);
        studio.update(cx, |studio, cx| {
            studio.reset_project_tree("a", cx);
            studio.apply_tree_result(studio.tree_request, "a", model("alpha"), cx);
        });
        press_in_window(window, &command_palette::keystroke_source(), cx);
        cx.update_window(window.into(), |_, window, cx| {
            assert!(palette_row_labels(window, cx).contains(&"路线图 · alpha".to_owned()));
            studio.update(cx, |studio, cx| {
                let old_entries =
                    Rc::clone(&studio.palette.as_ref().expect("面板").entries.borrow());
                let old_request = studio.tree_request;
                studio.reset_project_tree("b", cx);
                studio.confirm_palette(
                    &old_entries,
                    PaletteTarget::Nav(NavTarget::Roadmap {
                        slug: "alpha".into(),
                    }),
                    window,
                    cx,
                );
                assert!(studio.palette_open());
                studio.apply_tree_result(old_request, "a", model("alpha"), cx);
                assert_eq!(
                    studio.rail().expect("左树").read(cx).model().roadmaps.len(),
                    0
                );
                studio.tree_request += 1;
                let request = studio.tree_request;
                studio.apply_tree_result(request, "b", model("beta"), cx);
                studio.apply_tree_result(request - 1, "b", model("obsolete"), cx);
                studio.apply_tree_result(old_request, "a", model("alpha"), cx);
            });
            let labels = palette_row_labels(window, cx);
            assert!(labels.contains(&"路线图 · beta".to_owned()), "{labels:?}");
            assert!(!labels.contains(&"路线图 · alpha".to_owned()));
            assert!(!labels.contains(&"路线图 · obsolete".to_owned()));
        })
        .expect("项目切换后面板更新");
        for key in ["b", "e", "t", "a", "enter"] {
            press_in_window(window, key, cx);
        }
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.project_key(), Some("b"));
            assert_eq!(
                studio.nav_stack().last(),
                Some(&NavTarget::Roadmap {
                    slug: "beta".into()
                })
            );
        });
    }

    #[gpui_kit::test]
    fn secondary_k_opens_palette_focuses_input_filters_and_confirms_jump(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, studio) = open_studio_with_history(cx);
        cx.update_window(window.into(), |_, window, cx| {
            assert!(
                window.find(ElementId::from("palette-trigger")).visible(),
                "顶栏常驻 ⌘K 按钮"
            );
            let texts = visible_texts(window, cx);
            assert!(
                texts.iter().any(|text| text.contains('K') && (text.contains("⌘") || text.contains("Ctrl"))),
                "顶栏按钮显示键帽：{texts:?}"
            );
            assert!(
                !window.has_active_dialog(cx),
                "未按 ⌘K 前无面板"
            );
        })
        .expect("首帧");

        studio.update(cx, |studio, cx| {
            studio.open_page(PageId::Ledger);
            cx.notify();
        });
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .expect("进入台账页");

        let palette_key = command_palette::keystroke_source();
        press_in_window(window, &palette_key, cx);
        cx.update_window(window.into(), |_, window, cx| {
            assert!(window.has_active_dialog(cx), "⌘K 打开面板");
            let labels = palette_row_labels(window, cx);
            assert!(
                labels.iter().any(|l| l == "设置"),
                "索引含设置页：{labels:?}"
            );
            assert!(
                labels.iter().any(|l| l == "Agent · 技能"),
                "索引含 Agent 五分段：{labels:?}"
            );
            for page in [
                "Agent · 集成总览",
                "Agent · 专家",
                "Agent · MCP",
                "Agent · Hooks",
            ] {
                assert!(
                    labels.contains(&page.to_owned()),
                    "索引含 {page}：{labels:?}"
                );
            }
            let palette_focus = studio
                .read_with(cx, Studio::palette_focus_handle)
                .expect("面板会话在场");
            assert_eq!(
                Some(palette_focus),
                window.focused(cx),
                "焦点落在面板输入框"
            );
        })
        .expect("打开面板");

        press_in_window(window, "s", cx);
        press_in_window(window, "e", cx);
        press_in_window(window, "t", cx);
        cx.update_window(window.into(), |_, window, cx| {
            let labels = palette_row_labels(window, cx);
            assert_eq!(labels, ["设置"], "键入 set 后只剩设置：{labels:?}");
            let input = window.find(IndexPath::new(0)).label().map(str::to_owned);
            assert_eq!(input.as_deref(), Some("设置"), "首行高亮为设置");
        })
        .expect("键入过滤");

        press_in_window(window, "enter", cx);
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .expect("回车后渲染");
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.current_page(), PageId::Settings, "回车直达设置页");
            assert!(studio.can_go(NavDirection::Back), "跳转经历史栈");
        });
        assert!(
            !cx.update_window(window.into(), |_, window, cx| window.has_active_dialog(cx))
                .expect("读对话框态"),
            "确认后面板关闭"
        );
    }

    fn assert_secondary_f_focuses_search<Page: 'static>(
        page: PageId,
        window: gpui_kit::WindowHandle<gpui_kit::component::Root>,
        studio: &Entity<Studio>,
        cx: &mut gpui_kit::TestAppContext,
        focus_handle: fn(&Page, &App) -> FocusHandle,
    ) {
        studio.update(cx, |studio, cx| {
            studio.open_page(page);
            cx.notify();
        });
        let find_key = secondary_keystroke_source(shortcuts::Action::Find);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let key = Keystroke::parse_with_os(&find_key, cx.platform_info().os)
                .unwrap_or_else(|_| panic!("按键 {find_key} 应是合法 keystroke"));
            window.dispatch_keystroke(key, cx);
            window.render_frame(cx);
        })
        .expect("⌘F 分发");
        let expected = cx.update(|cx| {
            let view = studio
                .read(cx)
                .page_view(page)
                .unwrap_or_else(|| panic!("页面 {page:?} 视图应已创建"));
            let entity = view
                .downcast::<Page>()
                .unwrap_or_else(|_| panic!("页面 {page:?} 视图类型不符"));
            entity.read_with(cx, focus_handle)
        });
        let focused = cx
            .update_window(window.into(), |_, window, cx| window.focused(cx))
            .expect("读焦点");
        assert_eq!(focused, Some(expected), "{page:?} 页 ⌘F 后搜索框持有焦点");
    }

    #[gpui_kit::test]
    fn secondary_f_focuses_current_page_search(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, studio) = open_studio_with_history(cx);
        assert_secondary_f_focuses_search(
            PageId::Skills,
            window,
            &studio,
            cx,
            crate::skills_page::SkillsPage::search_focus_handle,
        );
        assert_secondary_f_focuses_search(
            PageId::Experts,
            window,
            &studio,
            cx,
            crate::experts_page::ExpertsPage::search_focus_handle,
        );
        assert_secondary_f_focuses_search(
            PageId::Integration,
            window,
            &studio,
            cx,
            crate::integration_page::IntegrationPage::search_focus_handle,
        );
        assert_secondary_f_focuses_search(
            PageId::Ledger,
            window,
            &studio,
            cx,
            crate::pages::project::ledger::LedgerPage::search_focus_handle,
        );
    }

    #[gpui_kit::test]
    fn secondary_f_focuses_tree_search_on_project_pages(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, studio) = open_studio_with_history(cx);
        let find_key = secondary_keystroke_source(shortcuts::Action::Find);
        studio.update(cx, |studio, cx| {
            studio.jump_for_toast("kb-find", PageId::Overview, cx);
        });
        let pages = [
            (PageId::Overview, None),
            (
                PageId::RoadmapXray,
                Some(NavTarget::Roadmap {
                    slug: "kb-rm".to_owned(),
                }),
            ),
            (
                PageId::SpecDetail,
                Some(NavTarget::SpecDetail {
                    slug: "kb-spec".to_owned(),
                    view: SpecView::AcLink,
                }),
            ),
        ];
        for (page, target) in pages {
            studio.update(cx, |studio, cx| {
                match target {
                    Some(target) => studio.navigate(target, None),
                    None => studio.open_page(page),
                }
                cx.notify();
            });
            cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
                .expect("项目页渲染");
            let rail = studio
                .read_with(cx, |studio, _| studio.rail())
                .expect("项目页左树在场");
            cx.update_window(window.into(), |_, window, cx| {
                let key = Keystroke::parse_with_os(&find_key, cx.platform_info().os)
                    .unwrap_or_else(|_| panic!("按键 {find_key} 应是合法 keystroke"));
                window.dispatch_keystroke(key, cx);
                window.render_frame(cx);
            })
            .expect("⌘F 分发");
            let expected = rail.read_with(cx, TreeRailState::search_focus_handle);
            let focused = cx
                .update_window(window.into(), |_, window, cx| window.focused(cx))
                .expect("读焦点");
            assert_eq!(focused, expected, "{page:?} 页 ⌘F 后左树搜索框持有焦点");
        }
    }

    #[gpui_kit::test]
    fn secondary_k_toggles_and_escape_closes_palette(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, studio) = open_studio_with_history(cx);
        let palette_key = command_palette::keystroke_source();
        press_in_window(window, &palette_key, cx);
        assert!(
            cx.update_window(window.into(), |_, window, cx| window.has_active_dialog(cx))
                .expect("读对话框态"),
            "首次 ⌘K 打开"
        );
        press_in_window(window, &palette_key, cx);
        assert!(
            cx.update_window(window.into(), |_, window, cx| window.has_active_dialog(cx))
                .expect("读对话框态"),
            "已开时再按 ⌘K 保持打开（聚焦输入）"
        );
        let page_before = studio.read_with(cx, |studio, _| studio.current_page());
        press_in_window(window, "escape", cx);
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .expect("Esc 后渲染");
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.current_page(), page_before, "Esc 不导航");
        });
        assert!(
            !cx.update_window(window.into(), |_, window, cx| window.has_active_dialog(cx))
                .expect("读对话框态"),
            "Esc 关闭面板"
        );
        studio.read_with(cx, |studio, _| assert!(!studio.palette_open()));
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .expect("关闭后渲染");
        studio.read_with(cx, |studio, _| assert!(!studio.palette_open()));
    }

    #[gpui_kit::test]
    fn nav_history_back_guards_dirty_edit_and_project_switch_resets(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (window, studio) = open_studio_with_history(cx);
        cx.update_window(window.into(), |_, window, cx| {
            window.click(ElementId::from("nav-back"), cx);
            window.render_frame(cx);
        })
        .expect("点击后退");
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.current_page(), PageId::Overview);
            assert!(!studio.can_go(NavDirection::Back));
            assert!(studio.can_go(NavDirection::Forward));
        });

        studio.update(cx, |studio, cx| {
            studio.open_page(PageId::Skills);
            cx.notify();
        });
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .expect("进入技能页");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(ElementId::from("skill-new"), cx);
            window.render_frame(cx);
            window.click(ElementId::from("skill-edit-name"), cx);
            window.input("dirty-skill", cx);
        })
        .expect("输入未保存技能草稿");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.click(ElementId::from("nav-back"), cx);
            window.render_frame(cx);
            assert!(
                window
                    .find(ElementId::from("unsaved-guard-discard"))
                    .visible(),
                "脏编辑态后退应弹出离开确认"
            );
        })
        .expect("脏编辑态点击后退");
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.current_page(), PageId::Skills, "确认前停留原页");
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.click(ElementId::from("unsaved-guard-discard"), cx);
            window.render_frame(cx);
        })
        .expect("放弃修改后回退");
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.current_page(), PageId::Overview);
            assert!(studio.can_go(NavDirection::Forward));
        });
        studio.update(cx, |studio, cx| {
            studio.projects = vec![ProjectRow {
                key: "proj-a".into(),
                title: "甲项目".into(),
                path: "/tmp/proj-a".into(),
                ..ProjectRow::default()
            }];
            studio.switch_project("proj-a", cx);
        });
        studio.read_with(cx, |studio, _| {
            assert!(!studio.can_go(NavDirection::Back), "切项目重置历史");
            assert!(!studio.can_go(NavDirection::Forward));
        });
    }

    #[expect(
        clippy::too_many_lines,
        reason = "失焦 / 激活 / 相关写入 / 单轮询器四步共用同一 studio 与 writer，拆开需各自 seed 并重走前序步骤"
    )]
    #[gpui_kit::test]
    fn db_watch_skips_inactive_window_filters_unrelated_writes_and_keeps_single_poller(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let forge_home = tempfile::tempdir().expect("forge_home");
        let db_file = forge_home.path().join("db").join("forge").join("forge.db");
        let writer = forge_compose::open_forge_db(forge_home.path(), &TestClock).expect("open db");
        {
            let guard = writer.lock().expect("lock");
            guard
                .execute(
                    "INSERT INTO project_projects (id, project_key, title, forge_dir, created_at, updated_at)
                     VALUES ('p-1', 'proj-a', '甲项目', '/tmp/proj-a/.forge', '2026-12-30T00:00:00Z', '2026-12-30T00:00:00Z')",
                    [],
                )
                .expect("seed project");
            guard
                .execute(
                    "INSERT INTO spec_specs (id, slug, title, spec_status, tiers_json, project_key, created_at, updated_at)
                     VALUES ('sp-1', 'spec-dag', 'DAG Spec', 'in_progress', '[]', 'proj-a', '2026-12-30T00:00:00Z', '2026-12-30T00:00:00Z')",
                    [],
                )
                .expect("seed spec");
        }

        let mut studio_entity = None;
        let _window = cx.add_window(|window, cx| {
            let studio = cx.new(|cx| {
                Studio::with_loaders_at(
                    forge_home.path(),
                    Arc::new(|_, _| ShellCountsLoad::default()),
                    Arc::new(|_, _| Vec::new()),
                    Arc::new(|_, _| ProjectCounts::default()),
                    Arc::new(|_, _| Ok(TreeRailModel::default())),
                    cx,
                )
            });
            studio_entity = Some(studio.clone());
            gpui_kit::component::Root::new(studio, window, cx)
        });
        let studio = studio_entity.expect("studio entity");
        studio.update(cx, |studio, cx| {
            studio.projects = vec![ProjectRow {
                key: "proj-a".into(),
                title: "甲项目".into(),
                path: "/tmp/proj-a".into(),
                ..ProjectRow::default()
            }];
            studio.switch_project("proj-a", cx);
            studio.navigate(
                NavTarget::SpecDetail {
                    slug: "spec-dag".to_owned(),
                    view: SpecView::Dag,
                },
                None,
            );
        });
        cx.run_until_parked();

        let baseline_reloads = studio.read_with(cx, |studio, _| studio.reloads);
        studio.update(cx, |studio, cx| studio.poll_db_once(true, cx));
        cx.run_until_parked();
        studio.read_with(cx, |studio, _| {
            assert_eq!(studio.reloads, baseline_reloads, "基线轮询不重复刷新");
        });

        {
            let guard = writer.lock().expect("lock");
            guard
                .execute(
                    "INSERT INTO spec_roadmaps (id, project_key, slug, title, roadmap_status, created_at, updated_at)
                     VALUES ('rm-1', 'proj-a', 'rm-a', 'Roadmap', 'pending', '2026-12-30T00:00:00Z', '2026-12-30T00:00:00Z')",
                    [],
                )
                .expect("seed roadmap");
        }
        let ver_before_inactive =
            studio.read_with(cx, |studio, _| studio.db_watch_state.last_data_version);
        studio.update(cx, |studio, cx| studio.poll_db_once(false, cx));
        cx.run_until_parked();
        studio.read_with(cx, |studio, _| {
            assert_eq!(
                studio.db_watch_state.last_data_version, ver_before_inactive,
                "失焦窗口不得轮询数据库"
            );
        });

        studio.update(cx, |studio, cx| studio.poll_db_once(true, cx));
        cx.run_until_parked();
        studio.read_with(cx, |studio, _| {
            assert!(
                studio.db_watch_state.last_data_version > ver_before_inactive,
                "激活态应更新 data_version"
            );
            assert_eq!(
                studio.reloads, baseline_reloads,
                "仅改 Roadmap 时 SpecDetail 不得误刷新"
            );
        });

        {
            let guard = writer.lock().expect("lock");
            guard
                .execute(
                    "INSERT INTO task_tasks (id, slug, local_id, title, task_type, task_status, project_key, created_at, updated_at)
                     VALUES ('tk-1', 'spec-dag', '1.1', '新任务', 'feat', 'in_progress', 'proj-a', '2026-12-30T00:01:00Z', '2026-12-30T00:01:00Z')",
                    [],
                )
                .expect("add task");
        }
        studio.update(cx, |studio, cx| studio.poll_db_once(true, cx));
        cx.run_until_parked();
        studio.read_with(cx, |studio, _| {
            assert!(
                studio.reloads > baseline_reloads,
                "目标 Spec 新增任务后应触发刷新"
            );
        });

        let gen_before = db_watch::current_generation();
        studio.update(cx, |studio, cx| {
            studio.start_db_watch(cx);
            studio.start_db_watch(cx);
        });
        assert_eq!(db_watch::current_generation(), gen_before + 2);
        drop(db_file);
    }
}
