use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_agents::install::{
    AssetEnv, ExpertRef, InstallError, InstallRequest, McpEnv, SkillRef, install_expert,
    install_hook_entry, install_mcp, install_skill, remove_external_expert, remove_external_skill,
    uninstall_expert, uninstall_hook_entry, uninstall_mcp, uninstall_skill,
};
use forge_agents::{
    AGENTS, Agent, AgentDefinition, BuiltinKind, BuiltinProbeError, CapabilityKind, CommandRunner,
    DuplicatePolicy, EXPERTS, EntryStatus, HookEntry, SKILLS, Scope, capabilities,
    parse_builtin_table, probe_builtin,
};
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputEvent, InputGroup, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::popover::{Popover, PopoverState};
use gpui_kit::component::radio::Radio;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IndexPath, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, AppContext as _, ClipboardItem, Context, Div, Entity, EventEmitter,
    FocusHandle, Focusable as _, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Subscription, TestSupportExt as _, WeakEntity, Window, div, px,
};

use crate::Studio;
use crate::catalog::{
    self, CellState, IntegrationKind, IntegrationOrigin, IntegrationRow, PlacementScope, ScopeCell,
    StatusFilter,
};
use crate::common::labels::{FORGE_CLI_PLACEHOLDER, app_builtin_label};
use crate::common::widgets;
use crate::pages::{NavEvent, NavTarget, PageId, PageSeed, SelectionKind};
use crate::studio_read::studio_forge_root;

const CLI_MISSING_BANNER: &str = "未找到 Forge CLI，去设置指定路径";
const CLI_MISSING_NO_RUN: &str = "未找到 Forge CLI，操作未执行";
const CLI_PLACEHOLDER_TIP: &str = "未找到 Forge CLI，此为占位，不是真实路径";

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
    pub path_entries: Vec<PathBuf>,
}

impl InstallEnv {
    #[must_use]
    pub fn collect() -> Self {
        Self {
            home_root: catalog::user_root(),
            path_entries: std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                .collect(),
        }
    }
}

#[derive(Clone)]
pub struct IntegrationPageEnv {
    pub forge_home: PathBuf,
    pub user_root: PathBuf,
    pub runner: Arc<dyn CommandRunner>,
    pub exe: Option<PathBuf>,
    pub claude_command: Option<PathBuf>,
}

impl std::fmt::Debug for IntegrationPageEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IntegrationPageEnv")
            .field("forge_home", &self.forge_home)
            .field("user_root", &self.user_root)
            .field("exe", &self.exe)
            .field("claude_command", &self.claude_command)
            .finish_non_exhaustive()
    }
}

impl IntegrationPageEnv {
    #[must_use]
    pub fn system(forge_root: &Path) -> Self {
        let install_env = InstallEnv::collect();
        Self {
            forge_home: forge_root.to_path_buf(),
            user_root: install_env.home_root.clone(),
            runner: Arc::new(forge_infra::ports::SystemRunner),
            exe: catalog::forge_cli_location(forge_root).map(|location| location.path),
            claude_command: claude_command(&install_env.path_entries),
        }
    }

    fn run_overall(
        &self,
        agent_ix: usize,
        uninstall: bool,
        scope: Scope,
        root: &Path,
    ) -> RunOutcome {
        let action = RunAction::of(uninstall);
        let Some(exe) = &self.exe else {
            return RunOutcome {
                action,
                error: Some("未找到 forge 可执行文件，安装未执行".into()),
                lines: Vec::new(),
            };
        };
        let claude = self
            .claude_command
            .as_ref()
            .map(|path| path.to_string_lossy());
        let mut request = InstallRequest::system(
            scope,
            &self.forge_home,
            &self.user_root,
            root,
            exe,
            claude.as_deref(),
            chrono::Utc::now(),
            &forge_mcp::TOOL_NAMES,
        );
        request.uninstall = uninstall;
        request.duplicate_override = (!uninstall).then_some(DuplicatePolicy::Overwrite);
        request.runner = self.runner.as_ref();
        let (result, lines) = perform_request(agent_ix, &request, Some(&self.forge_home));
        RunOutcome {
            action,
            error: result.err().map(|error| error.to_string()),
            lines,
        }
    }
}

impl RunOutcome {
    fn toast_text(
        &self,
        agent_ix: usize,
        scope: Scope,
        target_name: Option<&str>,
        switchable: bool,
    ) -> String {
        let agent = AGENTS
            .get(agent_ix)
            .map_or("", |agent| agent.definition().identity.display_name);
        let hints = AGENTS
            .get(agent_ix)
            .map_or(&[] as &[(forge_agents::HintScope, &'static str)], |agent| {
                agent.definition().install.hints
            });
        let failure = self.error.as_deref();
        let copy = catalog::ToastCopy {
            capability: "全部托管项",
            agent,
            scope,
            project_name: target_name,
            uninstall: self.action == RunAction::Uninstall,
            failure,
            backed_up: catalog::emit_has_prefix(&self.lines, catalog::EMIT_BACKUP_PREFIX),
            host_hint: failure.is_none() && catalog::emit_host_hint(&self.lines, hints, scope),
            mcp_skipped: catalog::emit_has_prefix(&self.lines, catalog::EMIT_MCP_SKIP_PREFIX),
            switch_hint: switchable && failure.is_none(),
        };
        catalog::toast_copy_with_output(&copy, &self.lines)
    }
}

#[must_use]
pub fn claude_command(path_entries: &[PathBuf]) -> Option<PathBuf> {
    let executable = format!("claude{}", std::env::consts::EXE_SUFFIX);
    path_entries
        .iter()
        .map(|dir| dir.join(&executable))
        .find(|candidate| candidate.is_file())
}

fn perform_request(
    agent_ix: usize,
    request: &InstallRequest<'_>,
    forge_home: Option<&Path>,
) -> (Result<(), InstallError>, Vec<(bool, String)>) {
    let Some(agent) = AGENTS.get(agent_ix) else {
        let text = format!("未知的 Agent 序号 {agent_ix}");
        return (Err(InstallError::Io(io::Error::other(text))), Vec::new());
    };
    let mut lines = Vec::new();
    let result = {
        let mut emit = |stdout: bool, text: &str| {
            lines.push((stdout, text.to_owned()));
        };
        match forge_home {
            Some(home) => capabilities::run_with_enabled_custom(*agent, request, home, &mut emit)
                .map_err(InstallError::from),
            None => forge_agents::install::run(*agent, request, &mut emit),
        }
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
        IntegrationKind::Subagent | IntegrationKind::Hook | IntegrationKind::Mcp => None,
    }
}

fn builtin_file_path(row: &IntegrationRow) -> Option<&Path> {
    row.cell(PlacementScope::Builtin)
        .and_then(|cell| cell.path.as_deref())
}

fn readonly_skill_event(
    row: &IntegrationRow,
    app: Option<Agent>,
) -> Option<(NavEvent, &'static str)> {
    let path = (row.origin == IntegrationOrigin::AppBuiltin && row.kind == IntegrationKind::Skill)
        .then_some(row)
        .and_then(builtin_file_path)?;
    Some((
        NavEvent {
            target: NavTarget::BuiltinSkill(crate::pages::BuiltinSkillSeed {
                app: app?,
                source_detail: row.source_detail.clone(),
                entry_name: row.name.clone(),
                path: path.to_path_buf(),
            }),
            selection: None,
        },
        "查看 ↗",
    ))
}

fn nav_event_of(row: &IntegrationRow, app: Option<Agent>) -> Option<(NavEvent, &'static str)> {
    if row.origin == IntegrationOrigin::AppBuiltin {
        return readonly_skill_event(row, app);
    }
    if row.can_open_canonical() {
        selection_of(row.kind).map(|selection| {
            (
                NavEvent {
                    target: NavTarget::Selection(selection),
                    selection: Some(row.name.clone()),
                },
                "正本 ↗",
            )
        })
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct RowKey {
    kind: IntegrationKind,
    origin: IntegrationOrigin,
    name: String,
}

fn conflict_target(cell: &ScopeCell) -> Option<RowKey> {
    match &cell.state {
        CellState::NameConflict { source } => Some(RowKey {
            kind: source.target.kind,
            origin: source.target.origin,
            name: source.target.name.clone(),
        }),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum RowHighlight {
    Name(String),
    Row(RowKey),
}

fn highlighted_row(row: &IntegrationRow, highlight: Option<&RowHighlight>) -> bool {
    match highlight {
        Some(RowHighlight::Name(name)) => row.name == *name,
        Some(RowHighlight::Row(key)) => row_key(row) == *key,
        None => false,
    }
}

fn row_key(row: &IntegrationRow) -> RowKey {
    RowKey {
        kind: row.kind,
        origin: row.origin,
        name: row.name.clone(),
    }
}

fn is_row_batch_selectable(row: &IntegrationRow) -> bool {
    row.is_batch_selectable()
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BuiltinPanel {
    header: Option<String>,
    warning: Option<String>,
    plugin_versions: BTreeMap<RowKey, String>,
}

fn builtin_panel(definition: &AgentDefinition, user_root: &Path) -> Option<BuiltinPanel> {
    if definition.builtin.is_empty() {
        return None;
    }
    let probe = probe_builtin(definition, user_root);
    let header = definition
        .builtin
        .static_table
        .and_then(|text| parse_builtin_table(definition, text).ok())
        .map(|table| {
            format!(
                "{} · 取证 {} · {}",
                app_builtin_label(definition.identity.display_name),
                table.verified.version,
                table.verified.date
            )
        });
    let mut failures = BTreeMap::<String, Vec<String>>::new();
    for error in &probe.errors {
        failures
            .entry(builtin_error_source(error, definition, user_root))
            .or_default()
            .push(builtin_error_message(error).to_owned());
    }
    let warning = (!failures.is_empty()).then(|| {
        failures
            .into_iter()
            .map(|(source, messages)| format!("{source}：{}", messages.join("；")))
            .collect::<Vec<_>>()
            .join("；")
    });
    let plugin_versions = probe
        .items
        .iter()
        .filter_map(|item| {
            Some((
                RowKey {
                    kind: match item.kind {
                        BuiltinKind::Skill => IntegrationKind::Skill,
                        BuiltinKind::Subagent => IntegrationKind::Subagent,
                    },
                    origin: IntegrationOrigin::AppBuiltin,
                    name: item.name.clone(),
                },
                item.version.clone()?,
            ))
        })
        .filter(|(_, version)| !version.is_empty())
        .collect();
    Some(BuiltinPanel {
        header,
        warning,
        plugin_versions,
    })
}

fn builtin_error_source(
    error: &BuiltinProbeError,
    definition: &AgentDefinition,
    user_root: &Path,
) -> String {
    let Some(path) = builtin_error_path(error) else {
        return "插件".to_owned();
    };
    builtin_path_error_source(path, definition, user_root)
}

fn builtin_error_path(error: &BuiltinProbeError) -> Option<&Path> {
    match error {
        BuiltinProbeError::StaticTable(_) => None,
        BuiltinProbeError::DirectoryUnreadable { path }
        | BuiltinProbeError::ManifestMissing { path }
        | BuiltinProbeError::ManifestCorrupt { path }
        | BuiltinProbeError::VersionNotSemVer { path }
        | BuiltinProbeError::ConfigCorrupt { path } => Some(path),
    }
}

fn builtin_path_error_source(
    path: &Path,
    definition: &AgentDefinition,
    user_root: &Path,
) -> String {
    if let Some(relative) = definition.builtin.system_skills_dir
        && path.starts_with(join_definition_path(user_root, relative))
    {
        return "系统".to_owned();
    }
    let Some(layout) = definition.builtin.plugins else {
        return "插件".to_owned();
    };
    let plugin_root = join_definition_path(user_root, layout.root);
    let Ok(relative) = path.strip_prefix(plugin_root) else {
        return "插件".to_owned();
    };
    let components: Vec<_> = relative
        .components()
        .filter_map(|component| component.as_os_str().to_str())
        .filter(|component| !component.is_empty())
        .collect();
    components
        .get(usize::from(layout.marketplace_versioned))
        .map_or_else(|| "插件".to_owned(), |plugin| format!("插件 · {plugin}"))
}

fn join_definition_path(root: &Path, relative: &str) -> PathBuf {
    Path::new(relative)
        .components()
        .fold(root.to_path_buf(), |path, component| path.join(component))
}

fn builtin_error_message(error: &BuiltinProbeError) -> &'static str {
    match error {
        BuiltinProbeError::StaticTable(_) => "静态表解析失败",
        BuiltinProbeError::DirectoryUnreadable { .. } => "目录读取失败",
        BuiltinProbeError::ManifestMissing { .. } => "清单缺失",
        BuiltinProbeError::ManifestCorrupt { .. } => "清单损坏",
        BuiltinProbeError::VersionNotSemVer { .. } => "版本目录不是 SemVer",
        BuiltinProbeError::ConfigCorrupt { .. } => "插件配置损坏",
    }
}

fn middle_ellipsis(text: &str, width: Pixels) -> String {
    let cost = |ch: char| if ch.is_ascii() { px(7.) } else { px(12.) };
    let total = text.chars().map(cost).fold(px(0.), |sum, w| sum + w);
    if total <= width {
        return text.to_owned();
    }
    let mut budget = (width - px(12.)).max(px(0.));
    let mut head = 0;
    let mut tail = text.len();
    let mut chars = text.char_indices();
    while let Some((ix, ch)) = chars.next_back() {
        if budget < cost(ch) || budget <= width * 0.35 {
            break;
        }
        budget -= cost(ch);
        tail = ix;
    }
    for (ix, ch) in chars {
        if budget < cost(ch) {
            break;
        }
        budget -= cost(ch);
        head = ix + ch.len_utf8();
    }
    format!(
        "{}…{}",
        text.get(..head).unwrap_or_default(),
        text.get(tail..).unwrap_or_default()
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SingleOp {
    Install,
    Update,
    Uninstall,
    RemoveExternal,
}

impl SingleOp {
    fn label(self) -> &'static str {
        match self {
            Self::Install => "安装",
            Self::Update => "更新",
            Self::Uninstall | Self::RemoveExternal => "卸载",
        }
    }

    fn is_reversible(self, scope: Scope) -> bool {
        match self {
            Self::Install | Self::Update => true,
            Self::Uninstall => scope == Scope::Project,
            Self::RemoveExternal => false,
        }
    }
}

#[derive(Clone, Debug)]
struct SingleActionItem {
    key: RowKey,
    hook_entry: Option<HookEntry>,
    op: SingleOp,
    target_path: Option<PathBuf>,
}

#[derive(Clone)]
struct SingleActionContext {
    agent: Agent,
    scope: Scope,
    forge_home: PathBuf,
    user_root: PathBuf,
    project_root: Option<PathBuf>,
    exe: Option<PathBuf>,
    claude_command: Option<PathBuf>,
    runner: Arc<dyn CommandRunner>,
}

fn scope_name(scope: Scope) -> &'static str {
    match scope {
        Scope::User => "用户级",
        Scope::Project => "项目级",
    }
}

impl SingleActionItem {
    fn inverse(self) -> Option<Self> {
        let op = match self.op {
            SingleOp::Install => SingleOp::Uninstall,
            SingleOp::Uninstall => SingleOp::Install,
            SingleOp::Update | SingleOp::RemoveExternal => return None,
        };
        Some(Self { op, ..self })
    }
}

enum SingleUndo {
    Inverse(SingleActionContext, SingleActionItem),
    Snapshot(capabilities::SnapshotUndo),
}

impl SingleUndo {
    fn run(&self) -> Result<(), String> {
        match self {
            Self::Inverse(ctx, item) => execute_single_op(ctx, item).map(|_| ()),
            Self::Snapshot(undo) => undo.restore().map_err(|err| err.to_string()),
        }
    }
}

fn execute_with_undo(
    ctx: SingleActionContext,
    item: SingleActionItem,
    allow_undo: bool,
) -> Result<Option<SingleUndo>, String> {
    if !allow_undo {
        return execute_single_op(&ctx, &item).map(|_| None);
    }
    if item.key.origin == IntegrationOrigin::Custom {
        let kind = match item.key.kind {
            IntegrationKind::Skill => CapabilityKind::Skill,
            IntegrationKind::Expert => CapabilityKind::Expert,
            _ => return Err("该条目不支持此操作".to_owned()),
        };
        let change = match item.op {
            SingleOp::Install => capabilities::CustomChange::Install,
            SingleOp::Update => capabilities::CustomChange::Update,
            SingleOp::Uninstall => capabilities::CustomChange::Uninstall,
            SingleOp::RemoveExternal => return Err("不能直接移除托管能力".to_owned()),
        };
        ctx.scope_root()?;
        let env = ctx.asset_env();
        return capabilities::apply_custom_change(
            &ctx.forge_home,
            ctx.agent,
            &env,
            kind,
            &item.key.name,
            change,
            &mut |_, _| {},
        )
        .map(|undo| Some(SingleUndo::Snapshot(undo)))
        .map_err(|err| err.to_string());
    }
    if let Some(kind) = snapshot_kind(&item) {
        ctx.scope_root()?;
        let env = ctx.asset_env();
        return capabilities::apply_builtin_update(
            &ctx.forge_home,
            ctx.agent,
            &env,
            kind,
            &item.key.name,
            &mut |_, _| {},
        )
        .map(|undo| Some(SingleUndo::Snapshot(undo)))
        .map_err(|err| err.to_string());
    }
    execute_single_op(&ctx, &item)?;
    Ok(item
        .inverse()
        .map(|inverse| SingleUndo::Inverse(ctx, inverse)))
}

/// 内置技能与专家的旧版内容无法从当前正本重生成，更新只能靠落盘前快照撤销。
fn snapshot_kind(item: &SingleActionItem) -> Option<CapabilityKind> {
    if item.op != SingleOp::Update {
        return None;
    }
    match item.key.kind {
        IntegrationKind::Skill => Some(CapabilityKind::Skill),
        IntegrationKind::Expert => Some(CapabilityKind::Expert),
        IntegrationKind::Subagent | IntegrationKind::Hook | IntegrationKind::Mcp => None,
    }
}

fn single_action_result(
    result: Result<Option<SingleUndo>, String>,
    action: &str,
    fallback: bool,
    current: Entity<IntegrationPage>,
) -> Notification {
    let undo = match result {
        Ok(undo) => undo,
        Err(err) => return Notification::error(format!("{action}失败：{err}")).autohide(false),
    };
    let suffix = if fallback {
        "，当前生效已回落至用户级"
    } else {
        ""
    };
    let note = Notification::success(format!("已{action}{suffix}"));
    match undo {
        Some(undo) => undo_notification(note, current, Arc::new(undo)),
        None => note,
    }
}

fn undo_notification(
    note: Notification,
    page: Entity<IntegrationPage>,
    undo: Arc<SingleUndo>,
) -> Notification {
    note.action(move |_, _, cx| {
        let notification = cx.entity();
        let page = page.clone();
        let undo = Arc::clone(&undo);
        Button::new("integration-undo-btn")
            .label("撤销")
            .on_click(move |_, window, cx| {
                let accepted = page.update(cx, |page, cx| {
                    if page.state.busy {
                        return false;
                    }
                    let undo = Arc::clone(&undo);
                    page.run_action(
                        "撤销".to_owned(),
                        false,
                        move || undo.run().map(|()| None),
                        cx,
                    );
                    true
                });
                if accepted {
                    notification.update(cx, |n, cx| n.dismiss(window, cx));
                }
            })
    })
    .autohide(true)
}

#[derive(Clone)]
struct Batch {
    action: RunAction,
    target: SingleActionContext,
    items: Vec<SingleActionItem>,
}

struct BatchFailures {
    batch: Batch,
    errors: BTreeMap<RowKey, String>,
}

fn batch_item(row: &IntegrationRow, scope: Scope, action: RunAction) -> Option<SingleActionItem> {
    if !is_row_batch_selectable(row) {
        return None;
    }
    let cell = row.write_scope_cell(scope)?;
    let op = match (action, &cell.state) {
        (RunAction::Install, CellState::Status(EntryStatus::Missing)) => SingleOp::Install,
        (RunAction::Install, CellState::Status(EntryStatus::Stale)) => SingleOp::Update,
        (
            RunAction::Uninstall,
            CellState::Status(EntryStatus::Installed | EntryStatus::PendingUninstall),
        ) => SingleOp::Uninstall,
        _ => return None,
    };
    Some(SingleActionItem {
        key: row_key(row),
        hook_entry: row.hook_entry,
        op,
        target_path: cell.path.clone(),
    })
}

impl Batch {
    fn run(mut self) -> BatchFailures {
        let mut errors = BTreeMap::new();
        self.items
            .retain(|item| match execute_single_op(&self.target, item) {
                Ok(_) => false,
                Err(reason) => {
                    errors.insert(item.key.clone(), reason);
                    true
                }
            });
        BatchFailures {
            batch: self,
            errors,
        }
    }
}

fn batch_failure_note(
    page: Entity<IntegrationPage>,
    failed: Arc<BatchFailures>,
    text: String,
) -> Notification {
    let count = failed.errors.len();
    Notification::error(text)
        .id::<BatchFailures>()
        .action(move |_, _, _| {
            let page = page.clone();
            let failed = Arc::clone(&failed);
            Button::new("batch-retry-toast-btn")
                .label(format!("重试失败项 ({count})"))
                .on_click(move |_, window, cx| {
                    page.update(cx, |page, cx| page.retry_batch(&failed, window, cx));
                })
        })
        .autohide(false)
}

fn execute_config_op(
    ctx: &SingleActionContext,
    item: &SingleActionItem,
    scope_root: &Path,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), String> {
    match (item.op, item.key.kind) {
        (SingleOp::Install | SingleOp::Update, IntegrationKind::Hook) => {
            let entry = item
                .hook_entry
                .ok_or_else(|| "缺少 Hook 入口标识".to_owned())?;
            let exe = ctx
                .exe
                .as_deref()
                .ok_or_else(|| "未找到 forge 可执行文件，安装未执行".to_owned())?;
            install_hook_entry(ctx.agent, ctx.scope, scope_root, entry, exe, emit)
                .map_err(|e| e.to_string())?;
        }
        (SingleOp::Uninstall, IntegrationKind::Hook) => {
            let entry = item
                .hook_entry
                .ok_or_else(|| "缺少 Hook 入口标识".to_owned())?;
            uninstall_hook_entry(ctx.agent, ctx.scope, scope_root, entry, emit)
                .map_err(|e| e.to_string())?;
        }
        (SingleOp::Install | SingleOp::Update, IntegrationKind::Mcp) => {
            let exe = ctx
                .exe
                .as_deref()
                .ok_or_else(|| "未找到 forge 可执行文件，安装未执行".to_owned())?;
            let claude_cmd = ctx
                .claude_command
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned());
            let mcp_env = McpEnv {
                scope: ctx.scope,
                root: scope_root,
                exe,
                forge_home: &ctx.forge_home,
                claude_command: claude_cmd.as_deref(),
                eager_tool_names: &forge_mcp::TOOL_NAMES,
                duplicate_override: (item.op == SingleOp::Update)
                    .then_some(DuplicatePolicy::Overwrite),
            };
            install_mcp(ctx.agent, &mcp_env, &*ctx.runner, emit).map_err(|e| e.to_string())?;
        }
        (SingleOp::Uninstall, IntegrationKind::Mcp) => {
            let claude_cmd = ctx
                .claude_command
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned());
            uninstall_mcp(
                ctx.agent,
                ctx.scope,
                scope_root,
                &*ctx.runner,
                claude_cmd.as_deref(),
                emit,
            )
            .map_err(|e| e.to_string())?;
        }

        _ => return Err("该条目不支持此操作".to_owned()),
    }
    Ok(())
}

impl SingleActionContext {
    fn scope_root(&self) -> Result<&Path, String> {
        match self.scope {
            Scope::User => Ok(&self.user_root),
            Scope::Project => self
                .project_root
                .as_deref()
                .ok_or_else(|| "该项目没有工作目录根，操作未执行".to_owned()),
        }
    }

    fn asset_env(&self) -> AssetEnv<'_> {
        AssetEnv {
            scope: self.scope,
            home_root: &self.user_root,
            project_root: self
                .project_root
                .as_deref()
                .unwrap_or(self.user_root.as_path()),
            now_utc: chrono::Utc::now(),
        }
    }
}

fn execute_single_op(
    ctx: &SingleActionContext,
    item: &SingleActionItem,
) -> Result<Vec<(bool, String)>, String> {
    let scope_root = ctx.scope_root()?;
    let asset_env = ctx.asset_env();
    let mut lines = Vec::new();
    let mut emit = |stdout: bool, text: &str| {
        lines.push((stdout, text.to_owned()));
    };
    execute_asset_op(ctx, item, scope_root, &asset_env, &mut emit)?;
    Ok(lines)
}

fn execute_asset_op(
    ctx: &SingleActionContext,
    item: &SingleActionItem,
    scope_root: &Path,
    asset_env: &AssetEnv,
    emit: &mut dyn FnMut(bool, &str),
) -> Result<(), String> {
    let name = item.key.name.as_str();
    match (item.op, item.key.kind, item.key.origin) {
        (SingleOp::RemoveExternal, IntegrationKind::Skill, IntegrationOrigin::External) => {
            remove_external_skill(ctx.agent, ctx.scope, scope_root, name)
                .map_err(|e| e.to_string())?;
        }
        (SingleOp::RemoveExternal, IntegrationKind::Expert, IntegrationOrigin::External) => {
            remove_external_expert(ctx.agent, ctx.scope, scope_root, name)
                .map_err(|e| e.to_string())?;
        }
        (
            SingleOp::Install | SingleOp::Update,
            IntegrationKind::Skill,
            IntegrationOrigin::Builtin,
        ) => {
            install_skill(ctx.agent, asset_env, &SkillRef::Builtin { name }, emit)
                .map_err(|e| e.to_string())?;
        }
        (
            SingleOp::Install | SingleOp::Update,
            IntegrationKind::Skill,
            IntegrationOrigin::Custom,
        ) => {
            capabilities::install_custom_skill(&ctx.forge_home, ctx.agent, asset_env, name, emit)
                .map_err(|e| e.to_string())?;
        }
        (SingleOp::Uninstall, IntegrationKind::Skill, IntegrationOrigin::Builtin) => {
            uninstall_skill(ctx.agent, asset_env, name, &[], emit).map_err(|e| e.to_string())?;
        }
        (SingleOp::Uninstall, IntegrationKind::Skill, IntegrationOrigin::Custom) => {
            capabilities::uninstall_custom_skill(&ctx.forge_home, ctx.agent, asset_env, name, emit)
                .map_err(|e| e.to_string())?;
        }
        (
            SingleOp::Install | SingleOp::Update,
            IntegrationKind::Expert,
            IntegrationOrigin::Builtin,
        ) => {
            install_expert(ctx.agent, asset_env, &ExpertRef::Builtin { name }, emit)
                .map_err(|e| e.to_string())?;
        }
        (
            SingleOp::Install | SingleOp::Update,
            IntegrationKind::Expert,
            IntegrationOrigin::Custom,
        ) => {
            capabilities::install_custom_expert(&ctx.forge_home, ctx.agent, asset_env, name, emit)
                .map_err(|e| e.to_string())?;
        }
        (SingleOp::Uninstall, IntegrationKind::Expert, IntegrationOrigin::Builtin) => {
            uninstall_expert(ctx.agent, asset_env, name, emit).map_err(|e| e.to_string())?;
        }
        (SingleOp::Uninstall, IntegrationKind::Expert, IntegrationOrigin::Custom) => {
            capabilities::uninstall_custom_expert(
                &ctx.forge_home,
                ctx.agent,
                asset_env,
                name,
                emit,
            )
            .map_err(|e| e.to_string())?;
        }
        (_, IntegrationKind::Hook | IntegrationKind::Mcp, IntegrationOrigin::Builtin) => {
            execute_config_op(ctx, item, scope_root, emit)?;
        }
        _ => return Err("该条目不支持此操作".to_owned()),
    }
    Ok(())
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

fn agent_root_hint(definition: &AgentDefinition) -> String {
    let skill_dir = Path::new(definition.install.user.skill_dir.0);
    let top = skill_dir.components().next().map_or_else(String::new, |c| {
        c.as_os_str().to_string_lossy().into_owned()
    });
    if top.is_empty() {
        String::new()
    } else {
        format!("~/{top}")
    }
}

struct IntegrationDelegate {
    rows: Vec<IntegrationRow>,
    app: Option<Agent>,
    builtin_panel: Option<BuiltinPanel>,
    selected_keys: BTreeSet<RowKey>,
    batch_errors: BTreeMap<RowKey, String>,
    user_root_hint: String,
    highlighted_entry: Option<RowHighlight>,
    project_name: Option<String>,
    entry_width: Pixels,
    storage_width: Pixels,
    page: WeakEntity<IntegrationPage>,
}

#[derive(Clone, Copy)]
enum IntegrationLine<'a> {
    Header(&'a str),
    Warning(&'a str),
    Row(usize),
    Empty,
}

impl IntegrationDelegate {
    fn builtin_layout(&self) -> (usize, usize) {
        let Some(panel) = self.builtin_panel.as_ref() else {
            return (self.rows.len(), 0);
        };
        let warning = usize::from(panel.warning.is_some());
        (self.builtin_insertion_index(), 1 + warning)
    }

    fn builtin_insertion_index(&self) -> usize {
        self.rows
            .iter()
            .position(|row| {
                row.origin == IntegrationOrigin::AppBuiltin
                    || (row.origin == IntegrationOrigin::External
                        && matches!(row.kind, IntegrationKind::Hook | IntegrationKind::Mcp))
            })
            .unwrap_or(self.rows.len())
    }

    fn builtin_line_at(&self, row_ix: usize) -> IntegrationLine<'_> {
        let (insertion, extras) = self.builtin_layout();
        let Some(panel) = self.builtin_panel.as_ref() else {
            return IntegrationLine::Row(row_ix);
        };
        if row_ix == insertion {
            let Some(header) = panel.header.as_deref() else {
                return IntegrationLine::Empty;
            };
            return IntegrationLine::Header(header);
        }
        if panel.warning.is_some() && row_ix == insertion + 1 {
            let Some(message) = panel.warning.as_deref() else {
                return IntegrationLine::Empty;
            };
            return IntegrationLine::Warning(message);
        }
        let data_ix = if row_ix < insertion {
            row_ix
        } else {
            row_ix - extras
        };
        IntegrationLine::Row(data_ix)
    }

    fn table_index_for_data(&self, data_ix: usize) -> usize {
        let (insertion, extras) = self.builtin_layout();
        if data_ix < insertion {
            data_ix
        } else {
            data_ix + extras
        }
    }

    fn render_builtin_line(line: IntegrationLine<'_>, col_ix: usize, cx: &App) -> AnyElement {
        if col_ix != 2 {
            return div().into_any_element();
        }
        match line {
            IntegrationLine::Header(text) => {
                let theme = cx.theme();
                div()
                    .id("integration-builtin-group-header")
                    .test_support()
                    .test_text(text.to_owned())
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.muted_foreground)
                            .whitespace_normal()
                            .child(text.to_owned()),
                    )
                    .into_any_element()
            }
            IntegrationLine::Warning(message) => div()
                .id("integration-builtin-warning")
                .test_support()
                .test_text(message.to_owned())
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .child(widgets::warning_alert(
                    "integration-builtin-warning-alert",
                    message.to_owned(),
                ))
                .into_any_element(),
            IntegrationLine::Row(_) | IntegrationLine::Empty => div().into_any_element(),
        }
    }
}

const FIXED_CHECK_WIDTH: f32 = 40.;
const FIXED_ACTION_WIDTH: f32 = 84.;
const ENTRY_MIN_WIDTH: f32 = 180.;
const STORAGE_MIN_WIDTH: f32 = 360.;
const CELL_PATH_RESERVE: f32 = 248.;

#[must_use]
fn table_column_widths(viewport: Pixels) -> (Pixels, Pixels) {
    let remaining = (viewport - px(FIXED_CHECK_WIDTH + FIXED_ACTION_WIDTH))
        .max(px(ENTRY_MIN_WIDTH + STORAGE_MIN_WIDTH));
    let entry_width = (remaining * 0.34).max(px(ENTRY_MIN_WIDTH));
    let storage_width = (remaining - entry_width).max(px(STORAGE_MIN_WIDTH));
    (entry_width, storage_width)
}

fn inline_op_for_cell(row: &IntegrationRow, cell: &ScopeCell) -> Option<(SingleOp, &'static str)> {
    match (&cell.state, row.origin) {
        (
            CellState::Status(EntryStatus::Missing),
            IntegrationOrigin::Builtin | IntegrationOrigin::Custom,
        )
        | (CellState::Registry, IntegrationOrigin::Builtin) => Some((SingleOp::Install, "安装")),
        (
            CellState::Status(EntryStatus::Stale),
            IntegrationOrigin::Builtin | IntegrationOrigin::Custom,
        ) => Some((SingleOp::Update, "更新")),
        (
            CellState::Status(EntryStatus::Foreign),
            IntegrationOrigin::Builtin | IntegrationOrigin::Custom,
        ) => Some((SingleOp::Update, "覆盖更新")),
        (
            CellState::Status(EntryStatus::Installed | EntryStatus::PendingUninstall),
            IntegrationOrigin::Builtin | IntegrationOrigin::Custom,
        ) => Some((SingleOp::Uninstall, "卸载")),

        (CellState::External, IntegrationOrigin::External)
            if matches!(row.kind, IntegrationKind::Skill | IntegrationKind::Expert) =>
        {
            Some((SingleOp::RemoveExternal, "卸载"))
        }
        _ => None,
    }
}

fn placement_cell_id(row_ix: usize, scope: PlacementScope) -> String {
    let tag = match scope {
        PlacementScope::User => "user",
        PlacementScope::Project => "project",
        PlacementScope::Builtin => "builtin",
    };
    format!("integration-row-{row_ix}-{tag}-cell")
}

fn placement_line_label(scope: PlacementScope, row: &IntegrationRow) -> String {
    match scope {
        PlacementScope::User => "用户级".to_owned(),
        PlacementScope::Project => "项目级".to_owned(),
        PlacementScope::Builtin => row.source_label.clone(),
    }
}

fn cell_state_word(state: &CellState) -> String {
    match state {
        CellState::Status(status) => {
            widgets::status_word(catalog::entry_status(*status)).to_owned()
        }
        CellState::External => "已安装".to_owned(),
        CellState::Disabled => "已禁用".to_owned(),
        CellState::Unsupported => "不支持".to_owned(),
        CellState::Registry => "注册表（需手工核对）".to_owned(),
        CellState::AppBuiltin => "随应用".to_owned(),
        CellState::NameConflict { source } => format!("⚠ 同名 · {source}"),
        CellState::NoProject => "选项目后可用".to_owned(),
        CellState::Absent => "—".to_owned(),
    }
}

fn state_pill(state: &CellState, word: &str, muted: gpui_kit::Hsla, cx: &App) -> AnyElement {
    match state {
        CellState::NoProject => div()
            .text_size(px(11.5))
            .text_color(muted)
            .opacity(0.6)
            .child(word.to_owned())
            .into_any_element(),
        CellState::Absent => div()
            .text_size(px(11.5))
            .text_color(muted)
            .child(word.to_owned())
            .into_any_element(),
        CellState::Status(status) => widgets::pill(
            cx,
            widgets::status_pill_variant(catalog::entry_status(*status)),
            word,
        ),
        CellState::External
        | CellState::Disabled
        | CellState::Unsupported
        | CellState::Registry
        | CellState::AppBuiltin => widgets::pill(cx, widgets::PillVariant::Gray, word),
        CellState::NameConflict { .. } => widgets::pill(cx, widgets::PillVariant::Amber, word),
    }
}

struct PlacementLine<'a> {
    id: SharedString,
    label: String,
    root_hint: &'a str,
    path_width: Pixels,
    plugin_version: Option<String>,
    row_ix: usize,
    page: &'a WeakEntity<IntegrationPage>,
}

impl PlacementLine<'_> {
    fn render(
        &self,
        scope: PlacementScope,
        row: &IntegrationRow,
        cell: &ScopeCell,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let state_word = cell_state_word(&cell.state);
        let action = inline_op_for_cell(row, cell).and_then(|(op, action_label)| {
            scope
                .write_scope()
                .map(|write_scope| (op, action_label, write_scope))
        });
        let path = Self::path_pair(cell);
        let path_placeholder = (matches!(cell.state, CellState::AppBuiltin) && cell.path.is_none())
            .then(|| "编译内置".to_owned());
        let display_rel = path
            .as_ref()
            .map(|(rel, _)| middle_ellipsis(rel, self.path_width))
            .or(path_placeholder);

        let mut parts = vec![self.label.clone()];
        if !self.root_hint.is_empty() {
            parts.push(self.root_hint.to_owned());
        }
        parts.push(state_word.clone());
        if let Some((_, action_label, _)) = &action {
            parts.push((*action_label).to_owned());
        }
        if let Some(display) = &display_rel {
            parts.push(display.clone());
        }

        let mut line = h_flex()
            .id(self.id.clone())
            .test_support()
            .test_text(parts.join("|"))
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .when_some(self.plugin_version.clone(), |line, version| {
                line.tooltip(move |window, cx| {
                    Tooltip::new(format!("插件版本 {version}")).build(window, cx)
                })
            })
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.foreground)
                    .whitespace_nowrap()
                    .child(self.label.clone()),
            );
        if !self.root_hint.is_empty() {
            line = line.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(10.5))
                    .text_color(muted)
                    .whitespace_nowrap()
                    .child(self.root_hint.to_owned()),
            );
        }
        line = line.child(Self::state_element(
            self.row_ix,
            cell,
            &state_word,
            self.page.clone(),
            muted,
            cx,
        ));
        if let Some((op, action_label, write_scope)) = action {
            let page = self.page.clone();
            let row_owned = row.clone();
            line = line.child(
                Button::new(SharedString::from(format!("{}-act", self.id)))
                    .outline()
                    .small()
                    .label(action_label)
                    .on_click(move |_, window, cx| {
                        let _ = page.update(cx, |page, cx| {
                            page.trigger_cell_action(&row_owned, write_scope, op, window, cx);
                        });
                    }),
            );
        }
        if let Some(display) = &display_rel {
            line = line.child(Self::path_cell(
                &self.id,
                display,
                path.as_ref(),
                &theme.mono_font_family,
                muted,
            ));
        }
        line.into_any_element()
    }

    fn state_element(
        row_ix: usize,
        cell: &ScopeCell,
        state_word: &str,
        page: WeakEntity<IntegrationPage>,
        muted: gpui_kit::Hsla,
        cx: &App,
    ) -> AnyElement {
        let Some(target) = conflict_target(cell) else {
            return state_pill(&cell.state, state_word, muted, cx);
        };
        div()
            .id(SharedString::from(format!(
                "integration-row-{row_ix}-conflict"
            )))
            .test_support()
            .test_text(state_word.to_owned())
            .cursor_pointer()
            .on_click(move |_, window, cx| {
                let target = target.clone();
                let _ = page.update(cx, |page, cx| {
                    page.highlight_conflict(target, window, cx);
                });
            })
            .child(state_pill(&cell.state, state_word, muted, cx))
            .into_any_element()
    }

    fn path_pair(cell: &ScopeCell) -> Option<(String, PathBuf)> {
        let show_path = !matches!(
            cell.state,
            CellState::Status(EntryStatus::Missing)
                | CellState::NoProject
                | CellState::Absent
                | CellState::Unsupported
                | CellState::Disabled
        );
        show_path
            .then(|| cell.rel_path.clone().zip(cell.path.clone()))
            .flatten()
    }

    fn path_cell(
        id: &str,
        display: &str,
        path: Option<&(String, PathBuf)>,
        mono: &SharedString,
        muted: gpui_kit::Hsla,
    ) -> AnyElement {
        let Some((rel, full_path)) = path else {
            return div()
                .id(SharedString::from(format!("{id}-path")))
                .test_support()
                .test_text(display.to_owned())
                .min_w_0()
                .flex_shrink_1()
                .overflow_hidden()
                .font_family(mono.clone())
                .text_size(px(10.5))
                .text_color(muted)
                .whitespace_nowrap()
                .text_ellipsis()
                .child(display.to_owned())
                .into_any_element();
        };
        let tip_path = full_path.display().to_string();
        let copy_path = rel.clone();
        div()
            .id(SharedString::from(format!("{id}-path")))
            .test_support()
            .test_text(display.to_owned())
            .min_w_0()
            .flex_shrink_1()
            .overflow_hidden()
            .cursor_pointer()
            .font_family(mono.clone())
            .text_size(px(10.5))
            .text_color(muted)
            .whitespace_nowrap()
            .text_ellipsis()
            .child(display.to_owned())
            .tooltip(move |window, cx| Tooltip::new(tip_path.clone()).build(window, cx))
            .on_click({
                move |_, window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_path.clone()));
                    window.push_notification(
                        Notification::info(format!("已复制路径：{copy_path}")).autohide(true),
                        cx,
                    );
                }
            })
            .into_any_element()
    }
}

fn origin_pill_label(origin: IntegrationOrigin) -> &'static str {
    match origin {
        IntegrationOrigin::Builtin => "内置",
        IntegrationOrigin::Custom => "自定义",
        IntegrationOrigin::External => "外部",
        IntegrationOrigin::AppBuiltin => "应用内置",
    }
}

fn popover_kv_line(label: &str, value: String, mono: &SharedString, cx: &App) -> AnyElement {
    let theme = cx.theme();
    v_flex()
        .w_full()
        .min_w_0()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.muted_foreground)
                .child(label.to_owned()),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .whitespace_normal()
                .px(px(8.))
                .py(px(5.))
                .rounded(theme.radius)
                .bg(theme.secondary)
                .font_family(mono.clone())
                .text_size(px(11.5))
                .line_height(px(17.))
                .text_color(theme.foreground)
                .child(value),
        )
        .into_any_element()
}

fn render_detail_popover_body(
    row_ix: usize,
    row: &IntegrationRow,
    mono: &SharedString,
    cx: &App,
) -> Vec<AnyElement> {
    let theme = cx.theme();
    match &row.detail {
        catalog::IntegrationRowDetail::Hook {
            matcher, command, ..
        } => vec![
            popover_kv_line(
                "匹配器",
                matcher.clone().unwrap_or_else(|| "—".to_owned()),
                mono,
                cx,
            ),
            popover_kv_line(
                "命令",
                if command.trim().is_empty() {
                    "—".to_owned()
                } else {
                    command.clone()
                },
                mono,
                cx,
            ),
        ],
        catalog::IntegrationRowDetail::Mcp {
            mcp_type,
            command,
            args,
            url,
            env,
            ..
        } => {
            let mut items = vec![popover_kv_line("mcp type", mcp_type.clone(), mono, cx)];
            if let Some(url) = url.as_ref().filter(|u| !u.trim().is_empty()) {
                items.push(popover_kv_line("url", url.clone(), mono, cx));
            }
            if let Some(cmd) = command.as_ref().filter(|c| !c.trim().is_empty()) {
                items.push(popover_kv_line("command", cmd.clone(), mono, cx));
            }
            if !args.is_empty() || command.is_some() {
                let args_text = if args.is_empty() {
                    "—".to_owned()
                } else {
                    args.join(" ")
                };
                items.push(popover_kv_line("args", args_text, mono, cx));
            }
            let env_text = if env.is_empty() {
                "—".to_owned()
            } else {
                env.iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            items.push(popover_kv_line("env", env_text, mono, cx));
            items
        }
        catalog::IntegrationRowDetail::Description => {
            let body_text = if row.origin == IntegrationOrigin::AppBuiltin {
                row.description.trim()
            } else {
                row.summary.trim()
            };
            let desc = if body_text.is_empty() {
                "暂无描述".to_owned()
            } else {
                body_text.to_owned()
            };
            vec![
                div()
                    .id(SharedString::from(format!("detail-pop-{row_ix}-body")))
                    .test_support()
                    .test_text(desc.clone())
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(theme.secondary_foreground)
                    .child(desc)
                    .into_any_element(),
            ]
        }
    }
}

fn render_detail_popover(row_ix: usize, row: &IntegrationRow, cx: &App) -> AnyElement {
    let mono = cx.theme().mono_font_family.clone();
    let title = match &row.detail {
        catalog::IntegrationRowDetail::Hook { event_name, .. } => event_name.clone(),
        catalog::IntegrationRowDetail::Mcp { service_name, .. } => service_name.clone(),
        catalog::IntegrationRowDetail::Description => row.name.clone(),
    };
    v_flex()
        .id(SharedString::from(format!("detail-pop-{row_ix}-content")))
        .test_support()
        .w(px(630.))
        .max_w(px(630.))
        .overflow_hidden()
        .whitespace_normal()
        .gap(px(8.))
        .p(px(2.))
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .flex_wrap()
                .gap(px(6.))
                .child(
                    div()
                        .font_family(mono.clone())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(13.))
                        .child(title),
                )
                .child(widgets::pill(
                    cx,
                    widgets::PillVariant::Default,
                    row.kind.label(),
                ))
                .child(widgets::pill(
                    cx,
                    widgets::PillVariant::Default,
                    origin_pill_label(row.origin),
                )),
        )
        .children(render_detail_popover_body(row_ix, row, &mono, cx))
        .into_any_element()
}

fn wrap_entry_popover(
    row_ix: usize,
    row: IntegrationRow,
    trigger_body: impl IntoElement,
) -> AnyElement {
    let trigger_btn = Button::new(SharedString::from(format!(
        "integration-row-{row_ix}-entry-btn"
    )))
    .ghost()
    .w_full()
    .min_w_0()
    .h_auto()
    .p_0()
    .child(trigger_body);
    Popover::new(SharedString::from(format!("detail-pop-{row_ix}")))
        .anchor(Anchor::BottomLeft)
        .offset(px(6.))
        .trigger(trigger_btn)
        .content(move |_: &mut PopoverState, _, cx| render_detail_popover(row_ix, &row, cx))
        .into_any_element()
}

struct EntryPresentation {
    meta: String,
    reason: Option<String>,
    full_summary: Option<String>,
    is_placeholder: bool,
}

fn command_summary_entry(row: &IntegrationRow) -> bool {
    !row.summary.is_empty() && matches!(row.kind, IntegrationKind::Hook | IntegrationKind::Mcp)
}

fn entry_origin_label(row: &IntegrationRow) -> &str {
    if row.origin == IntegrationOrigin::AppBuiltin {
        row.source_detail.as_str()
    } else {
        row.origin.label()
    }
}

fn base_entry_meta(row: &IntegrationRow, has_cmd_summary: bool) -> String {
    let origin_label = entry_origin_label(row);
    if has_cmd_summary {
        format!("{} · {} · {}", row.kind.label(), origin_label, row.summary)
    } else {
        format!("{} · {}", row.kind.label(), origin_label)
    }
}

fn placeholder_summary_span(row_ix: usize, summary: &str) -> AnyElement {
    div()
        .id(SharedString::from(format!(
            "integration-row-{row_ix}-placeholder"
        )))
        .test_support()
        .min_w_0()
        .text_ellipsis()
        .italic()
        .child(summary.to_owned())
        .when_some(
            (summary.contains(FORGE_CLI_PLACEHOLDER)).then(|| CLI_PLACEHOLDER_TIP.to_owned()),
            |el, tip| el.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx)),
        )
        .into_any_element()
}

fn builtin_entry_summary(
    row_ix: usize,
    row: &IntegrationRow,
    muted: gpui_kit::Hsla,
) -> Option<AnyElement> {
    (row.origin == IntegrationOrigin::AppBuiltin && !row.summary.is_empty()).then(|| {
        div()
            .id(SharedString::from(format!(
                "integration-row-{row_ix}-summary"
            )))
            .test_support()
            .test_text(row.summary.clone())
            .min_w_0()
            .text_size(px(10.5))
            .text_color(muted)
            .text_ellipsis()
            .child(row.summary.clone())
            .into_any_element()
    })
}

impl IntegrationDelegate {
    fn entry_presentation(&self, row: &IntegrationRow) -> EntryPresentation {
        let has_cmd_summary = command_summary_entry(row);
        let reason = self
            .batch_errors
            .get(&row_key(row))
            .map(|error| (*error).clone());
        let meta = reason
            .as_ref()
            .map_or(base_entry_meta(row, has_cmd_summary), |error| {
                format!("失败：{error}")
            });
        EntryPresentation {
            is_placeholder: has_cmd_summary && row.summary.contains(FORGE_CLI_PLACEHOLDER),
            full_summary: reason
                .clone()
                .or_else(|| has_cmd_summary.then(|| row.summary.clone())),
            reason,
            meta,
        }
    }

    fn entry_meta_line(
        row_ix: usize,
        presentation: EntryPresentation,
        summary_span: Option<AnyElement>,
        meta_prefix: String,
        cx: &App,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        h_flex()
            .id(SharedString::from(format!("integration-row-{row_ix}-meta")))
            .items_center()
            .min_w_0()
            .overflow_hidden()
            .text_size(px(11.))
            .text_color(if presentation.reason.is_some() {
                cx.theme().danger_foreground
            } else {
                muted
            })
            .when_some(summary_span, |el, span| {
                el.child(
                    div()
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .child(meta_prefix.clone()),
                )
                .child(span)
            })
            .when(!presentation.is_placeholder, |el| {
                el.child(div().min_w_0().text_ellipsis().child(meta_prefix))
            })
            .when_some(
                presentation
                    .full_summary
                    .filter(|_| !presentation.is_placeholder),
                |el, tip| el.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx)),
            )
            .into_any_element()
    }

    fn entry_trigger(
        row_ix: usize,
        row: &IntegrationRow,
        presentation: EntryPresentation,
        cx: &App,
    ) -> AnyElement {
        let mono = cx.theme().mono_font_family.clone();
        let muted = cx.theme().muted_foreground;
        let summary_span = presentation
            .is_placeholder
            .then(|| placeholder_summary_span(row_ix, &row.summary));
        let meta_prefix = match (&summary_span, presentation.meta.rfind(&row.summary)) {
            (Some(_), Some(at)) => presentation.meta[..at].to_owned(),
            _ => presentation.meta.clone(),
        };
        let mut entry_trigger = v_flex()
            .id(SharedString::from(format!(
                "integration-row-{row_ix}-entry"
            )))
            .test_support()
            .test_text(format!("{}|{}", row.name, presentation.meta))
            .w_full()
            .cursor_pointer()
            .gap(px(2.))
            .min_w_0()
            .child(
                div()
                    .font_family(mono)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(12.))
                    .text_ellipsis()
                    .child(row.name.clone()),
            )
            .child(Self::entry_meta_line(
                row_ix,
                presentation,
                summary_span,
                meta_prefix,
                cx,
            ));
        if let Some(summary) = builtin_entry_summary(row_ix, row, muted) {
            entry_trigger = entry_trigger.child(summary);
        }
        entry_trigger.into_any_element()
    }

    fn render_entry(&self, row_ix: usize, row: IntegrationRow, cx: &App) -> AnyElement {
        let presentation = self.entry_presentation(&row);
        let entry_trigger = Self::entry_trigger(row_ix, &row, presentation, cx);
        wrap_entry_popover(row_ix, row, entry_trigger)
    }

    fn render_shortcut(&self, row_ix: usize, row: &IntegrationRow) -> AnyElement {
        div()
            .id(SharedString::from(format!(
                "integration-row-{row_ix}-action"
            )))
            .test_support()
            .when_some(nav_event_of(row, self.app), |cell, (event, label)| {
                let page = self.page.clone();
                cell.child(
                    Button::new(SharedString::from(format!("goto-{row_ix}")))
                        .outline()
                        .small()
                        .label(label)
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
                        .outline()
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
            .into_any_element()
    }

    fn render_storage_cell(
        &self,
        row_ix: usize,
        row: &IntegrationRow,
        path_width: Pixels,
        cx: &App,
    ) -> AnyElement {
        let project_hint = self.project_name.as_deref().unwrap_or("");
        let plugin_version = self
            .builtin_panel
            .as_ref()
            .and_then(|panel| panel.plugin_versions.get(&row_key(row)))
            .cloned();
        v_flex()
            .gap(px(4.))
            .min_w_0()
            .children(row.placements.iter().map(|placement| {
                let root_hint = match placement.scope {
                    PlacementScope::User => self.user_root_hint.as_str(),
                    PlacementScope::Project => project_hint,
                    PlacementScope::Builtin => "",
                };
                PlacementLine {
                    id: SharedString::from(placement_cell_id(row_ix, placement.scope)),
                    label: placement_line_label(placement.scope, row),
                    root_hint,
                    path_width,
                    plugin_version: plugin_version.clone(),
                    row_ix,
                    page: &self.page,
                }
                .render(placement.scope, row, &placement.cell, cx)
            }))
            .into_any_element()
    }
}
impl TableDelegate for IntegrationDelegate {
    fn render_last_empty_col(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div().w_0()
    }

    fn columns_count(&self, _: &App) -> usize {
        4
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len() + self.builtin_layout().1
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let highlighted = self
            .rows
            .get(row_ix)
            .zip(self.highlighted_entry.as_ref())
            .is_some_and(|(row, highlight)| highlighted_row(row, Some(highlight)));
        let row = div().id(("row", row_ix));
        if highlighted {
            row.bg(cx.theme().list_active)
        } else {
            row
        }
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        match col_ix {
            0 => Column::new("select", "").width(px(FIXED_CHECK_WIDTH)),
            1 => Column::new("entry", "条目")
                .width(self.entry_width)
                .min_width(px(ENTRY_MIN_WIDTH)),
            2 => Column::new("storage", "存储路径")
                .width(self.storage_width)
                .min_width(px(STORAGE_MIN_WIDTH)),
            _ => Column::new("action", "快捷")
                .width(px(FIXED_ACTION_WIDTH))
                .fixed_right(),
        }
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        if col_ix == 0 {
            let selectable: Vec<RowKey> = self
                .rows
                .iter()
                .filter(|r| is_row_batch_selectable(r))
                .map(row_key)
                .collect();
            let all_selected =
                !selectable.is_empty() && selectable.iter().all(|k| self.selected_keys.contains(k));
            let page = self.page.clone();
            return div()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Checkbox::new("integration-select-all")
                        .checked(all_selected)
                        .disabled(selectable.is_empty())
                        .on_click(move |checked, _, cx| {
                            let checked = *checked;
                            let _ = page.update(cx, |page, cx| {
                                page.toggle_select_all(checked, cx);
                            });
                        }),
                )
                .into_any_element();
        }
        let column = self.column(col_ix, cx);
        div()
            .id(SharedString::from(format!("integration-th-{}", column.key)))
            .test_support()
            .test_text(column.name.clone())
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(cx.theme().muted_foreground)
            .child(column.name)
            .into_any_element()
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        if !matches!(self.builtin_line_at(row_ix), IntegrationLine::Row(_)) {
            return Self::render_builtin_line(self.builtin_line_at(row_ix), col_ix, cx);
        }
        let IntegrationLine::Row(data_ix) = self.builtin_line_at(row_ix) else {
            return div().into_any_element();
        };
        let Some(row) = self.rows.get(data_ix) else {
            return div().into_any_element();
        };
        let row = row.clone();
        let key = row_key(&row);
        match col_ix {
            0 => {
                let selectable = is_row_batch_selectable(&row);
                let checked = selectable && self.selected_keys.contains(&key);
                let page = self.page.clone();
                div()
                    .id(SharedString::from(format!(
                        "integration-row-{row_ix}-check-cell"
                    )))
                    .test_support()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Checkbox::new(SharedString::from(format!(
                            "integration-row-{row_ix}-check"
                        )))
                        .checked(checked)
                        .disabled(!selectable)
                        .on_click(move |checked, _, cx| {
                            let checked = *checked;
                            let key_arg = key.clone();
                            let _ = page.update(cx, |page, cx| {
                                page.toggle_row_selection(key_arg, checked, cx);
                            });
                        }),
                    )
                    .into_any_element()
            }
            1 => self.render_entry(row_ix, row, cx),
            2 => {
                let path_width = (self.storage_width - px(CELL_PATH_RESERVE)).max(px(120.));
                self.render_storage_cell(row_ix, &row, path_width, cx)
                    .into_any_element()
            }
            _ => self.render_shortcut(row_ix, &row),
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

fn overall_item_count(agent: Agent, custom: usize) -> usize {
    SKILLS.len() + EXPERTS.len() + custom + agent.definition().hook.install.entries.len() + 1
}

fn overall_paths(agent: Agent, scope: Scope, root: &Path) -> String {
    let layout = agent.definition().install.layout(scope);
    let skills = layout.skill_dir.resolve(root);
    let experts = layout.agents_dir.resolve(root);
    if skills.parent() == experts.parent() {
        return skills.parent().unwrap_or(root).display().to_string();
    }
    format!("技能 {} · 专家 {}", skills.display(), experts.display())
}

fn overall_blocks(agents: &BTreeSet<usize>, scope: Scope, root: &Path) -> String {
    let files: Vec<_> = agents
        .iter()
        .filter_map(|&ix| AGENTS[ix].definition().install.layout(scope).agents_md)
        .map(|path| path.resolve(root).display().to_string())
        .collect();
    if files.is_empty() {
        "此选择不涉及指令托管块".to_owned()
    } else {
        format!("指令托管块 · {}", files.join("、"))
    }
}

pub struct IntegrationPage {
    state: IntegrationState,
    env: Option<IntegrationPageEnv>,
    forge_root: PathBuf,
    all_rows: Vec<IntegrationRow>,
    builtin_panel: Option<BuiltinPanel>,
    custom_error: Option<String>,
    scanning: bool,
    relocate_exe: bool,
    scan_generation: u64,
    status_filter: StatusFilter,
    highlighted_entry: Option<RowHighlight>,
    search_input: Entity<InputState>,
    search_query: String,
    selected_keys: BTreeSet<RowKey>,
    batch_scope: Scope,
    overall_agents: BTreeSet<usize>,
    enabled_custom_count: Option<usize>,
    failed_batch: Option<Arc<BatchFailures>>,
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
            .field("env", &self.env)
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
            page.select_agent(name.clone(), cx);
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
    let studio = cx.entity().downgrade();
    build_page(window, cx, seed, Some(studio), None)
}

pub fn build_with_env(
    window: &mut Window,
    cx: &mut App,
    seed: &PageSeed,
    studio: Option<WeakEntity<Studio>>,
    page_env: IntegrationPageEnv,
) -> Entity<IntegrationPage> {
    build_page(window, cx, seed, studio, Some(page_env))
}

fn build_page(
    window: &mut Window,
    cx: &mut App,
    seed: &PageSeed,
    studio: Option<WeakEntity<Studio>>,
    page_env: Option<IntegrationPageEnv>,
) -> Entity<IntegrationPage> {
    let mut state = IntegrationState::initial(&catalog::agent_display_names());
    if let Some(agent) = seed
        .selected_agent
        .as_ref()
        .or(seed.selection.as_ref())
        .filter(|name| agent_ix_of(name).is_some())
    {
        state = state.apply(IntegrationEvent::SelectAgent(Some(agent.clone())));
    }
    let highlight = match seed.nav.as_ref() {
        Some(NavTarget::AgentIntegration { highlight }) => {
            highlight.clone().map(RowHighlight::Name)
        }
        _ => None,
    };
    let (entry_width, storage_width) = table_column_widths(window.viewport_size().width);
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
            rows: Vec::new(),
            app: seed.selected_agent.as_deref().and_then(|name| {
                AGENTS
                    .iter()
                    .copied()
                    .find(|agent| agent.definition().identity.display_name == name)
            }),
            builtin_panel: None,
            selected_keys: BTreeSet::new(),
            batch_errors: BTreeMap::new(),
            user_root_hint: String::new(),
            highlighted_entry: highlight.clone(),
            project_name: seed.project_name.clone(),
            entry_width,
            storage_width,
            page: page.downgrade(),
        };
        let table = cx.new(|cx| TableState::new(delegate, window, cx));
        let mut instance = IntegrationPage {
            state,
            env: page_env,
            forge_root: studio_forge_root(cx),
            all_rows: Vec::new(),
            builtin_panel: None,
            custom_error: None,
            scanning: true,
            scan_generation: 0,
            relocate_exe: false,
            status_filter: StatusFilter::All,
            highlighted_entry: highlight,
            search_input,
            search_query: String::new(),
            selected_keys: BTreeSet::new(),
            batch_scope: Scope::User,
            overall_agents: BTreeSet::new(),
            enabled_custom_count: None,
            failed_batch: None,
            table,
            projects,
            project_key: seed.project_key.clone(),
            project_name: seed.project_name.clone(),
            project_root: seed.project_root.clone(),
            studio,
            project_select,
            agent_picker,
            adopt_dialog: None,
            _project_events: project_events,
            _agent_events: agent_events,
            _search_events: search_events,
        };
        instance.spawn_rescan(cx);
        instance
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
                page.selected_keys.clear();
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

    fn select_agent(&mut self, name: String, cx: &mut Context<Self>) {
        self.state.selected_agent = Some(name);
        self.selected_keys.clear();
        self.all_rows.clear();
        self.highlighted_entry = None;
        self.custom_error = None;
        if self.builtin_filter_display().is_none() {
            self.status_filter = StatusFilter::All;
        }
        self.apply_filters(cx);
        self.spawn_rescan(cx);
        cx.notify();
    }

    fn selected_agent_ix(&self) -> Option<usize> {
        let name = self.state.selected_agent.as_deref()?;
        AGENTS
            .iter()
            .position(|agent| agent.definition().identity.display_name == name)
    }

    fn selected_agent(&self) -> Option<&Agent> {
        self.selected_agent_ix().and_then(|ix| AGENTS.get(ix))
    }

    fn builtin_filter_display(&self) -> Option<String> {
        self.selected_agent()
            .filter(|agent| !agent.definition().builtin.is_empty())
            .map(|agent| agent.definition().identity.display_name.to_owned())
    }

    fn render_table(&self, cx: &Context<Self>) -> AnyElement {
        let page = cx.entity().downgrade();
        let current = self.table.read(cx).delegate();
        let widths = (current.entry_width, current.storage_width);
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .on_children_prepainted(move |bounds, _, cx| {
                let Some(bounds) = bounds.first() else { return };
                let width = bounds.size.width;
                if table_column_widths(width) != widths {
                    let page = page.clone();
                    cx.defer(move |cx| {
                        let _ = page.update(cx, |page, cx| page.update_column_widths(width, cx));
                    });
                }
            })
            .child(
                DataTable::new(&self.table)
                    .with_size(px(56.))
                    .header_row_height(px(34.)),
            )
            .into_any_element()
    }

    fn update_column_widths(&mut self, viewport: Pixels, cx: &mut Context<Self>) {
        if viewport <= px(0.) {
            return;
        }
        let (entry_width, storage_width) = table_column_widths(viewport);
        self.table.update(cx, |table, cx| {
            let d = table.delegate_mut();
            if d.entry_width != entry_width || d.storage_width != storage_width {
                d.entry_width = entry_width;
                d.storage_width = storage_width;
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
        let highlighted = self.highlighted_entry.clone();
        let highlight_ix = highlighted.as_ref().and_then(|highlight| {
            filtered
                .iter()
                .position(|row| highlighted_row(row, Some(highlight)))
        });
        let builtin_panel = self.builtin_panel.clone();
        let user_root_hint = self
            .selected_agent_ix()
            .and_then(|ix| AGENTS.get(ix))
            .map_or_else(String::new, |a| agent_root_hint(a.definition()));
        let selected_keys = self.selected_keys.clone();
        let errors = self
            .visible_failures()
            .map_or_else(BTreeMap::new, |failed| failed.errors.clone());
        self.table.update(cx, |table, cx| {
            let d = table.delegate_mut();
            d.rows = filtered;
            d.builtin_panel = builtin_panel;
            d.selected_keys = selected_keys;
            d.batch_errors = errors;
            d.user_root_hint = user_root_hint;
            d.app = self.selected_agent().copied();
            d.highlighted_entry = highlighted;
            d.project_name = project_name;
            let highlight_row_ix = highlight_ix.map(|data_ix| d.table_index_for_data(data_ix));
            table.refresh(cx);
            if let Some(row_ix) = highlight_row_ix {
                table.set_selected_row(row_ix, cx);
                table.scroll_to_row(row_ix, cx);
            }
        });
    }

    fn highlight_conflict(&mut self, target: RowKey, window: &mut Window, cx: &mut Context<Self>) {
        if !self.all_rows.iter().any(|row| row_key(row) == target) {
            return;
        }
        self.status_filter = StatusFilter::All;
        self.search_query.clear();
        self.search_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.highlighted_entry = Some(RowHighlight::Row(target));
        self.apply_filters(cx);
        cx.notify();
    }

    #[must_use]
    pub fn highlighted_entry_name(&self) -> Option<&str> {
        match self.highlighted_entry.as_ref() {
            Some(RowHighlight::Name(name)) => Some(name),
            Some(RowHighlight::Row(key)) => Some(key.name.as_str()),
            None => None,
        }
    }

    fn select_filter(&mut self, index: usize, cx: &mut Context<Self>) {
        self.status_filter = StatusFilter::from_index(index);
        self.selected_keys.clear();
        self.apply_filters(cx);
        cx.notify();
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_input
            .update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn search_focus_handle(&self, cx: &App) -> FocusHandle {
        self.search_input.read(cx).focus_handle(cx)
    }

    fn clear_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.status_filter = StatusFilter::All;
        self.selected_keys.clear();
        self.search_query.clear();
        self.search_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.apply_filters(cx);
        cx.notify();
    }

    #[must_use]
    pub fn env_exe(&self) -> Option<PathBuf> {
        self.env.as_ref().and_then(|env| env.exe.clone())
    }

    pub fn rescan_after_forge_cli_change(&mut self, cx: &mut Context<Self>) {
        self.relocate_exe = true;
        self.spawn_rescan(cx);
    }

    fn spawn_rescan(&mut self, cx: &mut Context<Self>) {
        let Some(agent_ix) = self.selected_agent_ix() else {
            return;
        };
        self.scan_generation = self.scan_generation.wrapping_add(1);
        let generation = self.scan_generation;
        self.scanning = true;
        let env = self.env.clone();
        let forge_root = self.forge_root.clone();
        let project_root = self.project_root.clone();
        let relocate_exe = std::mem::take(&mut self.relocate_exe);
        cx.spawn(async move |page, cx| {
            let (env, snapshot, builtin_panel, enabled_custom_count) = cx
                .background_spawn(async move {
                    let mut env = env.unwrap_or_else(|| IntegrationPageEnv::system(&forge_root));
                    if relocate_exe {
                        env.exe = catalog::forge_cli_location(&env.forge_home)
                            .map(|location| location.path);
                    }
                    let rows = catalog::scan_integration_rows(
                        agent_ix,
                        &env.forge_home,
                        &env.user_root,
                        project_root.as_deref(),
                        env.exe.as_deref(),
                    );
                    let builtin_panel = AGENTS
                        .get(agent_ix)
                        .and_then(|agent| builtin_panel(agent.definition(), &env.user_root));
                    let count = capabilities::list(&env.forge_home)
                        .ok()
                        .filter(|list| list.reports.is_empty())
                        .map(|list| list.entries.iter().filter(|entry| entry.enabled).count());
                    (env, rows, builtin_panel, count)
                })
                .await;
            let _ = page.update(cx, |page, cx| {
                if page.scan_generation != generation {
                    return;
                }
                page.env = Some(env);
                page.scanning = false;
                page.enabled_custom_count = enabled_custom_count;
                page.all_rows = snapshot.rows;
                page.builtin_panel = builtin_panel;
                page.custom_error = snapshot.custom_error;
                page.apply_filters(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_row_selection(&mut self, key: RowKey, checked: bool, cx: &mut Context<Self>) {
        if checked {
            self.selected_keys.insert(key);
        } else {
            self.selected_keys.remove(&key);
        }
        self.apply_filters(cx);
        cx.notify();
    }

    fn toggle_select_all(&mut self, checked: bool, cx: &mut Context<Self>) {
        let visible_selectable: Vec<RowKey> = self
            .table
            .read(cx)
            .delegate()
            .rows
            .iter()
            .filter(|r| is_row_batch_selectable(r))
            .map(row_key)
            .collect();
        if checked {
            for k in visible_selectable {
                self.selected_keys.insert(k);
            }
        } else {
            for k in visible_selectable {
                self.selected_keys.remove(&k);
            }
        }
        self.apply_filters(cx);
        cx.notify();
    }

    fn single_action_context(&self, agent: Agent, scope: Scope) -> Option<SingleActionContext> {
        let env = self.env.as_ref()?;
        Some(SingleActionContext {
            agent,
            scope,
            forge_home: env.forge_home.clone(),
            user_root: env.user_root.clone(),
            project_root: self.project_root.clone(),
            exe: env.exe.clone(),
            claude_command: env.claude_command.clone(),
            runner: Arc::clone(&env.runner),
        })
    }

    fn trigger_cell_action(
        &mut self,
        row: &IntegrationRow,
        scope: Scope,
        op: SingleOp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(agent_ix) = self.selected_agent_ix() else {
            return;
        };
        let Some(&agent) = AGENTS.get(agent_ix) else {
            return;
        };
        if self.scanning || self.state.busy || !self.all_rows.contains(row) {
            return;
        }
        let Some(ctx) = self.single_action_context(agent, scope) else {
            return;
        };
        if ctx.exe.is_none() {
            window.push_notification(Notification::error(CLI_MISSING_NO_RUN).autohide(false), cx);
            return;
        }
        let Some(cell) = row.write_scope_cell(scope) else {
            return;
        };
        let cell_state = &cell.state;
        let item = SingleActionItem {
            key: row_key(row),
            hook_entry: row.hook_entry,
            op,
            target_path: cell.path.clone(),
        };
        let user_installed = row
            .write_scope_cell(Scope::User)
            .is_some_and(|cell| cell.state.is_installed());
        if op.is_reversible(scope)
            && !matches!(
                cell_state,
                CellState::Status(EntryStatus::Foreign) | CellState::Registry
            )
        {
            self.run_single_action(ctx, item, user_installed, true, cx);
        } else {
            Self::open_single_confirm(ctx, item, cell_state, user_installed, window, cx);
        }
    }

    fn open_single_confirm(
        ctx: SingleActionContext,
        item: SingleActionItem,
        cell_state: &CellState,
        user_installed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scope_label = scope_name(ctx.scope);
        let path_text = item
            .target_path
            .as_ref()
            .map_or_else(|| "用户级注册表".to_owned(), |p| p.display().to_string());
        let (title, consequence, btn_label) = match (item.op, cell_state) {
            (SingleOp::RemoveExternal, _) => (
                format!("卸载外部{}「{}」", item.key.kind.label(), item.key.name),
                "将从磁盘移除该外部文件或目录，此操作不可恢复（符号链接仅移除链接本身）。",
                "确认卸载",
            ),
            (SingleOp::Uninstall, _) => (
                format!("从用户级卸载「{}」", item.key.name),
                "将从用户目录卸载，影响所有未单独安装该项的项目。",
                "确认卸载",
            ),
            (_, CellState::Registry) => (
                format!("登记「{}」", item.key.name),
                "无法读取用户级注册表状态，请先手工核对已有服务。登记将影响所有项目。",
                "确认登记",
            ),
            (_, CellState::Status(EntryStatus::Foreign)) => (
                format!("覆盖更新「{}」", item.key.name),
                "目标文件已被手工修改，继续更新将覆盖手工改动。",
                "确认覆盖更新",
            ),
            _ => (
                format!("{}「{}」", item.op.label(), item.key.name),
                "将在所选落点执行该操作。",
                "确认",
            ),
        };
        let page = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let page = page.clone();
            let target = ctx.clone();
            let selected = item.clone();
            let body = format!(
                "对象：{} · {}\n落点：{scope_label}\n路径：{path_text}\n{consequence}",
                ctx.agent.definition().identity.display_name,
                item.key.name
            );
            dialog
                .confirm()
                .width(px(560.))
                .title(title.clone())
                .description(
                    div()
                        .id("single-confirm-body")
                        .test_support()
                        .test_text(body.clone())
                        .child(body),
                )
                .cancel_text("取消")
                .ok_text(btn_label)
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = page.update(cx, |page, cx| {
                        page.run_single_action(
                            target.clone(),
                            selected.clone(),
                            user_installed,
                            false,
                            cx,
                        );
                    });
                    true
                })
        });
    }

    fn run_single_action(
        &mut self,
        ctx: SingleActionContext,
        item: SingleActionItem,
        user_installed: bool,
        allow_undo: bool,
        cx: &mut Context<Self>,
    ) {
        let scope_label = scope_name(ctx.scope);
        let fallback =
            item.op == SingleOp::Uninstall && ctx.scope == Scope::Project && user_installed;
        let action = format!("{}「{}」（{scope_label}）", item.op.label(), item.key.name);
        self.run_action(
            action,
            fallback,
            move || execute_with_undo(ctx, item, allow_undo),
            cx,
        );
    }

    fn run_action(
        &mut self,
        action: String,
        fallback: bool,
        execute: impl FnOnce() -> Result<Option<SingleUndo>, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.state.busy {
            return;
        }
        self.state.busy = true;
        cx.notify();
        let current = cx.entity();
        cx.spawn(async move |page, cx| {
            let result = cx.background_spawn(async move { execute() }).await;
            let _ = page.update_in(cx, |page, window, cx| {
                page.state.busy = false;
                page.spawn_rescan(cx);
                let note = single_action_result(result, &action, fallback, current);
                window.push_notification(note, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn batch_candidates(&self, action: RunAction, cx: &App) -> (Vec<SingleActionItem>, usize) {
        let selected = self
            .table
            .read(cx)
            .delegate()
            .rows
            .iter()
            .filter(|row| self.selected_keys.contains(&row_key(row)));
        let mut skipped = 0;
        let items = selected
            .filter_map(|row| {
                let item = batch_item(row, self.batch_scope, action);
                if item.is_none() {
                    skipped += 1;
                }
                item
            })
            .collect();
        (items, skipped)
    }

    fn open_batch_confirm(
        &mut self,
        action: RunAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.busy || self.scanning || self.selected_keys.is_empty() {
            return;
        }
        self.batch_scope = Scope::User;
        let page = cx.entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let current = page.read(cx);
            let scope = current.batch_scope;
            let has_project = current
                .project_root
                .as_ref()
                .is_some_and(|path| !path.as_os_str().is_empty());
            let choice = match scope {
                Scope::User => widgets::ScopeChoice::User,
                Scope::Project => widgets::ScopeChoice::Project,
            };
            let (items, skipped) = current.batch_candidates(action, cx);
            let count = items.len();
            let enabled = count > 0 && (scope == Scope::User || has_project);
            let pick = page.clone();
            let submit = page.clone();
            let enter = page.clone();
            let summary = format!("将执行 {count} 项，跳过 {skipped} 项");
            let project = current
                .project_root
                .as_ref()
                .map(|path| path.display().to_string());
            let body = v_flex()
                .id("batch-confirm-body")
                .test_support()
                .p_4()
                .gap_3()
                .child(widgets::scope_choice_row(
                    cx,
                    choice,
                    has_project,
                    move |which, window, cx| {
                        pick.update(cx, |page, cx| {
                            page.batch_scope = match which {
                                widgets::ScopeChoice::User => Scope::User,
                                widgets::ScopeChoice::Project => Scope::Project,
                            };
                            cx.notify();
                        });
                        window.refresh();
                    },
                ))
                .when_some(project.filter(|_| scope == Scope::Project), |el, path| {
                    el.child(widgets::kv_row(cx, "项目", path))
                })
                .child(
                    div()
                        .id("batch-confirm-summary")
                        .test_support()
                        .test_text(summary.clone())
                        .text_size(px(12.))
                        .child(summary),
                )
                .when(
                    action == RunAction::Uninstall && scope == Scope::User,
                    |el| {
                        el.child(widgets::warning_alert(
                            "batch-uninstall-impact",
                            "将从用户目录卸载，影响未单独安装相应条目的所有项目。",
                        ))
                    },
                );
            dialog
                .w(px(560.))
                .title(format!("批量{}", action.label()))
                .child(body)
                .footer(widgets::dialog_footer_buttons(
                    "batch-confirm-cancel",
                    "batch-confirm-ok",
                    format!("确认{} ({count})", action.label()),
                    |button| {
                        match action {
                            RunAction::Install => button.primary(),
                            RunAction::Uninstall => button.danger(),
                        }
                        .disabled(!enabled)
                    },
                    move |_, window, cx| {
                        submit.update(cx, |page, cx| page.begin_batch(action, window, cx));
                    },
                ))
                .on_ok(move |_, window, cx| {
                    enabled && enter.update(cx, |page, cx| page.begin_batch(action, window, cx))
                })
        });
    }

    fn begin_batch(
        &mut self,
        action: RunAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(&agent) = self.selected_agent_ix().and_then(|ix| AGENTS.get(ix)) else {
            return false;
        };
        let Some(target) = self.single_action_context(agent, self.batch_scope) else {
            return false;
        };
        let (items, _) = self.batch_candidates(action, cx);
        self.execute_batch(
            Batch {
                action,
                target,
                items,
            },
            window,
            cx,
        )
    }

    fn retry_batch(
        &mut self,
        failed: &Arc<BatchFailures>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .failed_batch
            .as_ref()
            .is_some_and(|last| Arc::ptr_eq(last, failed))
        {
            self.execute_batch(failed.batch.clone(), window, cx);
        }
    }

    fn execute_batch(&mut self, batch: Batch, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if batch.items.is_empty() || self.state.busy || self.scanning {
            return false;
        }
        self.state.busy = true;
        self.failed_batch = None;
        window.remove_notification::<BatchFailures>(cx);
        self.apply_filters(cx);
        cx.notify();
        let total = batch.items.len();
        let current = cx.entity();
        cx.spawn(async move |page, cx| {
            let failed = cx.background_spawn(async move { batch.run() }).await;
            let _ = page.update_in(cx, |page, window, cx| {
                page.state.busy = false;
                let target = &failed.batch.target;
                let bad = failed.errors.len();
                let ok = total.saturating_sub(bad);
                let label = failed.batch.action.label();
                let agent = target.agent.definition().identity.display_name;
                let scope = scope_name(target.scope);
                let text = format!("{agent} · {scope}批量{label}，成功 {ok} 项，失败 {bad} 项");
                if page.state.selected_agent.as_deref() == Some(agent) {
                    page.selected_keys = failed.errors.keys().cloned().collect();
                }
                let note = if bad == 0 {
                    Notification::success(text).autohide(true)
                } else {
                    let failures = Arc::new(failed);
                    page.failed_batch = Some(Arc::clone(&failures));
                    batch_failure_note(current, failures, text)
                };
                page.spawn_rescan(cx);
                window.push_notification(note, cx);
                cx.notify();
            });
        })
        .detach();
        true
    }

    fn batch_controls(&self, cx: &Context<Self>) -> impl IntoElement {
        let disabled = self.state.busy || self.scanning;
        let no_selection = self.selected_keys.is_empty();
        h_flex()
            .gap_2()
            .child(
                Button::new("batch-install")
                    .outline()
                    .small()
                    .label("批量安装")
                    .disabled(disabled || no_selection)
                    .on_click(cx.listener(|page, _, window, cx| {
                        page.open_batch_confirm(RunAction::Install, window, cx);
                    })),
            )
            .child(
                Button::new("batch-uninstall")
                    .outline()
                    .small()
                    .label("批量卸载")
                    .disabled(disabled || no_selection)
                    .on_click(cx.listener(|page, _, window, cx| {
                        page.open_batch_confirm(RunAction::Uninstall, window, cx);
                    })),
            )
            .when_some(self.visible_failures(), |bar, failed| {
                let count = failed.errors.len();
                let pending = Arc::clone(failed);
                bar.child(
                    Button::new("batch-retry")
                        .small()
                        .label(format!("重试失败项 ({count})"))
                        .disabled(disabled)
                        .on_click(cx.listener(move |page, _, window, cx| {
                            page.retry_batch(&pending, window, cx);
                        })),
                )
            })
    }

    fn visible_failures(&self) -> Option<&Arc<BatchFailures>> {
        self.failed_batch.as_ref().filter(|failed| {
            self.state.selected_agent.as_deref()
                == Some(failed.batch.target.agent.definition().identity.display_name)
        })
    }

    fn project_row(&self, key: Option<&str>) -> Option<crate::project_list::ProjectRow> {
        key.and_then(|key| self.projects.iter().find(|row| row.key == key).cloned())
    }

    /// 对话框所选项目 key → 项目根；无 key、清单未命中或夹具项目行路径为空
    /// 时不给根——项目级安装 fail-closed，绝不回落 cwd / 其他写径。
    fn install_root(&self, pick: &catalog::InstallTargetPick) -> Option<PathBuf> {
        match pick.scope {
            Scope::User => Some(self.env.as_ref()?.user_root.clone()),
            Scope::Project => self
                .project_row(pick.project_key.as_deref())
                .map(|row| PathBuf::from(row.path))
                .or_else(|| {
                    (self.project_key == pick.project_key)
                        .then(|| self.project_root.clone())
                        .flatten()
                })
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

    fn select_overall_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if let Some(pick) = &mut self.state.target {
            pick.scope = scope;
            cx.notify();
        }
    }

    fn overall_scope(
        &self,
        pick: &catalog::InstallTargetPick,
        page: &WeakEntity<Self>,
    ) -> AnyElement {
        let project = self
            .project_row(pick.project_key.as_deref())
            .map(|row| row.title)
            .or_else(|| self.project_name.clone());
        let available = self.project_root.is_some() || !self.projects.is_empty();
        let label = project.map_or_else(
            || "项目（未选择）".to_owned(),
            |title| format!("项目 {title}"),
        );
        let options = [
            ("scope-choice-user", Scope::User, "用户目录".to_owned()),
            ("scope-choice-project", Scope::Project, label),
        ];
        h_flex()
            .id("scope-choice-row")
            .test_support()
            .items_center()
            .gap_3()
            .children(options.into_iter().map(|(id, scope, label)| {
                let page = page.clone();
                Radio::new(id)
                    .label(label)
                    .checked(pick.scope == scope)
                    .disabled(scope == Scope::Project && !available)
                    .on_click(move |_, window, cx| {
                        let _ = page.update(cx, |page, cx| page.select_overall_scope(scope, cx));
                        window.refresh();
                    })
            }))
            .into_any_element()
    }

    fn overall_agent_row(
        &self,
        ix: usize,
        scope: Scope,
        root: &Path,
        page: WeakEntity<Self>,
        cx: &App,
    ) -> AnyElement {
        let agent = AGENTS[ix];
        let identity = agent.definition().identity;
        let label = self.enabled_custom_count.map_or_else(
            || "条数未知".to_owned(),
            |count| format!("预计 {} 条", overall_item_count(agent, count)),
        );
        let paths = overall_paths(agent, scope, root);
        let tip = paths.clone();
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(
                        Checkbox::new(SharedString::from(format!(
                            "overall-agent-{}",
                            identity.cli_name
                        )))
                        .label(identity.display_name)
                        .checked(self.overall_agents.contains(&ix))
                        .on_click(move |checked, window, cx| {
                            let _ = page.update(cx, |page, cx| {
                                if *checked {
                                    page.overall_agents.insert(ix);
                                } else {
                                    page.overall_agents.remove(&ix);
                                }
                                cx.notify();
                            });
                            window.refresh();
                        }),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(cx.theme().muted_foreground)
                            .child(label),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!(
                        "overall-paths-{}",
                        identity.cli_name
                    )))
                    .test_support()
                    .test_text(paths.clone())
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child(paths)
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx)),
            )
            .into_any_element()
    }

    fn overall_body(
        &self,
        pick: &catalog::InstallTargetPick,
        page: &WeakEntity<Self>,
        cx: &App,
    ) -> AnyElement {
        let root = self.install_root(pick);
        let mut body = v_flex().p_4().gap_3().child(self.overall_scope(pick, page));
        if pick.scope == Scope::Project && !self.projects.is_empty() {
            body = body.child(widgets::project_select(
                &self.project_select,
                "integration-project-select",
            ));
        }
        if self.scanning {
            return body
                .child(
                    h_flex()
                        .gap_2()
                        .child(Spinner::new().small())
                        .child("正在读取托管项…"),
                )
                .into_any_element();
        }
        if self.env.as_ref().is_none_or(|env| env.exe.is_none()) {
            return body
                .child(widgets::warning_alert(
                    "overall-no-exe",
                    "未找到 forge 可执行文件，无法执行操作",
                ))
                .into_any_element();
        }
        let Some(root) = root else {
            return body
                .child(widgets::warning_alert(
                    "integration-no-project-root",
                    "请先选择有工作目录的项目，或改选用户目录",
                ))
                .into_any_element();
        };
        let Some(custom) = self.enabled_custom_count else {
            return body
                .child(widgets::warning_alert(
                    "overall-read-error",
                    "无法读取自定义条目，请检查后重试",
                ))
                .into_any_element();
        };
        let total: usize = self
            .overall_agents
            .iter()
            .map(|&ix| overall_item_count(AGENTS[ix], custom))
            .sum();
        let count = format!("预计影响 {total} 条");
        let blocks = overall_blocks(&self.overall_agents, pick.scope, &root);
        if self.overall_agents.iter().any(|&ix| {
            let dir = AGENTS[ix].definition().install.layout(pick.scope).skill_dir;
            AGENTS.iter().any(|agent| {
                *agent != AGENTS[ix]
                    && agent.definition().install.layout(pick.scope).skill_dir == dir
            })
        }) {
            body = body.child(widgets::warning_alert(
                "overall-shared-skills",
                "部分技能目录由多个 Agent 共用。操作会影响共用目录的所有 Agent，条数按所选 Agent 分别统计。",
            ));
        }
        body.child(
            h_flex()
                .justify_between()
                .items_center()
                .child("选择 Agent")
                .child(
                    div()
                        .id("overall-total")
                        .test_support()
                        .test_text(count.clone())
                        .child(count),
                ),
        )
        .children(
            (0..AGENTS.len())
                .map(|ix| self.overall_agent_row(ix, pick.scope, &root, page.clone(), cx)),
        )
        .child(
            div()
                .id("overall-blocks")
                .test_support()
                .test_text(blocks.clone())
                .text_size(px(12.))
                .text_color(cx.theme().muted_foreground)
                .child(blocks),
        )
        .into_any_element()
    }

    fn open_confirm(&mut self, action: RunAction, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.busy || self.state.pending.is_some() {
            return;
        }
        self.overall_agents = self.selected_agent_ix().into_iter().collect();
        let index = self
            .projects
            .iter()
            .position(|row| Some(&row.key) == self.project_key.as_ref())
            .map(IndexPath::new);
        self.project_select.update(cx, |select, cx| {
            select.set_selected_index(index, window, cx);
        });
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
        window.open_dialog(cx, move |dialog, _, cx: &mut App| {
            let Some(entity) = page.upgrade() else {
                return dialog;
            };
            let current = entity.read(cx);
            let Some(pick) = current.state.target.as_ref() else {
                return dialog;
            };
            let count = current.overall_agents.len();
            let title = format!("{}全部托管项", action.label());
            let ok_id = if action == RunAction::Uninstall {
                "confirm-uninstall"
            } else {
                "confirm-install"
            };
            let enabled = current.can_run_overall(pick);
            let confirm = page.clone();
            let enter = page.clone();
            let cancel = page.clone();
            dialog
                .w(px(660.))
                .title(
                    div()
                        .id("overall-title")
                        .test_support()
                        .test_text(title.clone())
                        .child(title),
                )
                .child(current.overall_body(pick, &page, cx))
                .footer(widgets::dialog_footer_buttons(
                    "dialog-cancel",
                    ok_id,
                    format!("执行{} ({count})", action.label()),
                    move |button| {
                        if action == RunAction::Uninstall {
                            button.danger().disabled(!enabled)
                        } else {
                            button.primary().disabled(!enabled)
                        }
                    },
                    move |_, _, cx| {
                        let _ = confirm.update(cx, |page, cx| page.begin_run(action, cx));
                    },
                ))
                .on_ok(move |_, _, cx| {
                    enabled
                        && enter
                            .update(cx, |page, cx| page.begin_run(action, cx))
                            .unwrap_or(false)
                })
                .on_cancel(move |_, _, cx| {
                    let _ = cancel.update(cx, IntegrationPage::cancel_confirm);
                    true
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
        if self.scanning || self.state.busy || !self.all_rows.contains(row) {
            return;
        }
        let Some(scope) = row.adopt_scope() else {
            return;
        };
        let kind = match row.kind {
            IntegrationKind::Skill => CapabilityKind::Skill,
            IntegrationKind::Expert => CapabilityKind::Expert,
            IntegrationKind::Subagent | IntegrationKind::Hook | IntegrationKind::Mcp => return,
        };
        let scope_root = match scope {
            Scope::User => {
                let Some(env) = &self.env else { return };
                env.user_root.clone()
            }
            Scope::Project => match &self.project_root {
                Some(root) if !root.as_os_str().is_empty() => root.clone(),
                _ => return,
            },
        };
        let source_path = match scope {
            Scope::User => row
                .write_scope_cell(Scope::User)
                .and_then(|cell| cell.path.clone()),
            Scope::Project => row
                .write_scope_cell(Scope::Project)
                .and_then(|cell| cell.path.clone()),
        }
        .unwrap_or_default();
        let existing_custom = self
            .all_rows
            .iter()
            .filter(|entry| entry.origin == IntegrationOrigin::Custom && entry.kind == row.kind)
            .map(|entry| entry.name.clone())
            .collect();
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
        let Some(env) = &self.env else {
            return;
        };
        dialog_entity.update(cx, |state, cx| {
            state.busy = true;
            state.submit_error = None;
            cx.notify();
        });

        let forge_home = env.forge_home.clone();
        let kind_label = match kind {
            CapabilityKind::Skill => "技能",
            CapabilityKind::Expert => "专家",
        };
        let target_for_bg = target_name.clone();
        cx.spawn(async move |page, cx| {
            let result = cx
                .background_spawn(async move {
                    catalog::import::adopt_external(
                        &forge_home,
                        agent,
                        scope,
                        &scope_root,
                        kind,
                        &source_name,
                        &target_for_bg,
                        sync_install,
                    )
                })
                .await;

            let _ = page.update_in(cx, |page, window, cx| match result {
                Ok(outcome) => {
                    page.spawn_rescan(cx);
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

    fn can_run_overall(&self, pick: &catalog::InstallTargetPick) -> bool {
        !self.state.busy
            && !self.scanning
            && !self.overall_agents.is_empty()
            && self.enabled_custom_count.is_some()
            && self.env.as_ref().is_some_and(|env| env.exe.is_some())
            && self.install_root(pick).is_some()
    }

    fn begin_run(&mut self, action: RunAction, cx: &mut Context<Self>) -> bool {
        let Some(pick) = self
            .state
            .target
            .clone()
            .filter(|pick| self.state.pending == Some(action) && self.can_run_overall(pick))
        else {
            return false;
        };
        let (Some(root), Some(env)) = (self.install_root(&pick), self.env.clone()) else {
            return false;
        };
        let agents = std::mem::take(&mut self.overall_agents);
        let scope = pick.scope;
        let target_name = self.install_project_name(&pick);
        self.state = self.state.clone().apply(IntegrationEvent::BeginRun(action));
        cx.notify();
        let studio = self.studio.clone();
        let current_key = self.project_key.clone();
        cx.spawn(async move |page, cx| {
            let outcomes = cx
                .background_spawn(async move {
                    agents
                        .into_iter()
                        .map(|ix| {
                            (
                                ix,
                                env.run_overall(ix, action == RunAction::Uninstall, scope, &root),
                            )
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                for (ix, outcome) in outcomes {
                    Self::push_run_toasts(
                        ix,
                        scope,
                        pick.project_key.clone(),
                        target_name.as_deref(),
                        current_key.as_deref(),
                        studio.clone(),
                        &outcome,
                        window,
                        cx,
                    );
                }
                page.state.busy = false;
                page.spawn_rescan(cx);
                cx.notify();
            });
        })
        .detach();
        true
    }

    /// 写径回流：该 Agent 恰一条 toast（挂窗口不挂页面），失败不影响其余 Agent。
    #[expect(
        clippy::too_many_arguments,
        reason = "toast 取数面逐项传入，收拢成结构只是换个地方堆参数"
    )]
    fn push_run_toasts(
        agent_ix: usize,
        scope: Scope,
        target_key: Option<String>,
        target_name: Option<&str>,
        current_key: Option<&str>,
        studio: Option<WeakEntity<Studio>>,
        outcome: &RunOutcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let failure = outcome.error.as_deref();
        let switchable =
            toast_switchable(scope, target_key.as_deref(), current_key) && studio.is_some();
        let text = outcome.toast_text(agent_ix, scope, target_name, switchable);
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
        let forge_found = self.forge_found();
        let filter_ix = self.status_filter.index();
        let filter_labels = StatusFilter::labels(self.builtin_filter_display().as_deref());
        let filter_refs: Vec<&str> = filter_labels.iter().map(String::as_str).collect();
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
                    .label("整体安装")
                    .disabled(!self.state.install_enabled(forge_found || self.scanning))
                    .on_click(cx.listener(|page, _, window, cx| {
                        page.open_confirm(RunAction::Install, window, cx);
                    })),
            )
            .child(
                Button::new("uninstall-from-agent")
                    .outline()
                    .small()
                    .label("整体卸载")
                    .disabled(!self.state.uninstall_enabled())
                    .on_click(cx.listener(|page, _, window, cx| {
                        page.open_confirm(RunAction::Uninstall, window, cx);
                    })),
            )
            .child(self.batch_controls(cx))
            .child(
                div()
                    .id("integration-filter-bar")
                    .test_support()
                    .child(widgets::segmented(
                        "integration-filter",
                        &filter_refs,
                        filter_ix,
                        cx.listener(|page, ix: &usize, _, cx| {
                            page.select_filter(*ix, cx);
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
    }
}

impl Render for IntegrationPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let filtered_empty = self.table.read(cx).delegate().rows.is_empty();
        let has_active_filter =
            self.status_filter != StatusFilter::All || !self.search_query.trim().is_empty();
        let main_pane = v_flex()
            .flex_1()
            .self_stretch()
            .min_w_0()
            .min_h_0()
            .when_some(self.custom_error.as_deref(), |col, err| {
                col.child(
                    div()
                        .px(px(12.))
                        .pt(px(8.))
                        .child(widgets::warning_alert("integration-scan-warning", err)),
                )
            })
            .child(if self.scanning && self.all_rows.is_empty() {
                div()
                    .id("integration-table-loading")
                    .test_support()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(Spinner::new().small())
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme.muted_foreground)
                            .child("正在扫描各 Agent 落点…"),
                    )
                    .into_any_element()
            } else if filtered_empty {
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
                self.render_table(cx)
            });

        v_flex()
            .size_full()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(widgets::page_header_with_leading(
                cx,
                "集成总览",
                "",
                Some(
                    widgets::agent_picker(
                        cx,
                        &self.agent_picker,
                        "integration-agent-picker",
                        widgets::AgentPickerVariant::Full,
                    )
                    .into_any_element(),
                ),
                div().into_any_element(),
            ))
            .children(self.cli_missing_banner(cx))
            .child(self.render_toolbar(cx))
            .child(main_pane)
    }
}

impl IntegrationPage {
    fn forge_found(&self) -> bool {
        self.env.as_ref().is_some_and(|env| env.exe.is_some())
    }

    fn cli_missing_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.forge_found() || self.scanning {
            return None;
        }
        let theme = cx.theme();
        let on_go_settings = cx.listener(|_, _, _, cx| {
            cx.emit(NavEvent {
                target: NavTarget::Settings,
                selection: None,
            });
        });
        Some(
            h_flex()
                .id("integration-no-forge-cli")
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
                        .id("integration-no-forge-cli-text")
                        .test_support()
                        .text_size(px(12.))
                        .text_color(theme.muted_foreground)
                        .test_text(CLI_MISSING_BANNER)
                        .child(CLI_MISSING_BANNER),
                )
                .child(
                    Button::new("integration-go-settings")
                        .small()
                        .label("去设置")
                        .on_click(on_go_settings),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::*;
    use crate::catalog::{
        IntegrationOrigin, IntegrationPlacement, PlacementScope, two_scope_placements,
    };

    #[expect(
        clippy::too_many_arguments,
        reason = "夹具逐项注入根、环境与命令参数，保持调用处直白"
    )]
    fn perform(
        agent_ix: usize,
        uninstall: bool,
        scope: Scope,
        forge_home: &Path,
        project_root: &Path,
        env: &InstallEnv,
        exe: &Path,
        claude_command: Option<&str>,
    ) -> (Result<(), InstallError>, Vec<(bool, String)>) {
        let mut request = InstallRequest::system(
            scope,
            forge_home,
            &env.home_root,
            project_root,
            exe,
            claude_command,
            chrono::Utc::now(),
            &forge_mcp::TOOL_NAMES,
        );
        request.uninstall = uninstall;
        perform_request(agent_ix, &request, None)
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
    fn batch_eligibility_tracks_both_scope_cells_and_skips_foreign_or_external_rows() {
        let mut row = IntegrationRow {
            kind: IntegrationKind::Skill,
            origin: IntegrationOrigin::Custom,
            name: "demo".into(),
            summary: String::new(),
            description: String::new(),
            source_label: (IntegrationOrigin::Custom).label().to_owned(),
            source_detail: (IntegrationOrigin::Custom).label().to_owned(),
            placements: two_scope_placements(ScopeCell::absent(), ScopeCell::no_project()),
            detail: catalog::IntegrationRowDetail::Description,
            hook_entry: None,
        };
        for state in [
            CellState::Disabled,
            CellState::Unsupported,
            CellState::Registry,
            CellState::Status(EntryStatus::Foreign),
            CellState::Status(EntryStatus::Unknown),
        ] {
            row.write_scope_cell_mut(Scope::User).unwrap().state = state;
            assert!(!is_row_batch_selectable(&row));
        }
        row.write_scope_cell_mut(Scope::User).unwrap().state =
            CellState::Status(EntryStatus::Foreign);
        for (status, action, op) in [
            (EntryStatus::Missing, RunAction::Install, SingleOp::Install),
            (EntryStatus::Stale, RunAction::Install, SingleOp::Update),
            (
                EntryStatus::Installed,
                RunAction::Uninstall,
                SingleOp::Uninstall,
            ),
            (
                EntryStatus::PendingUninstall,
                RunAction::Uninstall,
                SingleOp::Uninstall,
            ),
        ] {
            row.write_scope_cell_mut(Scope::Project).unwrap().state = CellState::Status(status);
            assert!(is_row_batch_selectable(&row));
            assert!(batch_item(&row, Scope::User, action).is_none());
            assert_eq!(
                batch_item(&row, Scope::Project, action)
                    .expect("eligible")
                    .op,
                op
            );
            assert!(
                batch_item(
                    &row,
                    Scope::Project,
                    RunAction::of(action == RunAction::Install)
                )
                .is_none()
            );
        }
        row.origin = IntegrationOrigin::External;
        row.write_scope_cell_mut(Scope::User).unwrap().state = CellState::External;
        for kind in [
            IntegrationKind::Skill,
            IntegrationKind::Expert,
            IntegrationKind::Hook,
            IntegrationKind::Mcp,
        ] {
            row.kind = kind;
            assert!(!is_row_batch_selectable(&row));
            assert_eq!(
                inline_op_for_cell(&row, row.write_scope_cell(Scope::User).unwrap()).is_some(),
                matches!(kind, IntegrationKind::Skill | IntegrationKind::Expert)
            );
        }
    }

    fn app_builtin_row(kind: IntegrationKind, state: CellState) -> IntegrationRow {
        IntegrationRow {
            kind,
            origin: IntegrationOrigin::AppBuiltin,
            name: "builtin-demo".into(),
            summary: String::new(),
            description: String::new(),
            source_label: IntegrationOrigin::AppBuiltin.source_label("Codex"),
            source_detail: "编译内置".to_owned(),
            detail: catalog::IntegrationRowDetail::Description,
            hook_entry: None,
            placements: vec![IntegrationPlacement {
                scope: PlacementScope::Builtin,
                cell: ScopeCell {
                    state,
                    path: None,
                    rel_path: None,
                },
            }],
        }
    }

    #[test]
    fn app_builtin_rows_offer_neither_batch_nor_write_actions() {
        for kind in [
            IntegrationKind::Skill,
            IntegrationKind::Subagent,
            IntegrationKind::Expert,
            IntegrationKind::Hook,
            IntegrationKind::Mcp,
        ] {
            for state in [
                CellState::Status(EntryStatus::Missing),
                CellState::Status(EntryStatus::Installed),
                CellState::Status(EntryStatus::Stale),
                CellState::Status(EntryStatus::PendingUninstall),
                CellState::AppBuiltin,
            ] {
                let row = app_builtin_row(kind, state);
                let cell = row.cell(PlacementScope::Builtin).expect("builtin cell");
                assert!(!is_row_batch_selectable(&row));
                assert!(inline_op_for_cell(&row, cell).is_none());
            }
        }
    }
    #[test]
    fn file_backed_builtin_skill_emits_readonly_navigation() {
        let mut row = app_builtin_row(IntegrationKind::Skill, CellState::AppBuiltin);
        row.source_detail = "系统".to_owned();
        row.description = "Full description".to_owned();
        row.placements[0].cell.path = Some(PathBuf::from("SKILL.md"));
        let Some((NavEvent { target, selection }, label)) = nav_event_of(&row, Some(Agent::Codex))
        else {
            panic!("file-backed builtin skill should offer a shortcut");
        };
        let NavTarget::BuiltinSkill(seed) = target else {
            panic!("readonly target type mismatch: {target:?}");
        };
        assert_eq!(seed.app, Agent::Codex);
        assert_eq!(seed.source_detail, "系统");
        assert_eq!(seed.entry_name, "builtin-demo");
        assert_eq!(seed.path, PathBuf::from("SKILL.md"));
        assert_eq!(seed.readonly_title(), "只读 · Codex内置");
        assert_eq!(selection, None);
        assert_eq!(label, "查看 ↗");
    }

    #[test]
    fn builtin_shortcuts_exclude_fileless_and_non_skill_rows() {
        let mut skill = app_builtin_row(IntegrationKind::Skill, CellState::AppBuiltin);
        skill.source_detail = "编译内置".to_owned();
        assert!(nav_event_of(&skill, Some(Agent::Codex)).is_none());
        let mut subagent = app_builtin_row(IntegrationKind::Subagent, CellState::AppBuiltin);
        subagent.source_detail = "插件 · demo".to_owned();
        subagent.placements[0].cell.path = Some(PathBuf::from("agent.md"));
        assert!(nav_event_of(&subagent, Some(Agent::Codex)).is_none());
    }

    #[test]
    fn table_column_widths_scale_and_clamp() {
        let (entry_w, storage_w) = table_column_widths(px(1084.));
        assert!(entry_w >= px(ENTRY_MIN_WIDTH));
        assert!(storage_w >= px(STORAGE_MIN_WIDTH));
        let (_, narrow_storage) = table_column_widths(px(300.));
        assert_eq!(narrow_storage, px(STORAGE_MIN_WIDTH));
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
    fn overall_blocks_follow_the_selected_layout_and_scope() {
        let root = tempdir().expect("target");
        for (ix, agent) in AGENTS.iter().enumerate() {
            for scope in [Scope::User, Scope::Project] {
                let layout = agent.definition().install.layout(scope);
                let blocks = overall_blocks(&BTreeSet::from([ix]), scope, root.path());
                match layout.agents_md {
                    Some(file) => assert_eq!(
                        blocks,
                        format!("指令托管块 · {}", file.resolve(root.path()).display())
                    ),
                    None => assert_eq!(blocks, "此选择不涉及指令托管块"),
                }
                let paths = overall_paths(*agent, scope, root.path());
                for dir in [layout.skill_dir, layout.agents_dir] {
                    assert!(
                        paths.contains(
                            &dir.resolve(root.path())
                                .parent()
                                .expect("parent")
                                .display()
                                .to_string()
                        )
                    );
                }
            }
        }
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
    fn overall_conflict_toast_reports_the_directory_containing_the_previous_skill() {
        let home = tempdir().expect("forge");
        let user = tempdir().expect("user");
        let project = tempdir().expect("project");
        let env = IntegrationPageEnv {
            forge_home: home.path().to_owned(),
            user_root: user.path().to_owned(),
            runner: Arc::new(RefuseRunner),
            exe: Some(home.path().join("forge")),
            claude_command: None,
        };
        let agent_ix = agent_ix_of(Agent::Codex.definition().identity.display_name).expect("Codex");
        let name = "backup-skill";
        capabilities::create_skill(home.path(), name).expect("skill");
        for (scope, root) in [(Scope::User, user.path()), (Scope::Project, project.path())] {
            let first = env.run_overall(agent_ix, false, scope, root);
            assert_eq!(first.error, None);
            let rel = Path::new(name).join("SKILL.md");
            let file = Agent::Codex
                .definition()
                .install
                .layout(scope)
                .skill_dir
                .resolve(root)
                .join(&rel);
            fs::write(file, b"edited").expect("edit");
            let run = env.run_overall(agent_ix, false, scope, root);
            assert_eq!(run.error, None);
            let dir = run
                .lines
                .iter()
                .find_map(|(_, line)| line.strip_prefix(catalog::EMIT_BACKUP_PREFIX))
                .expect("backup");
            let base = match scope {
                Scope::User => root.join("backup"),
                Scope::Project => root.join(".forge").join("backup"),
            };
            assert!(Path::new(dir).starts_with(base));
            assert_eq!(
                fs::read(Path::new(dir).join("skills").join(&rel)).expect("backup copy"),
                b"edited"
            );
            let text = run.toast_text(agent_ix, scope, Some("演示项目"), false);
            assert!(text.contains(&format!("已备份到 {dir}")), "{text}");
        }
    }

    #[test]
    fn perform_installs_assets_in_process_and_reports_lines() {
        let agent_ix = json_agent_ix();
        let home = tempdir().expect("临时 HOME");
        let project = tempdir().expect("临时项目");
        let env = InstallEnv {
            home_root: home.path().to_path_buf(),
            path_entries: Vec::new(),
        };
        let exe = home.path().join("forge.exe");
        let (result, lines) = perform(
            agent_ix,
            false,
            Scope::User,
            home.path(),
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
            path_entries: Vec::new(),
        };
        let exe = home.path().join("forge.exe");
        let (result, _) = perform(
            agent_ix,
            false,
            Scope::Project,
            home.path(),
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
            home.path(),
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
            path_entries: Vec::new(),
        };
        let exe = home.path().join("forge.exe");
        let (installed, _) = perform(
            agent_ix,
            false,
            Scope::User,
            home.path(),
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
            home.path(),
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
            path_entries: Vec::new(),
        };
        let exe = home.path().join("forge.exe");
        let (result, lines) = perform(
            agent_ix,
            false,
            Scope::User,
            home.path(),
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
    fn nav_event_routes_managed_entries_only() {
        let skill = IntegrationRow {
            kind: IntegrationKind::Skill,
            origin: IntegrationOrigin::Builtin,
            name: "to-spec".into(),
            summary: String::new(),
            description: String::new(),
            source_label: (IntegrationOrigin::Builtin).label().to_owned(),
            source_detail: (IntegrationOrigin::Builtin).label().to_owned(),
            placements: two_scope_placements(ScopeCell::absent(), ScopeCell::no_project()),
            detail: catalog::IntegrationRowDetail::Description,
            hook_entry: None,
        };
        let expert = IntegrationRow {
            kind: IntegrationKind::Expert,
            origin: IntegrationOrigin::Custom,
            name: "grilling".into(),
            summary: String::new(),
            description: String::new(),
            source_label: (IntegrationOrigin::Custom).label().to_owned(),
            source_detail: (IntegrationOrigin::Custom).label().to_owned(),
            placements: two_scope_placements(ScopeCell::absent(), ScopeCell::no_project()),
            detail: catalog::IntegrationRowDetail::Description,
            hook_entry: None,
        };
        let hook = IntegrationRow {
            kind: IntegrationKind::Hook,
            origin: IntegrationOrigin::Builtin,
            name: "PreToolUse · Bash".into(),
            summary: "forge hook pre-tool".into(),
            description: String::new(),
            source_label: (IntegrationOrigin::Builtin).label().to_owned(),
            source_detail: (IntegrationOrigin::Builtin).label().to_owned(),
            placements: two_scope_placements(ScopeCell::absent(), ScopeCell::no_project()),
            detail: catalog::IntegrationRowDetail::Description,
            hook_entry: Some(HookEntry::PreToolUse),
        };
        let mcp = IntegrationRow {
            kind: IntegrationKind::Mcp,
            origin: IntegrationOrigin::Builtin,
            name: "forge".into(),
            summary: "forge mcp".into(),
            description: String::new(),
            source_label: (IntegrationOrigin::Builtin).label().to_owned(),
            source_detail: (IntegrationOrigin::Builtin).label().to_owned(),
            placements: two_scope_placements(ScopeCell::absent(), ScopeCell::no_project()),
            detail: catalog::IntegrationRowDetail::Description,
            hook_entry: None,
        };
        let ext_hook = IntegrationRow {
            kind: IntegrationKind::Hook,
            origin: IntegrationOrigin::External,
            name: "Stop".into(),
            summary: "echo hi".into(),
            description: String::new(),
            source_label: (IntegrationOrigin::External).label().to_owned(),
            source_detail: (IntegrationOrigin::External).label().to_owned(),
            placements: two_scope_placements(ScopeCell::absent(), ScopeCell::no_project()),
            detail: catalog::IntegrationRowDetail::Description,
            hook_entry: None,
        };
        let ext_mcp = IntegrationRow {
            kind: IntegrationKind::Mcp,
            origin: IntegrationOrigin::External,
            name: "github".into(),
            summary: "npx".into(),
            description: String::new(),
            source_label: (IntegrationOrigin::External).label().to_owned(),
            source_detail: (IntegrationOrigin::External).label().to_owned(),
            placements: two_scope_placements(ScopeCell::absent(), ScopeCell::no_project()),
            detail: catalog::IntegrationRowDetail::Description,
            hook_entry: None,
        };
        assert_eq!(
            nav_event_of(&skill, None),
            Some((
                NavEvent {
                    target: NavTarget::Selection(SelectionKind::Skill),
                    selection: Some("to-spec".into()),
                },
                "正本 ↗",
            ))
        );
        assert_eq!(
            nav_event_of(&expert, None),
            Some((
                NavEvent {
                    target: NavTarget::Selection(SelectionKind::Expert),
                    selection: Some("grilling".into()),
                },
                "正本 ↗",
            ))
        );
        assert_eq!(nav_event_of(&hook, None), None);
        assert_eq!(nav_event_of(&mcp, None), None);
        assert_eq!(nav_event_of(&ext_hook, None), None);
        assert_eq!(nav_event_of(&ext_mcp, None), None);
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

    struct RefuseRunner;

    impl CommandRunner for RefuseRunner {
        fn run(
            &self,
            _: &str,
            _: &[&str],
            _: Option<&Path>,
        ) -> Result<forge_infra::ports::RunOutput, forge_infra::ports::RunError> {
            panic!("扫描与切换不应启动外部命令")
        }
    }

    fn open_test_integration_window(
        cx: &mut gpui_kit::TestAppContext,
        project_root: Option<&Path>,
        home: &Path,
        user_root: &Path,
        display_name: &str,
    ) -> (
        gpui_kit::WindowHandle<gpui_kit::component::Root>,
        Entity<IntegrationPage>,
    ) {
        let seed = PageSeed {
            selected_agent: Some(display_name.to_owned()),
            project_root: project_root.map(Path::to_owned),
            ..PageSeed::default()
        };
        let env = IntegrationPageEnv {
            forge_home: home.to_owned(),
            user_root: user_root.to_owned(),
            exe: Some(home.join("forge")),
            claude_command: None,
            runner: Arc::new(RefuseRunner),
        };
        let mut page_holder = None;
        let window = cx.add_window(|window, cx| {
            let page = build_with_env(window, cx, &seed, None, env);
            page_holder = Some(page.clone());
            gpui_kit::component::Root::new(page, window, cx)
        });
        cx.run_until_parked();
        (window, page_holder.expect("page entity"))
    }

    #[test]
    fn disabled_custom_rows_and_unsupported_hooks_have_no_actions() {
        let home = tempdir().expect("home");
        let user = tempdir().expect("user");
        let project = tempdir().expect("project");
        capabilities::create_skill(home.path(), "disabled-skill").expect("skill");
        capabilities::set_enabled(home.path(), CapabilityKind::Skill, "disabled-skill", false)
            .expect("disabled");
        let ix = agent_ix_of(Agent::Antigravity.definition().identity.display_name).expect("agent");
        let snapshot = catalog::scan_integration_rows(
            ix,
            home.path(),
            user.path(),
            Some(project.path()),
            None,
        );
        let disabled = snapshot
            .rows
            .iter()
            .find(|row| row.name == "disabled-skill")
            .expect("disabled skill");
        assert_eq!(disabled.origin, IntegrationOrigin::Custom);
        let unsupported = snapshot
            .rows
            .iter()
            .find(|row| row.hook_entry == Some(HookEntry::WorkerStop))
            .expect("unsupported hook");
        for (row, state) in [
            (disabled, CellState::Disabled),
            (unsupported, CellState::Unsupported),
        ] {
            assert_eq!(row.write_scope_cell(Scope::User).unwrap().state, state);
            assert_eq!(row.write_scope_cell(Scope::Project).unwrap().state, state);
            assert_eq!(
                inline_op_for_cell(row, row.write_scope_cell(Scope::User).unwrap()),
                None
            );
            assert_eq!(
                inline_op_for_cell(row, row.write_scope_cell(Scope::Project).unwrap()),
                None
            );
            assert!(!is_row_batch_selectable(row));
        }
    }

    #[test]
    fn paths_preserve_both_ends_and_distinguish_unicode_targets() {
        assert_eq!(middle_ellipsis("短路径", px(90.)), "短路径");
        let short = middle_ellipsis("目录/重复重复重复重复重复/脚本甲.toml", px(140.));
        assert!(short.starts_with("目录"));
        assert!(short.contains('…'));
        assert!(short.ends_with("脚本甲.toml"));
    }

    fn assert_managed_config_rows(
        page: &IntegrationPage,
        home: &Path,
        user: &Path,
        project: &Path,
    ) -> IntegrationRow {
        let hook = page
            .all_rows
            .iter()
            .find(|r| r.hook_entry == Some(HookEntry::PreToolUse))
            .expect("managed hook");
        let view =
            forge_agents::hook_view(Agent::Codex, &user.join("hooks.json"), &home.join("forge"));
        let event = view
            .entries
            .iter()
            .find(|entry| entry.entry == HookEntry::PreToolUse)
            .expect("event");
        assert_eq!(
            hook.name,
            event.matcher.map_or_else(
                || event.event_name.to_owned(),
                |m| format!("{} · {m}", event.event_name)
            )
        );
        assert_eq!(hook.summary, event.command);
        assert!(
            hook.write_scope_cell(Scope::Project)
                .unwrap()
                .path
                .as_ref()
                .expect("project file")
                .starts_with(project)
        );
        let old = hook.clone();
        let mcp = page
            .all_rows
            .iter()
            .find(|r| r.name == "forge")
            .expect("forge");
        assert!(mcp.summary.ends_with(" mcp"));
        assert!(mcp.summary.contains(&home.display().to_string()));

        old
    }

    #[gpui_kit::test]
    fn builtin_update_offers_undo_that_restores_the_previous_files(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        use std::time::Duration;
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let home = tempdir().expect("home");
        let user = tempdir().expect("user");
        let (name, _) = SKILLS[0];
        let dir = Agent::Codex
            .definition()
            .install
            .layout(Scope::User)
            .skill_dir
            .resolve(user.path())
            .join(name);
        let old = "---\nname: previous\n---\nprevious body\n";
        fs::create_dir_all(&dir).expect("旧技能目录");
        fs::write(dir.join("SKILL.md"), old).expect("旧技能");
        let (window, page) = open_test_integration_window(
            cx,
            None,
            home.path(),
            user.path(),
            Agent::Codex.definition().identity.display_name,
        );
        // 直接把首行标成待更新，隔离扫描时序，只驱动更新与撤销路径。
        let mark_stale = |cx: &mut App| {
            page.update(cx, |page, cx| {
                assert_eq!(page.all_rows[0].name, name);
                page.all_rows[0]
                    .write_scope_cell_mut(Scope::User)
                    .unwrap()
                    .state = CellState::Status(EntryStatus::Stale);
                page.table.update(cx, |table, cx| {
                    table.delegate_mut().rows[0]
                        .write_scope_cell_mut(Scope::User)
                        .unwrap()
                        .state = CellState::Status(EntryStatus::Stale);
                    table.refresh(cx);
                });
                cx.notify();
            });
        };

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            mark_stale(cx);
            window.render_frame(cx);
            window.click("integration-row-0-user-cell-act", cx);
        })
        .expect("window");
        cx.background_executor
            .advance_clock(Duration::from_millis(500));
        cx.run_until_parked();
        let updated = fs::read_to_string(dir.join("SKILL.md")).expect("新技能");
        assert_ne!(updated, old);

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("integration-undo-btn").visible());
            window.click("integration-undo-btn", cx);
        })
        .expect("window");
        cx.run_until_parked();
        assert_eq!(
            fs::read_to_string(dir.join("SKILL.md")).expect("旧技能"),
            old
        );

        cx.update_window(window.into(), |_, window, cx| {
            mark_stale(cx);
            window.render_frame(cx);
            window.click("integration-row-0-user-cell-act", cx);
        })
        .expect("window");
        cx.background_executor.advance_clock(Duration::from_secs(6));
        cx.background_executor
            .advance_clock(Duration::from_millis(250));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("integration-undo-btn").is_none());
        })
        .expect("window");
        assert_eq!(
            fs::read_to_string(dir.join("SKILL.md")).expect("更新后未回滚"),
            updated
        );
    }

    #[gpui_kit::test]
    fn select_all_clears_on_filter_or_agent_change_and_empty_filter_can_be_reset(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let home = tempdir().expect("forge");
        let user = tempdir().expect("user");
        seed_codex_user_externals(user.path());
        let (window, page) =
            open_test_integration_window(cx, None, home.path(), user.path(), "Codex");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("integration-select-all", cx);
            page.update(cx, |page, cx| {
                let expected: BTreeSet<_> = page
                    .all_rows
                    .iter()
                    .filter(|row| {
                        row.origin == IntegrationOrigin::Builtin
                            && row.write_scope_cell(Scope::User).unwrap().state
                                == CellState::Status(EntryStatus::Missing)
                    })
                    .map(row_key)
                    .collect();
                assert_eq!(page.selected_keys, expected);
                assert!(
                    page.selected_keys
                        .iter()
                        .all(|k| k.origin != IntegrationOrigin::External)
                );
                page.select_filter(1, cx);
                assert!(page.selected_keys.is_empty());
            });
            window.render_frame(cx);
            assert!(window.find("integration-table-empty").visible());
            window.click("integration-clear-filter", cx);
            assert!(window.find("integration-row-0-entry").visible());
            window.click("integration-row-0-check", cx);
            page.update(cx, |page, cx| {
                assert_eq!(page.selected_keys.len(), 1);
                page.select_agent("Claude Code".into(), cx);
                assert!(page.selected_keys.is_empty());
            });
        })
        .expect("window");
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn switching_agents_hides_stale_cells_and_keeps_the_newest_scan(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let home = tempdir().expect("home");
        let user = tempdir().expect("user");
        let project = tempdir().expect("project");
        seed_codex_user_externals(user.path());
        let (window, page) = open_test_integration_window(
            cx,
            Some(project.path()),
            home.path(),
            user.path(),
            Agent::Codex.definition().identity.display_name,
        );
        cx.update_window(window.into(), |_, window, cx| {
            page.update(cx, |page, cx| {
                assert!(!page.scanning);
                assert_eq!(page.table.read(cx).delegate().columns_count(cx), 4);
                let old =
                    assert_managed_config_rows(page, home.path(), user.path(), project.path());
                page.select_agent(
                    Agent::Antigravity
                        .definition()
                        .identity
                        .display_name
                        .to_owned(),
                    cx,
                );
                assert!(page.scanning && page.all_rows.is_empty());
                assert_eq!(page.table.read(cx).delegate().rows.len(), 0);
                page.trigger_cell_action(&old, Scope::User, SingleOp::Install, window, cx);
                assert!(!page.state.busy);
                page.select_agent(
                    Agent::ClaudeCode
                        .definition()
                        .identity
                        .display_name
                        .to_owned(),
                    cx,
                );
            });
        })
        .expect("switch");
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let page = page.read(cx);
            assert!(!page.scanning);
            assert!(!page.all_rows.iter().any(|r| r.name == "ext_srv"));
            let registry = page
                .all_rows
                .iter()
                .find(|r| r.name == "forge")
                .expect("registry");
            assert_eq!(
                registry.write_scope_cell(Scope::User).unwrap().state,
                CellState::Registry
            );
            assert!(
                registry
                    .write_scope_cell(Scope::User)
                    .unwrap()
                    .rel_path
                    .is_none()
            );
            assert!(!registry.is_installed());
            assert!(
                registry
                    .write_scope_cell(Scope::Project)
                    .unwrap()
                    .path
                    .as_ref()
                    .expect("project MCP")
                    .starts_with(project.path())
            );
        })
        .expect("last scan wins");
    }

    #[gpui_kit::test]
    #[expect(
        clippy::too_many_lines,
        reason = "GPUI 窗口集成测试串联建树、筛选与行内动作断言"
    )]
    fn ui_renders_storage_cells_dimmed_no_project_filters_and_external_rows(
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
        let codex_def = codex.definition();
        seed_codex_user_externals(user_root.path());

        let (window, page_entity) = open_test_integration_window(
            cx,
            None,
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
            assert_eq!(
                page_entity
                    .read(cx)
                    .table
                    .read(cx)
                    .delegate()
                    .columns_count(cx),
                4,
                "表为勾选/条目/存储路径/快捷四列"
            );
            let texts = gpui_kit::base::test_support::texts(window);
            let observed = |key: &str| {
                texts
                    .iter()
                    .find(|t| t.path().last() == Some(&ElementId::Name(key.to_owned().into())))
                    .map(|t| t.text().to_owned())
            };
            assert_eq!(observed("integration-th-entry").as_deref(), Some("条目"));
            assert_eq!(
                observed("integration-th-storage").as_deref(),
                Some("存储路径")
            );
            assert_eq!(observed("integration-th-action").as_deref(), Some("快捷"));
            assert_eq!(
                observed("integration-row-0-user-cell").as_deref(),
                Some("用户级|~/.codex|未安装|安装"),
                "托管行用户级落点行含落点名、根提示、状态与动作"
            );
            assert_eq!(
                observed("integration-row-0-project-cell").as_deref(),
                Some("项目级|选项目后可用"),
                "未选项目时项目级落点行提示选项目后可用"
            );

            page_entity.update(cx, |page, cx| {
                page.search_query = "外部".to_owned();
                page.apply_filters(cx);
                cx.notify();
            });
            window.render_frame(cx);

            let texts = gpui_kit::base::test_support::texts(window);
            let ext_hook_data = page_entity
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
            let ext_mcp_data = page_entity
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
            let delegate = page_entity.read(cx).table.read(cx).delegate();
            let ext_hook_row = delegate.table_index_for_data(ext_hook_data);
            let ext_mcp_row = delegate.table_index_for_data(ext_mcp_data);

            let hook_text = texts
                .iter()
                .find(|t| {
                    t.path().last()
                        == Some(&ElementId::Name(
                            format!("integration-row-{ext_hook_row}-entry").into(),
                        ))
                })
                .map_or_default(|t| t.text().to_owned());
            assert_eq!(hook_text, "Stop|Hook · 外部 · echo ext-hook");

            let mcp_text = texts
                .iter()
                .find(|t| {
                    t.path().last()
                        == Some(&ElementId::Name(
                            format!("integration-row-{ext_mcp_row}-entry").into(),
                        ))
                })
                .map_or_default(|t| t.text().to_owned());
            assert_eq!(mcp_text, "ext_srv|MCP · 外部 · npx");
            let path_id =
                ElementId::Name(format!("integration-row-{ext_mcp_row}-user-cell-path").into());
            window.click(path_id, cx);
            let copied = cx
                .read_from_clipboard()
                .and_then(|item| item.text())
                .expect("copied path");
            assert_eq!(Path::new(&copied), Path::new(".codex").join("config.toml"));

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

    fn seed_codex_builtin_probe(user_root: &Path) {
        let long_name = "very-long-system-skill-name-for-middle-ellipsis-checking";
        let system_skill = user_root
            .join(".codex")
            .join("skills")
            .join(".system")
            .join(long_name);
        fs::create_dir_all(&system_skill).expect("system skill dir");
        fs::write(
            system_skill.join("SKILL.md"),
            "---
description: First sentence. Second sentence.\n---\n",
        )
        .expect("system skill");

        let invalid_version = user_root
            .join(".codex")
            .join("plugins")
            .join("cache")
            .join("market")
            .join("fixture")
            .join("not-semver");
        fs::create_dir_all(&invalid_version).expect("invalid plugin version");

        let plugin_version = invalid_version
            .parent()
            .expect("plugin root")
            .join("1.2.3")
            .join(".codex-plugin");
        fs::create_dir_all(&plugin_version).expect("plugin manifest dir");
        fs::write(plugin_version.join("plugin.json"), r#"{"skills":"skills"}"#).expect("manifest");
        let plugin_skill = plugin_version
            .parent()
            .expect("version root")
            .join("skills")
            .join("plugin-skill");
        fs::create_dir_all(&plugin_skill).expect("plugin skill dir");
        fs::write(
            plugin_skill.join("SKILL.md"),
            "---\ndescription: Plugin first. Plugin second.\n---\n",
        )
        .expect("plugin skill");
    }

    #[gpui_kit::test]
    #[expect(
        clippy::too_many_lines,
        reason = "GPUI 集成测试串联内置组头、路径占位、省略、警告与动作缺失"
    )]
    fn ui_renders_builtin_group_paths_warnings_and_nonwrite_rows(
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
        seed_codex_builtin_probe(user_root.path());
        let (window, page_entity) = open_test_integration_window(
            cx,
            None,
            home.path(),
            user_root.path(),
            Agent::Codex.definition().identity.display_name,
        );

        cx.update_window(window.into(), |_, window, cx| {
            page_entity.update(cx, |page, cx| {
                page.status_filter = StatusFilter::AppBuiltin;
                page.apply_filters(cx);
                cx.notify();
            });
            window.render_frame(cx);
            let texts = gpui_kit::base::test_support::texts(window);
            let observed = |key: &str| {
                texts
                    .iter()
                    .find(|t| t.path().last() == Some(&ElementId::Name(key.to_owned().into())))
                    .map(|t| t.text().to_owned())
            };
            assert_eq!(
                observed("integration-builtin-group-header").as_deref(),
                Some("Codex内置 · 取证 0.180.0 · 2026-12-29")
            );
            let warning = observed("integration-builtin-warning")
                .expect("builtin warning row should be present");
            assert!(warning.contains("插件 · fixture"));

            let delegate = page_entity.read(cx).table.read(cx).delegate();
            let long_data_ix = delegate
                .rows
                .iter()
                .position(|row| {
                    row.origin == IntegrationOrigin::AppBuiltin && row.source_detail == "系统"
                })
                .expect("long system builtin row");
            let compiled_data_ix = delegate
                .rows
                .iter()
                .position(|row| {
                    row.origin == IntegrationOrigin::AppBuiltin && row.name == "default"
                })
                .expect("compiled builtin subagent");
            let plugin_data_ix = delegate
                .rows
                .iter()
                .position(|row| {
                    row.origin == IntegrationOrigin::AppBuiltin && row.name == "plugin-skill"
                })
                .expect("plugin builtin row");
            let long_ix = delegate.table_index_for_data(long_data_ix);
            let compiled_ix = delegate.table_index_for_data(compiled_data_ix);
            let plugin_ix = delegate.table_index_for_data(plugin_data_ix);
            let long_row = &delegate.rows[long_data_ix];
            let rel_path = long_row
                .cell(PlacementScope::Builtin)
                .and_then(|cell| cell.rel_path.clone())
                .expect("system builtin rel path");
            let path_width = (delegate.storage_width - px(CELL_PATH_RESERVE)).max(px(120.));
            assert_eq!(
                observed(&format!("integration-row-{long_ix}-entry")).as_deref(),
                Some("very-long-system-skill-name-for-middle-ellipsis-checking|技能 · 系统"),
                "内置行次行显示类型与来源细分"
            );
            assert_eq!(
                observed(&format!("integration-row-{long_ix}-summary")).as_deref(),
                Some("First sentence"),
                "内置行行内简介显示首句"
            );
            assert_eq!(
                observed(&format!("integration-row-{long_ix}-builtin-cell")).as_deref(),
                Some(
                    [
                        "Codex内置",
                        "随应用",
                        middle_ellipsis(&rel_path, path_width).as_str(),
                    ]
                    .join("|")
                )
                .as_deref(),
                "系统内置行带应用标签、随应用胶囊与中段省略路径"
            );
            assert_eq!(
                observed(&format!("integration-row-{compiled_ix}-entry")).as_deref(),
                Some("default|子代理 · 编译内置")
            );
            assert_eq!(
                observed(&format!("integration-row-{compiled_ix}-builtin-cell")).as_deref(),
                Some("Codex内置|随应用|编译内置"),
                "编译内置项路径位显示编译内置"
            );
            assert!(
                window
                    .try_find(ElementId::Name(format!("goto-{compiled_ix}").into()))
                    .is_none()
                    && window
                        .try_find(ElementId::Name(format!("adopt-{compiled_ix}").into()))
                        .is_none()
                    && window
                        .try_find(ElementId::Name(
                            format!("integration-row-{compiled_ix}-builtin-cell-act").into()
                        ))
                        .is_none(),
                "编译内置行无快捷、纳管与落点动作"
            );
            for row_ix in [long_ix, compiled_ix, plugin_ix] {
                assert!(
                    window
                        .try_find(ElementId::Name(
                            format!("integration-row-{row_ix}-builtin-cell-act").into()
                        ))
                        .is_none(),
                    "内置落点格无安装、更新、卸载按钮"
                );
                assert!(
                    window
                        .try_find(ElementId::Name(format!("adopt-{row_ix}").into()))
                        .is_none(),
                    "内置行无纳管"
                );
            }
            let version = page_entity
                .read(cx)
                .builtin_panel
                .as_ref()
                .and_then(|panel| {
                    panel
                        .plugin_versions
                        .get(&RowKey {
                            kind: IntegrationKind::Skill,
                            origin: IntegrationOrigin::AppBuiltin,
                            name: "plugin-skill".into(),
                        })
                        .cloned()
                });
            assert_eq!(version.as_deref(), Some("1.2.3"));
        })
        .expect("update window");
    }

    #[gpui_kit::test]
    fn ui_renders_disabled_plugin_builtin_without_write_actions(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::ElementId;
        use gpui_kit::test::TestWindowExt as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let home = tempdir().expect("home");
        let user_root = tempdir().expect("user");
        let plugin = user_root
            .path()
            .join(".gemini")
            .join("config")
            .join("plugins")
            .join("fixture");
        let skill = plugin.join("skills").join("disabled-skill");
        fs::create_dir_all(&skill).expect("plugin skill dir");
        fs::write(
            plugin.join("plugin.json"),
            r#"{"skills":"skills","disabled":true}"#,
        )
        .expect("plugin manifest");
        fs::write(
            skill.join("SKILL.md"),
            "---\ndescription: Disabled first. Disabled second.\n---\n",
        )
        .expect("disabled plugin skill");
        let (window, page_entity) = open_test_integration_window(
            cx,
            None,
            home.path(),
            user_root.path(),
            Agent::Antigravity.definition().identity.display_name,
        );

        cx.update_window(window.into(), |_, window, cx| {
            page_entity.update(cx, |page, cx| {
                page.status_filter = StatusFilter::AppBuiltin;
                page.apply_filters(cx);
                cx.notify();
            });
            window.render_frame(cx);
            let texts = gpui_kit::base::test_support::texts(window);
            let observed = |key: &str| {
                texts
                    .iter()
                    .find(|t| t.path().last() == Some(&ElementId::Name(key.to_owned().into())))
                    .map(|t| t.text().to_owned())
            };
            assert_eq!(
                observed("integration-builtin-group-header").as_deref(),
                Some("Antigravity内置 · 取证 agy 1.6.5 / App 44.9.1 · 2026-12-29")
            );
            let delegate = page_entity.read(cx).table.read(cx).delegate();
            let data_ix = delegate
                .rows
                .iter()
                .position(|row| {
                    row.origin == IntegrationOrigin::AppBuiltin && row.name == "disabled-skill"
                })
                .expect("disabled plugin builtin row");
            let row_ix = delegate.table_index_for_data(data_ix);
            assert_eq!(
                observed(&format!("integration-row-{row_ix}-entry")).as_deref(),
                Some("disabled-skill|技能 · 插件 · fixture")
            );
            assert_eq!(
                observed(&format!("integration-row-{row_ix}-summary")).as_deref(),
                Some("Disabled first"),
                "内置行行内简介显示首句"
            );
            assert_eq!(
                observed(&format!("integration-row-{row_ix}-builtin-cell")).as_deref(),
                Some("Antigravity内置|已禁用"),
                "禁用插件以已禁用替换随应用且路径位为空"
            );
            assert!(
                window
                    .try_find(ElementId::Name(
                        format!("integration-row-{row_ix}-builtin-cell-act").into()
                    ))
                    .is_none()
                    && window
                        .try_find(ElementId::Name(format!("adopt-{row_ix}").into()))
                        .is_none(),
                "禁用内置行无落点动作与纳管"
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

        let (window, page_entity) = open_test_integration_window(
            cx,
            None,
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
                adopted.write_scope_cell(Scope::User).unwrap().state,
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
        let codex_def = codex.definition();

        let agents_dir = codex_def.install.user.agents_dir.resolve(user_root.path());
        fs::create_dir_all(&agents_dir).expect("agents dir");
        let ext_expert_path = agents_dir.join("ext-expert.toml");
        let ext_expert_src = "name = \"ext-expert\"\ndescription = \"外部专家\"\ndeveloper_instructions = \"hello\"\n";
        fs::write(&ext_expert_path, ext_expert_src).expect("write ext expert");

        let corrupt_path = agents_dir.join("corrupt-expert.toml");
        fs::write(&corrupt_path, [0xff, 0xfe, 0xfd]).expect("write corrupt expert");

        let (window, page_entity) = open_test_integration_window(
            cx,
            None,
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
                adopted.write_scope_cell(Scope::User).unwrap().state,
                CellState::Status(EntryStatus::Unknown),
                "取消同步托管落盘后重扫绝不能落成 Unknown"
            );
            assert_eq!(
                adopted.write_scope_cell(Scope::User).unwrap().state,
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
        let home = tempdir().expect("home");
        let user = tempdir().expect("user");
        let studio_holder: std::cell::RefCell<Option<Entity<Studio>>> =
            std::cell::RefCell::new(None);
        let window = cx.add_window(|window, cx| {
            let studio = cx.new(|cx| {
                Studio::with_counts_loader(
                    Arc::new(|_, _| crate::studio_read::ShellCountsLoad {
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
                build_with_env(
                    window,
                    cx,
                    &seed,
                    Some(studio.downgrade()),
                    IntegrationPageEnv {
                        forge_home: home.path().to_owned(),
                        user_root: user.path().to_owned(),
                        exe: None,
                        claude_command: None,
                        runner: Arc::new(RefuseRunner),
                    },
                )
            })
            .expect("build integration page");
        cx.run_until_parked();

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let page = page_entity.read(cx);
            assert_eq!(page.highlighted_entry_name(), Some("forge"));
            let table = page.table.read(cx);
            assert_eq!(
                table.delegate().highlighted_entry,
                Some(RowHighlight::Name("forge".to_owned()))
            );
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
