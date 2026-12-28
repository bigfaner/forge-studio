use std::collections::BTreeMap;
use std::path::PathBuf;

use forge_agents::capabilities::{self, CapabilityKind, EntryStatus};
use forge_agents::{AGENTS, EXPERTS, ViewStatus};
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::SelectEvent;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollHandle, SharedString,
    Styled, Subscription, TestSupportExt as _, Window, div, px,
};

use crate::capability_ops::{self, CapabilityEnv, WriteJob, WriteOutcome};
use crate::catalog::{self, Entry};
use crate::common::widgets::{self, CapabilityListKey};
use crate::pages::{NavEvent, PageSeed};
use crate::shell::{EscapeExit, EscapeExitGuard, EscapeExits, EscapeLayer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExpertView {
    Source,
    MarkdownPreview,
    AgentRender,
}

pub const VIEW_OPTIONS: [&str; 3] = ["源文", "Markdown 预览", "Agent 渲染"];
pub const EDIT_VIEW_OPTIONS: [&str; 2] = ["源文", "Markdown 预览"];

type AgentSelectState = widgets::AgentPickerState;

#[must_use]
pub fn view_index(view: ExpertView) -> usize {
    match view {
        ExpertView::Source => 0,
        ExpertView::MarkdownPreview => 1,
        ExpertView::AgentRender => 2,
    }
}

#[must_use]
pub fn view_of(index: usize) -> ExpertView {
    match index {
        1 => ExpertView::MarkdownPreview,
        2 => ExpertView::AgentRender,
        _ => ExpertView::Source,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExpertsState {
    pub selected: Option<String>,
    pub query: String,
    pub view: ExpertView,
    pub preview_agent_ix: usize,
    pub edit: Option<ExpertDraft>,
    pub edit_baseline: Option<ExpertDraft>,
    pub delete_pick: Option<String>,
    pub delete_scan: Option<catalog::DeleteScan>,
    pub delete_failures: Vec<catalog::UninstallFailure>,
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
            source: catalog::draft_template(name),
            is_new: true,
        }
    }
}

fn editing_entry_matches(edit: Option<&ExpertDraft>, name: &str) -> bool {
    edit.is_some_and(|editing| editing.name == *name)
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExpertsEvent {
    Select(Option<String>),
    Query(String),
    SetView(ExpertView),
    SetPreviewAgent(usize),
    BeginEdit(ExpertDraft),
    UpdateDraft(ExpertDraft),
    Save,
    SaveFailed(String),
    CancelEdit,
    SetDraftName(String),
    SetDraftSource(String),
    ToggleEnabled { name: String, enabled: bool },
    BeginDelete(String),
    CancelDelete,
    ConfirmDelete,
    SetBusy(bool),
    DeleteFailed(Vec<catalog::UninstallFailure>),
}

impl ExpertsState {
    #[must_use]
    pub fn initial(entries: &[Entry]) -> Self {
        Self {
            selected: entries.first().map(|entry| entry.name.clone()),
            query: String::new(),
            view: ExpertView::Source,
            preview_agent_ix: 0,
            edit: None,
            edit_baseline: None,
            delete_pick: None,
            delete_scan: None,
            delete_failures: Vec::new(),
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
            ExpertsEvent::BeginEdit(draft) => {
                state.edit_baseline = Some(draft.clone());
                state.edit = Some(draft);
                state.save_error = None;
                state.view = ExpertView::Source;
            }
            ExpertsEvent::UpdateDraft(draft) => {
                if editing_entry_matches(state.edit.as_ref(), &draft.name) {
                    state.edit = Some(draft);
                }
            }
            ExpertsEvent::Save | ExpertsEvent::CancelEdit => {
                state.edit = None;
                state.edit_baseline = None;
                state.save_error = None;
            }
            ExpertsEvent::SaveFailed(reason) => state.save_error = Some(reason),
            ExpertsEvent::SetDraftName(name) => {
                if let Some(edit) = &mut state.edit
                    && edit.is_new
                {
                    edit.name.clone_from(&name);
                    edit.source = if edit.source.is_empty() {
                        catalog::draft_template(&name)
                    } else {
                        catalog::with_frontmatter_name(&edit.source, &name)
                    };
                }
            }
            ExpertsEvent::SetDraftSource(source) => {
                if let Some(edit) = &mut state.edit {
                    edit.source = source;
                }
            }
            ExpertsEvent::ToggleEnabled { .. } => {}
            ExpertsEvent::BeginDelete(name) => state.delete_pick = Some(name),
            ExpertsEvent::CancelDelete => {
                state.delete_pick = None;
                state.delete_scan = None;
                state.delete_failures.clear();
            }
            ExpertsEvent::ConfirmDelete => {
                state.delete_pick = None;
                state.delete_scan = None;
                state.delete_failures.clear();
                state.busy = true;
            }
            ExpertsEvent::SetBusy(busy) => state.busy = busy,
            ExpertsEvent::DeleteFailed(failures) => {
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
            (Some(cur), Some(base)) if cur.name != base.name || cur.source != base.source
        )
    }
}

pub struct ExpertsPage {
    state: ExpertsState,
    search: Entity<InputState>,
    name_input: Entity<InputState>,
    source_area: Entity<TextareaState>,
    agent_select: Entity<AgentSelectState>,
    import_dialog: Option<Entity<widgets::ImportDialogState>>,
    projects: Vec<crate::project_list::ProjectRow>,
    project_root: Option<PathBuf>,
    /// 两级扫描快照（装配期后台 Task 算好，render 与事件只读内存）。
    scan: catalog::TwoLevelSnapshot,
    source_cache: BTreeMap<String, Result<String, String>>,
    /// 种子选中项：快照就绪后再应用到状态（后台装配时条目尚未在场）。
    pending_selection: Option<String>,
    /// 装配种子是否已应用（首个快照重建状态；此后写径回流不重置用户状态）。
    scan_seeded: bool,
    list_scroll: ScrollHandle,
    list_focus: FocusHandle,
    pending_scroll_to: Option<String>,
    _search_events: Subscription,
    _name_events: Subscription,
    _source_events: Subscription,
    _escape_edit_exit: EscapeExitGuard,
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
    let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索专家…"));
    let name_input =
        cx.new(|cx| InputState::new(window, cx).placeholder("专家标识（小写字母、数字、连字符）"));
    let source_area = cx.new(|cx| TextareaState::new(window, cx).rows(18));
    let mut state = ExpertsState::initial(&[]);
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
                        .apply(ExpertsEvent::Query(query), &page.scan_entries());
                    cx.notify();
                }
            },
        );
        let name_events = cx.subscribe_in(
            &name_input,
            window,
            |page, _, event: &InputEvent, window: &mut Window, cx: &mut Context<ExpertsPage>| {
                if matches!(event, InputEvent::Change) {
                    let name = page.name_input.read(cx).value().to_string();
                    page.state = page
                        .state
                        .clone()
                        .apply(ExpertsEvent::SetDraftName(name), &page.scan_entries());
                    page.sync_active_source(window, cx);
                    cx.notify();
                }
            },
        );
        let list_focus = cx.focus_handle();
        let source_events = cx.subscribe(
            &source_area,
            |page, _, event: &InputEvent, cx: &mut Context<ExpertsPage>| {
                if matches!(event, InputEvent::Change) {
                    let source = page.source_area.read(cx).value().to_string();
                    page.state = page
                        .state
                        .clone()
                        .apply(ExpertsEvent::SetDraftSource(source), &page.scan_entries());
                    cx.notify();
                }
            },
        );
        let escape_edit_exit = escape_edit_exit(cx);
        let mut page = ExpertsPage {
            state,
            search,
            name_input,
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
            import_dialog: None,
            _search_events: search_events,
            _name_events: name_events,
            _source_events: source_events,
            _escape_edit_exit: escape_edit_exit,
        };
        page.reload_scan(cx);
        page
    })
}

pub fn header_actions(page: &Entity<ExpertsPage>, cx: &App) -> AnyElement {
    let can_start = page.read(cx).can_start_action();
    let page_import = page.downgrade();
    let page_new = page.downgrade();
    widgets::capability_header_actions(
        widgets::CapabilityHeaderActionsSpec {
            import_id: "expert-import",
            new_id: "expert-new",
            new_label: "＋ 新建专家",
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

fn escape_edit_exit(cx: &mut Context<ExpertsPage>) -> EscapeExitGuard {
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

fn expert_source(name: &str) -> Option<&'static str> {
    EXPERTS
        .iter()
        .find(|(expert, _)| *expert == name)
        .map(|(_, source)| *source)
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

pub use crate::common::labels::enabled_message;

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

impl ExpertsPage {
    fn render_toolbar(&mut self, view: ExpertView, cx: &mut Context<Self>) -> AnyElement {
        let leading = (view == ExpertView::AgentRender).then(|| {
            widgets::agent_picker(
                cx,
                &self.agent_select,
                "experts-agent-select",
                widgets::AgentPickerVariant::Compact,
            )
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
                    .apply(ExpertsEvent::SetView(view_of(*index)), &page.scan_entries());
                cx.notify();
            }),
            leading,
            None,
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
        if let Some(ix) = catalog::agent_display_names()
            .iter()
            .position(|agent| *agent == name)
        {
            self.state = self
                .state
                .clone()
                .apply(ExpertsEvent::SetPreviewAgent(ix), &self.scan_entries());
            cx.emit(crate::shell_counts::ShellStatus::SelectAgent(
                name.to_string(),
            ));
            cx.notify();
        }
    }

    #[must_use]
    pub fn state(&self) -> &ExpertsState {
        &self.state
    }

    fn cached_source_text(&self, entry: &Entry) -> Result<String, String> {
        match entry.origin {
            catalog::Origin::Builtin => Ok(expert_source(&entry.name).unwrap_or("").to_string()),
            catalog::Origin::Custom => self
                .source_cache
                .get(&entry.name)
                .cloned()
                .unwrap_or_else(|| Err("专家正本尚未加载".to_string())),
        }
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
                    .id("expert-source-error")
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
                            .child(format!("读取专家正本失败：{error}")),
                    )
                    .child(
                        Button::new("expert-source-retry")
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
                    capability_ops::scan_experts_with_sources(&env, project_root.as_deref())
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
                    capability_ops::scan_experts_with_sources(&env, project_root.as_deref())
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
                    .apply(ExpertsEvent::SetBusy(false), &page.scan_entries());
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
            CapabilityListKey::Confirm => self.state.selected.clone(),
            CapabilityListKey::Prev | CapabilityListKey::Next => {
                let names: Vec<String> = self
                    .state
                    .visible(&entries)
                    .into_iter()
                    .map(|entry| entry.name.clone())
                    .collect();
                widgets::adjacent_entry_name(
                    self.state.selected.as_deref(),
                    &names,
                    key == CapabilityListKey::Next,
                )
            }
        };
        let Some(name) = target else {
            return;
        };
        self.request_select_entry(name.clone(), window, cx);
        if self.state.selected.as_deref() == Some(name.as_str()) {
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
                .apply(ExpertsEvent::Select(Some(name)), &entries);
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
                .id("experts-scan-failed")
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
                    Button::new("experts-scan-retry")
                        .small()
                        .label("重试")
                        .on_click(on_retry),
                )
                .into_any_element(),
        )
    }

    fn ready_user_entries(&self) -> &[Entry] {
        self.ready_scan()
            .map_or(&[], |entries| entries.user.as_slice())
    }

    #[must_use]
    pub fn scan_entries(&self) -> Vec<Entry> {
        self.ready_user_entries().to_vec()
    }

    #[must_use]
    pub fn can_start_action(&self) -> bool {
        !self.state.busy && self.state.edit.is_none()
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
            .apply(ExpertsEvent::SetDraftSource(source), &self.scan_entries());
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

    pub fn select(&mut self, name: &str, cx: &mut Context<Self>) {
        self.state = self.state.clone().apply(
            ExpertsEvent::Select(Some(name.to_string())),
            &self.scan_entries(),
        );
        cx.notify();
    }

    fn sync_active_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.state.edit.as_ref() else {
            return;
        };
        let source = edit.source.clone();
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
        self.source_area.update(cx, |area, cx| {
            area.set_value(edit.source.as_str(), window, cx);
        });
    }

    pub fn begin_edit(&mut self, draft: ExpertDraft, window: &mut Window, cx: &mut Context<Self>) {
        self.state = self
            .state
            .clone()
            .apply(ExpertsEvent::BeginEdit(draft), &self.scan_entries());
        self.sync_edit_inputs(window, cx);
        cx.notify();
    }

    pub fn begin_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_edit(ExpertDraft::new_draft(""), window, cx);
    }

    fn begin_existing(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let source = match capabilities::read_expert(&catalog::forge_home(), name) {
            Ok(source) => source,
            Err(error) => {
                window.push_notification(
                    Notification::error(format!("读取专家正本失败：{error}")),
                    cx,
                );
                cx.notify();
                return;
            }
        };
        self.begin_edit(
            ExpertDraft {
                name: name.to_string(),
                source,
                is_new: false,
            },
            window,
            cx,
        );
    }

    pub fn cancel_edit(&mut self, cx: &mut Context<Self>) {
        self.state = self
            .state
            .clone()
            .apply(ExpertsEvent::CancelEdit, &self.scan_entries());
        cx.notify();
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn search_focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.read(cx).focus_handle(cx)
    }

    fn save_edit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.state.edit.clone() else {
            return;
        };
        Self::spawn_write(
            WriteJob::SaveExpert {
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
                kind: CapabilityKind::Expert,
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
            .apply(ExpertsEvent::BeginDelete(name.to_string()), &[]);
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
                        CapabilityKind::Expert,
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
            CapabilityKind::Expert,
            "expert",
            &name,
            "将删除正本（单文件专家）。",
            &scan,
            &self.state.delete_failures,
            &user_root,
        );
        let page = cx.entity().downgrade();
        let on_confirm: widgets::DialogCallback = {
            let page = page.clone();
            std::rc::Rc::new(move |_, cx| {
                page.update(cx, ExpertsPage::confirm_delete).ok();
            })
        };
        let on_cancel: widgets::DialogCallback = std::rc::Rc::new(move |_, cx| {
            page.update(cx, ExpertsPage::cancel_delete).ok();
        });
        widgets::open_delete_cascade_dialog(window, cx, spec, on_confirm, on_cancel);
    }

    fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.state = self.state.clone().apply(ExpertsEvent::CancelDelete, &[]);
        cx.notify();
    }

    fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.state.delete_pick.clone() else {
            return;
        };
        let Some(scan) = self.state.delete_scan.clone() else {
            return;
        };
        self.state = self.state.clone().apply(ExpertsEvent::SetBusy(true), &[]);
        cx.notify();
        let env = CapabilityEnv::from_system();
        let toast_name = name.clone();
        cx.spawn(async move |page, cx| {
            let outcome = cx
                .background_spawn(async move {
                    capability_ops::delete_cascade(&env, CapabilityKind::Expert, &name, &scan)
                })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                let deleted = outcome.canonical_deleted();
                let catalog::DeleteCascadeOutcome {
                    failures,
                    canonical_delete_error,
                } = outcome;
                if deleted {
                    page.state = page.state.clone().apply(ExpertsEvent::ConfirmDelete, &[]);
                    page.state.busy = false;
                    window.push_notification(
                        Notification::success(format!("已删除专家 {toast_name}")),
                        cx,
                    );
                    page.reload_scan(cx);
                } else if !failures.is_empty() {
                    page.state = page
                        .state
                        .clone()
                        .apply(ExpertsEvent::DeleteFailed(failures), &[]);
                    page.show_delete_dialog(window, cx);
                } else {
                    page.state = page.state.clone().apply(ExpertsEvent::ConfirmDelete, &[]);
                    page.state.busy = false;
                    window.push_notification(
                        Notification::error(format!(
                            "删除专家失败：{}",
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
            page: widgets::ImportPage::Experts,
            id_prefix: "expert-import",
            title: "导入专家",
            hint: "专家取其中唯一的 .md 文件名",
            preview: catalog::import::preview_adapter(CapabilityKind::Expert),
            check_name: catalog::import::name_checker(CapabilityKind::Expert),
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
            .apply(ExpertsEvent::SetBusy(true), &self.scan_entries());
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
                        CapabilityKind::Expert,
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
                            format!("已导入专家 {imported_name}"),
                            imported_name.clone(),
                            window,
                            cx,
                        );
                        page.state = page.state.clone().apply(
                            ExpertsEvent::Select(Some(imported_name.clone())),
                            &page.scan_entries(),
                        );
                        page.pending_scroll_to = Some(imported_name);
                        page.reload_scan_holding_busy(cx);
                    }
                    Err(error) => {
                        page.state = page
                            .state
                            .clone()
                            .apply(ExpertsEvent::SetBusy(false), &page.scan_entries());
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
                        page.state = page.state.clone().apply(ExpertsEvent::Save, &[]);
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
                            .apply(ExpertsEvent::SaveFailed(reason.clone()), &[]);
                        window.push_notification(
                            Notification::error(format!("保存专家失败：{reason}")),
                            cx,
                        );
                    }
                    WriteOutcome::Toggled { name, enabled } => {
                        window
                            .push_notification(Notification::success(enabled_message(enabled)), cx);
                        page.state = page.state.clone().apply(
                            ExpertsEvent::ToggleEnabled { name, enabled },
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
                    page.update(cx, ExpertsPage::cancel_edit);
                });
            }),
        );
    }

    fn discard_and_select(&mut self, name: String, cx: &mut Context<Self>) {
        self.cancel_edit(cx);
        self.state = self
            .state
            .clone()
            .apply(ExpertsEvent::Select(Some(name)), &self.scan_entries());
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
        self.state = self
            .state
            .clone()
            .apply(ExpertsEvent::Select(Some(name)), &self.scan_entries());
        cx.notify();
    }

    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        if matches!(self.scan, catalog::TwoLevelSnapshot::Loading) {
            let skeleton = widgets::loading_skeleton("experts-loading-skeleton", 6);
            return widgets::capability_left_pane(
                cx,
                "experts-search-input",
                &self.search,
                skeleton,
            );
        }
        let entries = self.ready_user_entries();
        let visible: Vec<&Entry> = self.state.visible(entries);
        if visible.is_empty() {
            let desc = if self.state.query.trim().is_empty() {
                "点击右上角「导入」或「＋ 新建专家」添加自定义专家"
            } else {
                "请尝试调整搜索词或清除筛选"
            };
            let empty = v_flex()
                .id("experts-list-empty")
                .test_support()
                .flex_1()
                .size_full()
                .items_center()
                .justify_center()
                .p_4()
                .child(widgets::empty_state(
                    "无匹配专家",
                    Some(desc),
                    None::<AnyElement>,
                ))
                .into_any_element();
            return widgets::capability_left_pane(cx, "experts-search-input", &self.search, empty);
        }
        let selected = self.state.selected.clone();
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
                        toggle_id: SharedString::from(format!("expert-toggle-{name}")),
                    },
                    cx.listener(move |page, _, window, cx| {
                        page.request_select_entry(name_for_select.clone(), window, cx);
                    }),
                    toggle,
                )
            })
            .collect();
        let list = widgets::capability_list_container(
            "expert-list",
            &self.list_scroll,
            &self.list_focus,
            cx.listener(|page, key, window, cx| page.on_list_key(*key, window, cx)),
            cards,
        );
        widgets::capability_left_pane(cx, "experts-search-input", &self.search, list)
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
        let name_valid = !draft.is_new || forge_agents::validate_name(&draft.name).is_ok();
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
                    .w(px(240.))
                    .disabled(!draft.is_new),
            )
            .child(widgets::segmented(
                "expert-edit-seg",
                &EDIT_VIEW_OPTIONS,
                view_index(view).min(1),
                cx.listener(|page, index: &usize, _, cx| {
                    page.state = page
                        .state
                        .clone()
                        .apply(ExpertsEvent::SetView(view_of(*index)), &page.scan_entries());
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
                row.child(widgets::warning_alert("expert-name-error", reason))
            })
            .when_some(save_error.clone(), |row, reason| {
                row.child(widgets::danger_alert(
                    "expert-save-error",
                    format!("保存失败：{reason}"),
                ))
            });
        let body: AnyElement = match view {
            ExpertView::Source | ExpertView::AgentRender => div()
                .id("expert-edit-source")
                .test_support()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .bg(popover)
                .font_family(mono)
                .text_size(px(12.5))
                .child(Textarea::new(&self.source_area).bordered(false).h_full())
                .into_any_element(),
            ExpertView::MarkdownPreview => div()
                .id("expert-edit-source")
                .test_support()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_y_scrollbar()
                .child(widgets::markdown_block(cx, &draft.source))
                .into_any_element(),
        };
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
            .child(body)
            .into_any_element()
    }

    #[expect(
        clippy::too_many_lines,
        reason = "详情区按编辑态与只读态分叉渲染，拆分会割裂两条分支的布局骨架"
    )]
    fn render_detail(&mut self, cx: &mut Context<Self>) -> AnyElement {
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
            let detail = self.render_edit(&draft, cx);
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
        let cached_source = self.cached_source_text(entry);
        let busy = self.state.busy;
        let page = cx.entity().downgrade();
        let page_edit = page.clone();
        let open_edit: std::rc::Rc<widgets::DetailAction> =
            std::rc::Rc::new(move |name: &str, window, cx| {
                let _ = page_edit.upgrade().map(|page| {
                    page.update(cx, |page, cx| page.begin_existing(name, window, cx));
                });
            });
        let open_delete: std::rc::Rc<widgets::DetailAction> =
            std::rc::Rc::new(move |name: &str, window, cx| {
                let _ = page.upgrade().map(|page| {
                    page.update(cx, |page, cx| {
                        page.open_delete_dialog(name, window, cx);
                    });
                });
            });
        let head = widgets::detail_head(
            cx,
            "expert",
            &entry_name,
            entry_builtin,
            entry_enabled,
            busy,
            Some(open_edit),
            Some(open_delete),
        );
        let view = self.state.view;
        let preview_agent_ix = self.state.preview_agent_ix;
        let toolbar = self.render_toolbar(view, cx);
        let source = match cached_source {
            Ok(text) => text,
            Err(error) => return Self::render_source_error(head, &error, cx),
        };
        let content = match view {
            ExpertView::Source => widgets::mono_text_block(cx, &source).into_any_element(),
            ExpertView::MarkdownPreview => widgets::markdown_block(cx, &source),
            ExpertView::AgentRender => {
                let project_installed = self
                    .project_statuses(&name)
                    .and_then(|statuses| statuses.get(preview_agent_ix).copied())
                    .is_some_and(|status| catalog::level_installed(&status));
                let (scope, view_root) = capability_ops::effective_view_root(
                    self.project_root.as_deref(),
                    project_installed,
                    &catalog::user_root(),
                );
                let expert_view =
                    catalog::expert_view(preview_agent_ix, scope, &view_root, &name, &source);
                let note_fields = catalog::expert_note_fields(&expert_view);
                let (unavailable, files) = expert_agent_render_parts(&expert_view);
                v_flex()
                    .child(widgets::agent_render_block(cx, unavailable, &files))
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
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_y_scrollbar()
                    .id("expert-content")
                    .border_b_1()
                    .border_color(border)
                    .child(content),
            )
            .into_any_element()
    }
}

impl Render for ExpertsPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let banner = self.scan_failed_banner(cx);
        let list = self.render_list(cx);
        let detail = self.render_detail(cx);
        widgets::capability_split_shell(cx, "experts-split", banner, list, detail)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use forge_agents::Scope;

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

    fn apply(initial: &ExpertsState, event: ExpertsEvent, list: &[Entry]) -> ExpertsState {
        initial.clone().apply(event, list)
    }

    #[test]
    fn initial_selects_first_entry_with_source_tab() {
        let list = entries(&[("architect", "架构师"), ("reviewer", "评审")]);
        let state = ExpertsState::initial(&list);
        assert_eq!(state.selected.as_deref(), Some("architect"));
        assert_eq!(state.view, ExpertView::Source);
        assert_eq!(state.preview_agent_ix, 0);
        assert_eq!(state.edit, None);
        assert_eq!(state.delete_pick, None);
        assert_eq!(state.delete_scan, None);
        assert_eq!(state.delete_failures, Vec::new());
        assert!(!state.busy);
    }

    #[test]
    fn initial_without_entries_selects_nothing() {
        let state = ExpertsState::initial(&[]);
        assert_eq!(state.selected, None);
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
    fn has_unsaved_changes_tracks_draft_diff_from_baseline() {
        let state =
            ExpertsState::initial(&[]).apply(ExpertsEvent::BeginEdit(draft("my-expert")), &[]);
        assert!(!state.has_unsaved_changes());
        let state = state.apply(ExpertsEvent::SetDraftSource("# 修改".into()), &[]);
        assert!(state.has_unsaved_changes());
        let state = state.apply(ExpertsEvent::CancelEdit, &[]);
        assert!(!state.has_unsaved_changes());
    }

    #[test]
    fn view_index_and_of_roundtrip() {
        for (view, index) in [
            (ExpertView::Source, 0),
            (ExpertView::MarkdownPreview, 1),
            (ExpertView::AgentRender, 2),
        ] {
            assert_eq!(view_index(view), index);
            assert_eq!(view_of(index), view);
        }
        assert_eq!(view_of(3), ExpertView::Source);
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
    fn begin_edit_resets_view_to_source_tab() {
        let state =
            ExpertsState::initial(&[]).apply(ExpertsEvent::SetView(ExpertView::AgentRender), &[]);
        assert_eq!(state.view, ExpertView::AgentRender);
        let state = state.apply(ExpertsEvent::BeginEdit(draft("my-expert")), &[]);
        assert_eq!(state.view, ExpertView::Source);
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
        assert!(catalog::valid_draft_name("my-expert-2"));
        assert!(!catalog::valid_draft_name(""));
        assert!(!catalog::valid_draft_name("My-Expert"));
        assert!(!catalog::valid_draft_name("有中文"));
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
        assert_eq!(state.delete_failures.len(), 0, "结果应走 toast，不落报告行");
        assert_eq!(enabled_message(false), "已禁用");
        assert_eq!(enabled_message(true), "已启用");
    }

    fn custom_entry(installed: usize) -> Entry {
        let mut statuses = vec![EntryStatus::Missing; AGENTS.len()];
        for status in statuses.iter_mut().take(installed) {
            *status = EntryStatus::Installed;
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
    fn merged_statuses_flags_user_badge_only_in_project_level_view() {
        let mut user = custom_entry(0);
        user.statuses = vec![EntryStatus::Installed];
        let mut project = custom_entry(0);
        project.statuses = vec![EntryStatus::Missing];
        let statuses = catalog::merged_statuses(&user, Some(&project), MergeInput::ProjectLevel);
        assert_eq!(statuses, vec![MergedStatus::UserBadge]);
        let statuses = catalog::merged_statuses(&user, Some(&project), MergeInput::Effective);
        assert_eq!(statuses, vec![MergedStatus::Level(EntryStatus::Installed)]);
    }

    #[test]
    fn merged_entries_align_by_name_and_take_project_level_first() {
        let mut user = custom_entry(0);
        user.statuses = vec![EntryStatus::Installed, EntryStatus::Missing];
        let mut project = custom_entry(0);
        project.statuses = vec![EntryStatus::Missing, EntryStatus::Installed];
        let merged = catalog::merged_entries(MergeInput::Effective, &[user], Some(&[project]));
        assert_eq!(
            merged[0].statuses,
            vec![EntryStatus::Installed, EntryStatus::Installed],
            "生效视图逐 Agent 项目级优先、缺失回落用户级"
        );
    }

    #[test]
    fn effective_view_root_takes_project_level_when_installed_else_user() {
        let user_root = Path::new("C:/users/u");
        let project_root = Some(Path::new("Z:/proj"));
        assert_eq!(
            capability_ops::effective_view_root(project_root, true, user_root),
            (Scope::Project, PathBuf::from("Z:/proj"))
        );
        assert_eq!(
            capability_ops::effective_view_root(project_root, false, user_root),
            (Scope::User, PathBuf::from("C:/users/u"))
        );
        assert_eq!(
            capability_ops::effective_view_root(None, true, user_root),
            (Scope::User, PathBuf::from("C:/users/u")),
            "无项目时一律用户根"
        );
    }

    #[test]
    fn delete_pick_opens_and_confirm_or_cancel_closes() {
        let mut seeded =
            ExpertsState::initial(&[]).apply(ExpertsEvent::BeginDelete("my-expert".into()), &[]);
        seeded.delete_scan = Some(catalog::DeleteScan::default());
        seeded.delete_failures.push(catalog::UninstallFailure {
            target: catalog::DeleteTarget {
                agent_ix: 0,
                scope: Scope::User,
                project: None,
            },
            reason: "占用中".to_string(),
        });
        assert_eq!(seeded.delete_pick.as_deref(), Some("my-expert"));
        let canceled = seeded.clone().apply(ExpertsEvent::CancelDelete, &[]);
        assert_eq!(canceled.delete_pick, None);
        assert_eq!(canceled.delete_scan, None);
        assert_eq!(
            canceled.delete_failures,
            [] as [catalog::UninstallFailure; 0]
        );
        let confirmed = seeded.apply(ExpertsEvent::ConfirmDelete, &[]);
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
            ExpertsState::initial(&[]).apply(ExpertsEvent::BeginDelete("my-expert".into()), &[]);
        let failures = vec![catalog::UninstallFailure {
            target: catalog::DeleteTarget {
                agent_ix: 0,
                scope: Scope::User,
                project: None,
            },
            reason: "占用中".to_string(),
        }];
        let state = state.apply(ExpertsEvent::DeleteFailed(failures), &[]);
        assert_eq!(
            state.delete_pick.as_deref(),
            Some("my-expert"),
            "存在卸载失败时对话框不关闭（delete_pick 保留）"
        );
        assert_eq!(state.delete_failures.len(), 1);
        assert!(!state.busy);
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

    const ROUTING_TESTS: [&str; 10] = [
        "experts_page::tests::detail_head_edit_callback_routes_to_page_edit",
        "experts_page::tests::detail_head_edit_aborts_when_source_unreadable",
        "experts_page::tests::detail_head_has_no_install_button_or_enable_hint",
        "experts_page::tests::scan_failed_banner_renders_with_builtin_entries_on_custom_error",
        "experts_page::tests::entry_toggle_callback_routes_to_page_toggle",
        "experts_page::tests::agent_render_block_maps_page_view_into_render",
        "experts_page::tests::toolbar_never_shows_target_dir_hint",
        "experts_page::tests::header_renders_without_scope_bar_in_full_page",
        "experts_page::tests::loading_skeleton_renders_when_scan_is_loading",
        "experts_page::tests::empty_state_renders_when_query_matches_nothing",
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
        std::rc::Rc::new(move |name: &str, window, cx| {
            let _ = page.upgrade().map(|page| {
                page.update(cx, |page, cx| page.begin_existing(name, window, cx));
            });
        })
    }

    impl Render for HeadProbe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let on_edit = page_edit_action(&self.page.downgrade());
            widgets::detail_head(
                cx,
                "expert",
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
    fn detail_head_edit_callback_routes_to_page_edit(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let _home = temp_forge_home();
        let home = catalog::forge_home();
        capabilities::create_expert(&home, "route-expert").expect("新建专家正本");
        let source = "---\nname: route-expert\ndescription: 路由\n---\n\n正文";
        capabilities::save_expert(&home, "route-expert", source).expect("写入专家正本");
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
        assert_eq!(edit.source, source);
    }

    #[gpui_kit::test]
    fn detail_head_edit_aborts_when_source_unreadable(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let _home = temp_forge_home();
        let entry = Entry {
            name: "missing-expert".to_string(),
            description: "盘上无正本".to_string(),
            origin: catalog::Origin::Custom,
            enabled: true,
            canonical: None,
            statuses: Vec::new(),
        };
        let (window, page) = open_page_window(cx, &PageSeed::default(), |page| HeadProbe {
            page: page.clone(),
            entry: entry.clone(),
        });
        click_in_window(window, SharedString::from("expert-edit-missing-expert"), cx);
        let editing = page.read_with(cx, |page, _| page.state.edit.clone());
        assert!(editing.is_none(), "正本读取失败不应进入编辑态");
    }

    #[gpui_kit::test]
    fn detail_head_has_no_install_button_or_enable_hint(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let _home = temp_forge_home();
        let entry = Entry {
            name: "disabled-expert".to_string(),
            description: "已禁用自定义专家".to_string(),
            origin: catalog::Origin::Custom,
            enabled: false,
            canonical: None,
            statuses: Vec::new(),
        };
        let (window, _) = open_page_window(cx, &PageSeed::default(), |page| HeadProbe {
            page: page.clone(),
            entry: entry.clone(),
        });
        assert!(
            !toolbar_contains(window, "expert-install-disabled-expert", cx),
            "详情头不得再有安装/卸载按钮"
        );
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let status = window.find("expert-status-disabled-expert");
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
        let builtins = entries(&[("architect", "架构师"), ("reviewer", "评审")]);
        page.update(cx, |page, _| {
            page.scan = catalog::TwoLevelSnapshot::Ready(catalog::TwoLevelEntries {
                user: builtins,
                project: None,
                custom_error: Some("权限拒绝".to_string()),
            });
        });
        assert!(toolbar_contains(window, "experts-scan-failed", cx));
        assert!(toolbar_contains(window, "experts-scan-retry", cx));
        assert!(toolbar_contains(window, "expert-list", cx));
        assert_eq!(page.read_with(cx, |page, _| page.scan_entries().len()), 2);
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
            target_file: PathBuf::from("AGENTS.md"),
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
            target_file: PathBuf::from("AGENTS.md"),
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
                &page.scan_entries(),
            );
        });
        assert!(
            !toolbar_contains(window, "expert-toolbar-dir", cx),
            "experts 工具条不得出现目标目录提示"
        );
    }

    #[gpui_kit::test]
    fn header_renders_without_scope_bar_in_full_page(cx: &mut gpui_kit::TestAppContext) {
        if !require_isolated() {
            return;
        }
        let _home = temp_forge_home();
        let (window, _page) = open_page_window(
            cx,
            &PageSeed {
                project_key: Some("k1".to_string()),
                project_name: Some("演示".to_string()),
                project_root: Some(PathBuf::from("Z:/demo")),
                projects: vec![crate::project_list::ProjectRow {
                    key: "k1".to_string(),
                    title: "演示".to_string(),
                    path: "Z:/demo".to_string(),
                    ..crate::project_list::ProjectRow::default()
                }],
                ..PageSeed::default()
            },
            |page| FullPageProbe { page: page.clone() },
        );
        assert!(
            !toolbar_contains(window, "scope-bar-wrap", cx),
            "页头不得出现三段查看口径开关"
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
        assert!(toolbar_contains(window, "experts-search-input", cx));
        assert!(toolbar_contains(window, "experts-loading-skeleton", cx));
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
        let list = entries(&[("architect", "架构师")]);
        page.update(cx, |page, _| {
            page.scan = catalog::TwoLevelSnapshot::Ready(catalog::TwoLevelEntries {
                user: list.clone(),
                project: None,
                custom_error: None,
            });
            page.state = page
                .state
                .clone()
                .apply(ExpertsEvent::Query("no-such-expert".into()), &list);
        });
        assert!(toolbar_contains(window, "experts-search-input", cx));
        assert!(toolbar_contains(window, "experts-list-empty", cx));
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
        let list = entries(&[("architect", "架构师"), ("reviewer", "评审")]);
        page.update(cx, |page, _| {
            page.scan = catalog::TwoLevelSnapshot::Ready(catalog::TwoLevelEntries {
                user: list.clone(),
                project: None,
                custom_error: None,
            });
            page.state = page
                .state
                .clone()
                .apply(ExpertsEvent::Select(Some("architect".into())), &list);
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
                page.request_select_entry("reviewer".into(), window, cx);
            });
            window.render_frame(cx);
            assert!(!page.read(cx).is_editing());
            assert_eq!(page.read(cx).state.selected.as_deref(), Some("reviewer"));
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
                page.request_select_entry("architect".into(), window, cx);
            });
            window.render_frame(cx);
            assert!(page.read(cx).is_editing());
            assert_eq!(page.read(cx).state.selected.as_deref(), Some("reviewer"));
            assert!(window.find("unsaved-guard-discard").visible());
            window.click("unsaved-guard-discard", cx);
            window.render_frame(cx);
            assert!(!page.read(cx).is_editing());
            assert_eq!(page.read(cx).state.selected.as_deref(), Some("architect"));
        })
        .expect("有改动守卫失败");
    }
}
