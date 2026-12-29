use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use forge_agents::{EntryStatus, ViewStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::{SelectEvent, SelectGroup, SelectState};
use gpui_kit::component::{ActiveTheme as _, Icon, IndexPath, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, WeakEntity,
    Window, div, px,
};

use crate::Studio;
use crate::catalog::{self, MergeInput, MergedStatus};
use crate::common::labels;
use crate::common::widgets::{self, PillVariant};
use crate::pages::{NavTarget, PageSeed};
use crate::shell_counts::ShellStatus;
use crate::studio_read::studio_forge_root;

type HookSelectState = SelectState<SearchableVec<SelectGroup<HookOption>>>;

/// Select 选项：下拉行 title =「事件 · matcher · 命令摘要」三元组（跨组唯一，
/// 确认事件据此解析回 hook 入口）；搜索过滤仍只按 matcher 文本（组名 = 事件类型）。
#[derive(Clone, Debug, PartialEq)]
struct HookOption {
    search: String,
    label: String,
}

impl HookOption {
    fn new(entry: &forge_agents::HookEntryView) -> Self {
        Self {
            search: matcher_text(entry.matcher),
            label: hook_option_label(entry),
        }
    }
}

impl SearchableListItem for HookOption {
    type Value = String;

    fn title(&self) -> SharedString {
        SharedString::from(self.label.clone())
    }

    fn value(&self) -> &Self::Value {
        &self.label
    }

    fn matches(&self, query: &str) -> bool {
        self.search.to_lowercase().contains(&query.to_lowercase())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AgentHooksCard {
    pub display_name: &'static str,
    pub hooks_file: String,
    pub unavailable_reason: Option<String>,
    pub entries: Vec<forge_agents::HookEntryView>,
    /// 项目级未装而用户级已装的入口（「用户级」徽标）。
    pub user_only_keys: Vec<HookKey>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HooksState {
    pub agents: Vec<AgentHooksCard>,
    pub selected_agent: Option<&'static str>,
    pub selected_hook: Option<HookKey>,
}

/// 选中 hook 的身份键：(事件 + matcher) 复合键。同事件可挂多条异 matcher
/// 入口，仅按事件匹配会命中错误行。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HookKey {
    pub event_name: &'static str,
    pub matcher: Option<&'static str>,
}

#[must_use]
pub fn hook_key(entry: &forge_agents::HookEntryView) -> HookKey {
    HookKey {
        event_name: entry.event_name,
        matcher: entry.matcher,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum HooksEvent {
    SelectAgent(Option<String>),
    SelectHook(HookKey),
}

/// 当前口径显示的那份 hook 视图：项目级口径取项目级，生效口径在项目级有已装
/// 入口时取项目级，其余（含无项目根）回落用户级。
#[must_use]
pub fn displayed_hook_view<'a>(
    input: MergeInput,
    user: &'a forge_agents::HookView,
    project: Option<&'a forge_agents::HookView>,
) -> &'a forge_agents::HookView {
    let project_has_installed = |view: &forge_agents::HookView| {
        view.entries
            .iter()
            .any(|entry| catalog::level_installed(&catalog::hook_entry_status(&entry.installed)))
    };
    match input {
        MergeInput::UserLevel => user,
        MergeInput::ProjectLevel => project.unwrap_or(user),
        MergeInput::Effective => project
            .filter(|view| matches!(view.status, ViewStatus::Ready) && project_has_installed(view))
            .unwrap_or(user),
    }
}

/// 当前口径显示的那份入口：与 `displayed_hook_view` 同一规则逐入口取。
#[must_use]
pub fn displayed_entry<'a>(
    input: MergeInput,
    user: &'a forge_agents::HookEntryView,
    project: Option<&'a forge_agents::HookEntryView>,
) -> &'a forge_agents::HookEntryView {
    match input {
        MergeInput::UserLevel => user,
        MergeInput::ProjectLevel => project.unwrap_or(user),
        MergeInput::Effective => project
            .filter(|entry| catalog::level_installed(&catalog::hook_entry_status(&entry.installed)))
            .unwrap_or(user),
    }
}

/// EntryStatus → hook installed 读数回转：读失败（Unknown）保留显示层级原读数
/// （amber「不可用」语义），其余按已装判定。
fn installed_from_status(status: EntryStatus, read: &Result<bool, String>) -> Result<bool, String> {
    match status {
        EntryStatus::Unknown => read.clone(),
        _ => Ok(catalog::level_installed(&status)),
    }
}

/// 两级 hook 入口合并为当前口径显示的那份：按 `(event_name, matcher)` 键配对
/// 后逐入口经 `catalog::merge_status` 合并；项目级未装而用户级已装的入口记入
/// 「用户级」徽标键并按已装计数。
#[must_use]
pub fn merged_entries(
    input: MergeInput,
    user: &[forge_agents::HookEntryView],
    project: Option<&[forge_agents::HookEntryView]>,
) -> (Vec<forge_agents::HookEntryView>, Vec<HookKey>) {
    let mut user_only_keys = Vec::new();
    let entries = user
        .iter()
        .map(|user_entry| {
            let key = hook_key(user_entry);
            let project_entry =
                project.and_then(|entries| entries.iter().find(|entry| hook_key(entry) == key));
            let merged = catalog::merge_status(
                input,
                catalog::hook_entry_status(&user_entry.installed),
                project_entry.map(|entry| catalog::hook_entry_status(&entry.installed)),
            );
            let displayed = displayed_entry(input, user_entry, project_entry);
            match merged {
                MergedStatus::UserBadge => {
                    user_only_keys.push(hook_key(user_entry));
                    forge_agents::HookEntryView {
                        installed: Ok(true),
                        ..displayed.clone()
                    }
                }
                MergedStatus::Level(status) => forge_agents::HookEntryView {
                    installed: installed_from_status(status, &displayed.installed),
                    ..displayed.clone()
                },
            }
        })
        .collect();
    (entries, user_only_keys)
}

#[must_use]
pub fn hooks_agents(
    input: MergeInput,
    user: &[forge_agents::HookView],
    project: Option<&[forge_agents::HookView]>,
) -> Vec<AgentHooksCard> {
    catalog::agent_display_names()
        .iter()
        .zip(user.iter())
        .enumerate()
        .map(|(ix, (name, user_view))| {
            let project_view = project.and_then(|views| views.get(ix));
            let displayed = displayed_hook_view(input, user_view, project_view);
            let (entries, user_only_keys) = merged_entries(
                input,
                &user_view.entries,
                project_view.map(|view| view.entries.as_slice()),
            );
            AgentHooksCard {
                display_name: name,
                hooks_file: displayed.hooks_file.display().to_string(),
                unavailable_reason: match &displayed.status {
                    ViewStatus::Unavailable(reason) => Some(reason.clone()),
                    ViewStatus::Ready => None,
                },
                entries,
                user_only_keys,
            }
        })
        .collect()
}

impl HooksState {
    #[must_use]
    pub fn initial(agents: Vec<AgentHooksCard>) -> Self {
        let selected_agent = agents.first().map(|card| card.display_name);
        let selected_hook = agents
            .first()
            .and_then(|card| card.entries.first())
            .map(hook_key);
        Self {
            agents,
            selected_agent,
            selected_hook,
        }
    }

    #[must_use]
    pub fn apply(self, event: HooksEvent) -> Self {
        let mut state = self;
        match event {
            HooksEvent::SelectAgent(selection) => {
                state.selected_agent = selection.and_then(|name| {
                    state
                        .agents
                        .iter()
                        .find(|card| card.display_name == name)
                        .map(|card| card.display_name)
                });
            }
            HooksEvent::SelectHook(entry) => state.selected_hook = Some(entry),
        }
        state
    }
}

fn selected_card(state: &HooksState) -> Option<&AgentHooksCard> {
    state
        .agents
        .iter()
        .find(|card| Some(card.display_name) == state.selected_agent)
}

#[must_use]
pub fn hook_options(state: &HooksState) -> &[forge_agents::HookEntryView] {
    selected_card(state).map_or(&[], |card| &card.entries)
}

#[must_use]
pub fn resolve_hook(state: &HooksState) -> Option<&forge_agents::HookEntryView> {
    let card = selected_card(state)?;
    card.entries
        .iter()
        .find(|entry| Some(hook_key(entry)) == state.selected_hook)
        .or_else(|| card.entries.first())
}

/// 命令摘要：压平空白并截断，供下拉选项与搜索在单行内呈现长命令。
#[must_use]
pub fn command_summary(command: &str) -> String {
    const MAX_CHARS: usize = 48;
    let flattened = command.split_whitespace().collect::<Vec<_>>().join(" ");
    if flattened.chars().count() <= MAX_CHARS {
        flattened
    } else {
        flattened.chars().take(MAX_CHARS).collect::<String>() + "…"
    }
}

#[must_use]
pub fn hook_option_label(entry: &forge_agents::HookEntryView) -> String {
    let mut label = format!("{} · {}", entry.event_name, matcher_text(entry.matcher));
    let summary = command_summary(&entry.command);
    if !summary.is_empty() {
        let _ = write!(label, " · {summary}");
    }
    label
}

#[must_use]
pub fn agent_badge(card: &AgentHooksCard) -> (PillVariant, &'static str, Option<String>) {
    if let Some(reason) = &card.unavailable_reason {
        return (PillVariant::Amber, "不可用", Some(reason.clone()));
    }
    if let Some(reason) = card.entries.iter().find_map(|e| e.installed.as_ref().err()) {
        return (PillVariant::Amber, "不可用", Some(reason.clone()));
    }
    let installed = card
        .entries
        .iter()
        .filter(|entry| entry.installed == Ok(true))
        .count();
    match installed {
        0 => (PillVariant::Default, "未安装", None),
        n if n == card.entries.len() => (PillVariant::Green, "已安装", None),
        _ => (PillVariant::Amber, "部分", None),
    }
}

#[must_use]
pub fn hook_status_pill(
    installed: &Result<bool, String>,
    unavailable: bool,
) -> (PillVariant, &'static str) {
    match installed {
        Ok(true) if !unavailable => (PillVariant::Green, "已安装"),
        Ok(false) if !unavailable => (PillVariant::Default, "未安装"),
        Ok(_) | Err(_) => (PillVariant::Amber, "不可用"),
    }
}

#[must_use]
pub fn matcher_text(matcher: Option<&str>) -> String {
    matcher.unwrap_or("*").to_string()
}

#[must_use]
pub fn hook_note_fields(entry: &forge_agents::HookEntryView) -> Vec<widgets::NoteField> {
    let mut fields = Vec::new();
    if !entry.purpose.is_empty() {
        fields.push(widgets::NoteField {
            name: "作用".to_string(),
            text: entry.purpose.to_string(),
        });
    }
    fields.extend(entry.fields.iter().map(|field| widgets::NoteField {
        name: field.display_name.to_string(),
        text: format!(
            "{} · {:?}{}",
            field.name,
            field.kind,
            if field.required { " · 必填" } else { "" }
        ),
    }));
    fields
}

pub struct HooksPage {
    state: HooksState,
    hook_views: Option<(
        Vec<forge_agents::HookView>,
        Option<Vec<forge_agents::HookView>>,
    )>,
    exe_located: ExeLocatedCache,
    hook_select: Entity<HookSelectState>,
    agent_picker: Entity<widgets::AgentPickerState>,
    expanded_keys: BTreeSet<String>,
    initial_agent: Option<String>,
    project_root: Option<PathBuf>,
    _select_events: Subscription,
    _agent_events: Subscription,
}

#[must_use]
fn hook_option_groups(state: &HooksState) -> Vec<(&'static str, Vec<HookOption>)> {
    let mut groups: Vec<(&'static str, Vec<HookOption>)> = Vec::new();
    for entry in hook_options(state) {
        match groups
            .iter_mut()
            .find(|(name, _)| *name == entry.event_name)
        {
            Some((_, items)) => items.push(HookOption::new(entry)),
            None => groups.push((entry.event_name, vec![HookOption::new(entry)])),
        }
    }
    groups
}

#[must_use]
fn hook_select_items(state: &HooksState) -> SearchableVec<SelectGroup<HookOption>> {
    SearchableVec::new(
        hook_option_groups(state)
            .into_iter()
            .map(|(name, items)| SelectGroup::new(name).items(items))
            .collect::<Vec<_>>(),
    )
}

#[must_use]
fn resolved_option_index(state: &HooksState) -> Option<IndexPath> {
    let resolved = resolve_hook(state)?;
    let label = hook_option_label(resolved);
    hook_option_groups(state)
        .iter()
        .enumerate()
        .find_map(|(section, (_, items))| {
            items
                .iter()
                .position(|option| option.label == label)
                .map(|row| IndexPath::default().section(section).row(row))
        })
}

/// forge 可执行文件定位结果缓存：装配期一次重读，渲染路径只读缓存零 IO。
#[derive(Default)]
struct ExeLocatedCache {
    located: bool,
}

impl ExeLocatedCache {
    fn refresh(&mut self, locate: impl FnOnce() -> bool) -> bool {
        self.located = locate();
        self.located
    }

    fn located(&self) -> bool {
        self.located
    }
}

/// 单层级逐 Agent 的 HookView 扫描（仅供装配期后台 Task 调用）。
fn hook_views_for(
    scope: forge_agents::Scope,
    root: &Path,
    exe: Option<&Path>,
) -> Vec<forge_agents::HookView> {
    (0..catalog::agent_display_names().len())
        .map(|agent_ix| catalog::hook_view(agent_ix, scope, root, exe))
        .collect()
}

impl HooksPage {
    /// 装配期与失效回流的统一读入口：两级 HookView 进后台 Task 一次算好，
    /// 完成后重建状态与下拉；render 与事件处理器只读快照，零读盘。
    pub fn reload_hook_views(&mut self, cx: &mut Context<Self>) {
        let user_root = catalog::user_root();
        let project_root = self.project_root.clone();
        let forge_home = studio_forge_root(cx);
        cx.spawn(async move |page, cx| {
            let (views, located) = cx
                .background_spawn(async move {
                    let exe =
                        catalog::forge_cli_location(&forge_home).map(|location| location.path);
                    let exe = exe.as_deref();
                    let user = hook_views_for(forge_agents::Scope::User, &user_root, exe);
                    let project = project_root
                        .as_deref()
                        .map(|root| hook_views_for(forge_agents::Scope::Project, root, exe));
                    let located = exe.is_some();
                    ((user, project), located)
                })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                page.hook_views = Some(views.clone());
                page.exe_located.refresh(|| located);
                let mut next = HooksState::initial(hooks_agents(
                    MergeInput::Effective,
                    &views.0,
                    views.1.as_deref(),
                ));
                if let Some(agent) = page.initial_agent.take() {
                    next = next.apply(HooksEvent::SelectAgent(Some(agent)));
                }
                page.state = next;
                let selected = page.state.selected_agent;
                widgets::sync_agent_picker_selection(&page.agent_picker, selected, window, cx);
                page.sync_hook_select(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn sync_hook_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = hook_select_items(&self.state);
        let selected = resolved_option_index(&self.state);
        self.hook_select.update(cx, |select, cx| {
            select.set_items(items, window, cx);
            select.set_selected_index(selected, window, cx);
        });
    }

    pub fn select_agent(
        &mut self,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state = self.state.clone().apply(HooksEvent::SelectAgent(name));
        widgets::sync_agent_picker_selection(
            &self.agent_picker,
            self.state.selected_agent,
            window,
            cx,
        );
        self.sync_hook_select(window, cx);
        cx.notify();
    }

    fn on_agent_confirmed(
        &mut self,
        _: &Entity<widgets::AgentPickerState>,
        event: &SelectEvent<SearchableVec<widgets::AgentPickerOption>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(value) = event;
        let Some(name) = value.clone() else {
            return;
        };
        self.select_agent(Some(name.clone()), window, cx);
        cx.emit(ShellStatus::SelectAgent(name));
    }

    fn on_hook_confirmed(
        &mut self,
        _: &Entity<HookSelectState>,
        event: &SelectEvent<SearchableVec<SelectGroup<HookOption>>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(label) = event;
        let Some(label) = label else {
            return;
        };
        if let Some(entry) = hook_options(&self.state)
            .iter()
            .find(|entry| hook_option_label(entry) == *label)
        {
            self.state = self
                .state
                .clone()
                .apply(HooksEvent::SelectHook(hook_key(entry)));
            cx.notify();
        }
    }

    #[must_use]
    pub fn hook_select_value(&self, cx: &App) -> Option<String> {
        self.hook_select.read(cx).selected_value().cloned()
    }
}

impl std::fmt::Debug for HooksPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HooksPage")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<crate::pages::NavEvent> for HooksPage {}

impl EventEmitter<ShellStatus> for HooksPage {}

pub fn build(window: &mut Window, cx: &mut Context<Studio>, seed: &PageSeed) -> Entity<HooksPage> {
    let state = HooksState::initial(Vec::new());
    let exe_located = ExeLocatedCache::default();
    let initial_agent = seed
        .selected_agent
        .clone()
        .or_else(|| seed.selection.clone());
    let mut expanded_keys = BTreeSet::new();
    if let Some(NavTarget::AgentHooks { expand: Some(key) }) = &seed.nav {
        expanded_keys.insert(key.clone());
    }
    cx.new(|cx| {
        let hook_select = cx.new(|cx| {
            SelectState::new(
                hook_select_items(&state),
                resolved_option_index(&state),
                window,
                cx,
            )
            .searchable(true)
        });
        let agent_picker = widgets::build_agent_picker_state(
            catalog::agent_picker_options(),
            initial_agent.as_deref(),
            window,
            cx,
        );
        let select_events = cx.subscribe_in(&hook_select, window, HooksPage::on_hook_confirmed);
        let agent_events = cx.subscribe_in(&agent_picker, window, HooksPage::on_agent_confirmed);
        let mut page = HooksPage {
            state,
            hook_views: None,
            exe_located,
            hook_select,
            agent_picker,
            expanded_keys,
            initial_agent,
            project_root: seed.project_root.clone(),
            _select_events: select_events,
            _agent_events: agent_events,
        };
        page.reload_hook_views(cx);
        page
    })
}

impl HooksPage {
    #[must_use]
    pub fn state(&self) -> &HooksState {
        &self.state
    }

    /// hook 视图快照是否就绪（装配期后台 Task 完成后为 true）。
    #[must_use]
    pub fn load_is_ready(&self) -> bool {
        self.hook_views.is_some()
    }

    #[must_use]
    pub fn exe_located(&self) -> bool {
        self.exe_located.located()
    }
}

fn kv_value(cx: &App, text: &str, amber: bool) -> AnyElement {
    let theme = cx.theme();
    let amber_text = crate::soft_amber().text;
    div()
        .id(SharedString::from(format!("kv-value-{text}")))
        .test_support()
        .flex_1()
        .min_w_0()
        .font_family(theme.mono_font_family.clone())
        .text_size(px(12.))
        .when(amber, |row| row.text_color(amber_text))
        .child(text.to_string())
        .into_any_element()
}

impl HooksPage {
    fn toggle_card(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.expanded_keys.remove(key) {
            self.expanded_keys.insert(key.to_string());
        }
        cx.notify();
    }

    fn is_card_expanded(&self, entry: &forge_agents::HookEntryView) -> bool {
        self.expanded_keys.contains(entry.entry.key())
            || self.expanded_keys.contains(entry.event_name)
            || self.expanded_keys.contains(entry.entry.display_name())
    }

    fn render_hook_card(
        &self,
        card: &AgentHooksCard,
        entry: &forge_agents::HookEntryView,
        page: &WeakEntity<Self>,
        cx: &App,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let key = entry.entry.key().to_string();
        let is_open = self.is_card_expanded(entry);
        let unsupported = !entry.supported;
        let toggle_key = key.clone();
        let page = page.clone();
        let header = hook_card_header(cx, entry, &key, is_open, move |_, _, cx| {
            let _ = page.update(cx, |page, cx| page.toggle_card(&toggle_key, cx));
        });
        let fields = hook_note_fields(entry);
        let note_section =
            (!fields.is_empty()).then(|| widgets::inline_note_block(cx, "触发字段与用途", &fields));
        let detail = detail_column(cx, card, entry, &key);
        let preview = preview_column(cx, entry, &key, self.exe_located.located());
        let body = v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .px(px(14.))
            .pb(px(14.))
            .pt(px(6.))
            .border_t_1()
            .border_color(theme.border)
            .when(unsupported, |col| {
                col.child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme.muted_foreground)
                        .child("该 Agent 不支持此 Hook 入口"),
                )
            })
            .child(detail)
            .child(preview)
            .when_some(note_section, gpui_kit::ParentElement::child);
        div()
            .id(SharedString::from(format!("hooks-card-{key}")))
            .test_support()
            .rounded(px(6.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .when(unsupported, |card_div| card_div.opacity(0.65))
            .child(Collapsible::new().open(is_open).child(header).content(body))
            .into_any_element()
    }

    fn render_cards(&self, cx: &Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let page = cx.entity().downgrade();
        let Some(card) = selected_card(&self.state) else {
            return div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.5))
                .text_color(muted)
                .child("未选择 Agent")
                .into_any_element();
        };
        if card.entries.is_empty() {
            return div()
                .id("hooks-detail")
                .test_support()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.5))
                .text_color(muted)
                .child("该 Agent 未定义 hook 入口")
                .into_any_element();
        }
        let cards: Vec<AnyElement> = card
            .entries
            .iter()
            .map(|entry| self.render_hook_card(card, entry, &page, cx))
            .collect();
        div()
            .id("hooks-detail")
            .test_support()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p(px(16.))
            .child(v_flex().max_w(px(860.)).gap_3().children(cards))
            .into_any_element()
    }
}

fn hook_card_header(
    cx: &App,
    entry: &forge_agents::HookEntryView,
    key: &str,
    is_open: bool,
    on_toggle: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let matcher_summary = matcher_text(entry.matcher);
    let cmd_summary = command_summary(&entry.command);
    let chevron = if is_open {
        Icon::new(IconName::ChevronDown).size_3()
    } else {
        Icon::new(IconName::ChevronRight).size_3()
    };
    h_flex()
        .id(SharedString::from(format!("hooks-card-header-{key}")))
        .test_support()
        .w_full()
        .min_w_0()
        .items_center()
        .justify_between()
        .gap_3()
        .px(px(14.))
        .py(px(10.))
        .cursor_pointer()
        .on_click(on_toggle)
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(chevron.text_color(muted))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(entry.event_name),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(px(11.5))
                        .text_color(muted)
                        .child(format!("matcher: {matcher_summary}")),
                )
                .when(!cmd_summary.is_empty(), |row| {
                    row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(theme.mono_font_family.clone())
                            .text_size(px(11.5))
                            .text_color(muted)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(cmd_summary),
                    )
                }),
        )
        .when(!entry.supported, |row| {
            row.child(
                h_flex()
                    .id(SharedString::from(format!("hooks-card-unsupported-{key}")))
                    .test_support()
                    .flex_shrink_0()
                    .items_center()
                    .gap_1()
                    .child(Icon::new(IconName::Ban).size(px(12.)).text_color(muted))
                    .child(widgets::pill(cx, PillVariant::Gray, "不支持")),
            )
        })
        .into_any_element()
}

fn mono_value(cx: &App, text: &str) -> AnyElement {
    let theme = cx.theme();
    div()
        .id("hooks-kv-target")
        .test_support()
        .flex_1()
        .min_w_0()
        .font_family(theme.mono_font_family.clone())
        .text_size(px(11.5))
        .child(text.to_string())
        .into_any_element()
}

fn preview_column(
    cx: &App,
    entry: &forge_agents::HookEntryView,
    key: &str,
    exe_located: bool,
) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let copy_id = SharedString::from(format!("hooks-copy-preview-{key}"));
    let tools = h_flex()
        .items_center()
        .gap_2()
        .when(!exe_located, |row| {
            row.child(h_flex().child(widgets::pill(
                cx,
                PillVariant::Amber,
                labels::FORGE_CLI_NOT_FOUND_LABEL,
            )))
        })
        .children(
            (!entry.preview.is_empty())
                .then(|| widgets::copy_button(copy_id, entry.preview.clone())),
        )
        .into_any_element();
    let body = v_flex()
        .when(!exe_located, |col| {
            col.child(
                div()
                    .id("hooks-exe-note")
                    .test_support()
                    .px(px(14.))
                    .py(px(8.))
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(labels::FORGE_CLI_NOT_FOUND_NOTE),
            )
        })
        .when(entry.preview.is_empty(), |col| {
            col.child(
                div()
                    .px(px(14.))
                    .py(px(8.))
                    .text_size(px(12.))
                    .text_color(muted)
                    .child("该入口无片段预览"),
            )
        })
        .children(
            (!entry.preview.is_empty())
                .then(|| widgets::mono_text_lines(cx, &entry.preview).into_any_element()),
        );
    div()
        .id(SharedString::from(format!("hooks-preview-{key}")))
        .test_support()
        .child(widgets::section_block(cx, "JSON 配置片段预览", tools, body))
        .into_any_element()
}

fn detail_column(
    cx: &App,
    card: &AgentHooksCard,
    entry: &forge_agents::HookEntryView,
    key: &str,
) -> AnyElement {
    let cmd_copy_id = SharedString::from(format!("hooks-copy-command-{key}"));
    let target_copy_id = SharedString::from(format!("hooks-copy-target-{key}"));
    let target_row = h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap_2()
        .child(mono_value(cx, &card.hooks_file))
        .child(div().flex_shrink_0().child(widgets::copy_button(
            target_copy_id,
            card.hooks_file.clone(),
        )));
    let cmd_row = (!entry.command.is_empty()).then(|| {
        let cmd_value = h_flex()
            .w_full()
            .min_w_0()
            .items_start()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(12.))
                    .child(entry.command.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .child(widgets::copy_button(cmd_copy_id, entry.command.clone())),
            );
        widgets::kv_row(cx, "命令", cmd_value)
    });
    let body = v_flex()
        .child(widgets::kv_row(
            cx,
            "事件",
            kv_value(cx, entry.event_name, false),
        ))
        .child(widgets::kv_row(
            cx,
            "匹配器",
            kv_value(cx, &matcher_text(entry.matcher), false),
        ))
        .children(cmd_row)
        .child(widgets::kv_row(cx, "落点", target_row));
    widgets::section_block(cx, "hook 详情", div().into_any_element(), body).into_any_element()
}

impl Render for HooksPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let entry_count = selected_card(&self.state).map_or(0, |card| card.entries.len());
        let count = format!("{entry_count} 个 hook 入口");
        let cards = self.render_cards(cx);
        let picker = widgets::agent_picker(
            cx,
            &self.agent_picker,
            "hooks-agent-picker",
            widgets::AgentPickerVariant::Full,
        );
        let header = widgets::page_header_with_leading(
            cx,
            "Hooks",
            &count,
            Some(picker.into_any_element()),
            div().into_any_element(),
        );
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(header)
            .child(cards)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    use forge_agents::HookEntry;

    fn entry_view(
        entry: HookEntry,
        event_name: &'static str,
        matcher: Option<&'static str>,
        installed: Result<bool, String>,
    ) -> forge_agents::HookEntryView {
        forge_agents::HookEntryView {
            entry,
            supported: true,
            event_name,
            matcher,
            command: String::new(),
            preview: String::new(),
            installed,
            purpose: "",
            fields: Vec::new(),
        }
    }

    fn card(
        display_name: &'static str,
        entries: Vec<forge_agents::HookEntryView>,
    ) -> AgentHooksCard {
        AgentHooksCard {
            display_name,
            hooks_file: "hooks.json".to_string(),
            unavailable_reason: None,
            entries,
            user_only_keys: Vec::new(),
        }
    }

    fn codex_entries(
        installed: impl Fn(usize) -> Result<bool, String>,
    ) -> Vec<forge_agents::HookEntryView> {
        vec![
            entry_view(HookEntry::PreToolUse, "PreToolUse", None, installed(0)),
            entry_view(HookEntry::WorkerStart, "SubagentStart", None, installed(1)),
            entry_view(HookEntry::WorkerStop, "SubagentStop", None, installed(2)),
            entry_view(HookEntry::Stop, "Stop", None, installed(3)),
        ]
    }

    fn claude_entries(order: [HookEntry; 4]) -> Vec<forge_agents::HookEntryView> {
        let named = |entry| match entry {
            HookEntry::PreToolUse => ("PreToolUse", None),
            HookEntry::WorkerStart => ("SubagentStart", None),
            HookEntry::WorkerStop => ("SubagentStop", None),
            HookEntry::Stop => ("Stop", None),
        };
        order
            .into_iter()
            .map(|entry| {
                let (event_name, matcher) = named(entry);
                entry_view(entry, event_name, matcher, Ok(false))
            })
            .collect()
    }

    fn antigravity_entries() -> Vec<forge_agents::HookEntryView> {
        vec![
            entry_view(HookEntry::PreToolUse, "PreToolUse", None, Ok(false)),
            entry_view(HookEntry::WorkerStart, "SessionStart", None, Ok(false)),
            entry_view(HookEntry::Stop, "Stop", None, Ok(false)),
        ]
    }

    fn three_agents() -> HooksState {
        HooksState::initial(vec![
            card("Codex", codex_entries(|_| Ok(false))),
            card(
                "Claude Code",
                claude_entries([
                    HookEntry::PreToolUse,
                    HookEntry::WorkerStart,
                    HookEntry::WorkerStop,
                    HookEntry::Stop,
                ]),
            ),
            card("Antigravity", antigravity_entries()),
        ])
    }

    fn pick(entry: HookEntry) -> HooksEvent {
        HooksEvent::SelectHook(HookKey {
            event_name: match entry {
                HookEntry::PreToolUse => "PreToolUse",
                HookEntry::WorkerStart => "SubagentStart",
                HookEntry::WorkerStop => "SubagentStop",
                HookEntry::Stop => "Stop",
            },
            matcher: None,
        })
    }

    #[test]
    fn initial_selects_first_agent_and_first_entry() {
        let state = three_agents();
        assert_eq!(state.selected_agent, Some("Codex"));
        assert_eq!(
            state.selected_hook,
            Some(HookKey {
                event_name: "PreToolUse",
                matcher: None
            })
        );
    }

    #[test]
    fn initial_without_agents_has_no_selection() {
        let state = HooksState::initial(vec![]);
        assert_eq!(state.selected_agent, None);
        assert_eq!(state.selected_hook, None);
    }

    #[test]
    fn select_agent_records_known_name() {
        let state = three_agents().apply(HooksEvent::SelectAgent(Some("Antigravity".to_string())));
        assert_eq!(state.selected_agent, Some("Antigravity"));
    }

    #[test]
    fn select_agent_rejects_unknown_and_empty_names() {
        let state = three_agents()
            .apply(HooksEvent::SelectAgent(Some("不存在".to_string())))
            .apply(HooksEvent::SelectAgent(None));
        assert_eq!(state.selected_agent, None);
    }

    #[test]
    fn select_agent_keeps_selected_hook_wish() {
        let state = three_agents();
        let state = state.apply(HooksEvent::SelectAgent(Some("Antigravity".to_string())));
        assert_eq!(
            state.selected_hook,
            Some(HookKey {
                event_name: "PreToolUse",
                matcher: None
            })
        );
    }

    #[test]
    fn hooks_agents_zips_names_and_carries_unavailable_reason() {
        let views = vec![
            forge_agents::HookView {
                hooks_file: PathBuf::from("codex.json"),
                entries: codex_entries(|_| Ok(false)),
                status: ViewStatus::Ready,
            },
            forge_agents::HookView {
                hooks_file: PathBuf::from("claude.json"),
                entries: vec![],
                status: ViewStatus::Unavailable("读盘失败".to_string()),
            },
        ];
        let cards = hooks_agents(MergeInput::Effective, &views, None);
        assert_eq!(cards[0].display_name, "Claude Code");
        assert_eq!(cards[1].display_name, "Antigravity");
        assert_eq!(cards[0].hooks_file, "codex.json");
        assert_eq!(cards[0].unavailable_reason, None);
        assert_eq!(cards[0].entries.len(), 4);
        assert_eq!(
            cards[1].unavailable_reason.as_deref(),
            Some("读盘失败"),
            "entries 完整保留，读失败是数据内标记"
        );
        assert_eq!(cards[1].entries.len(), 0);
    }

    #[test]
    fn badge_all_installed_is_green() {
        let agent = card("Codex", codex_entries(|_| Ok(true)));
        assert_eq!(agent_badge(&agent), (PillVariant::Green, "已安装", None));
    }

    #[test]
    fn badge_partially_installed_is_amber() {
        let agent = card("Codex", codex_entries(|ix| Ok(ix != 2)));
        assert_eq!(agent_badge(&agent), (PillVariant::Amber, "部分", None));
    }

    #[test]
    fn badge_none_installed_is_gray() {
        let agent = card("Codex", codex_entries(|_| Ok(false)));
        assert_eq!(agent_badge(&agent), (PillVariant::Default, "未安装", None));
    }

    #[test]
    fn badge_unavailable_is_amber_with_reason() {
        let mut agent = card("Codex", codex_entries(|_| Ok(false)));
        agent.unavailable_reason = Some("读盘失败".to_string());
        assert_eq!(
            agent_badge(&agent),
            (PillVariant::Amber, "不可用", Some("读盘失败".to_string()))
        );
    }

    #[test]
    fn badge_unavailable_outweighs_install_facts() {
        let mut agent = card("Codex", codex_entries(|_| Ok(true)));
        agent.unavailable_reason = Some("读盘失败".to_string());
        assert_eq!(
            agent_badge(&agent).1,
            "不可用",
            "读失败覆盖全部已安装的三态判定"
        );
    }

    #[test]
    fn hook_options_follow_selected_agent() {
        let state = three_agents();
        assert_eq!(hook_options(&state).len(), 4);
        let state = state.apply(HooksEvent::SelectAgent(Some("Antigravity".to_string())));
        let options = hook_options(&state);
        assert_eq!(options.len(), 3);
        assert_eq!(options[1].event_name, "SessionStart");
        assert!(
            options
                .iter()
                .all(|entry| entry.event_name != "SubagentStart"),
            "Antigravity 没有 SubagentStart 入口"
        );
    }

    #[test]
    fn hook_options_empty_without_agent_or_entries() {
        let state = HooksState::initial(vec![]);
        assert_eq!(hook_options(&state), []);
        let state = HooksState::initial(vec![card("Codex", vec![])]);
        assert_eq!(hook_options(&state), []);
    }

    #[test]
    fn hook_option_row_title_carries_full_triple_label() {
        let mut entry = entry_view(HookEntry::Stop, "Stop", Some("Bash"), Ok(false));
        entry.command = "forge hook run stop".to_string();
        let option = HookOption::new(&entry);
        assert_eq!(
            option.title().to_string(),
            hook_option_label(&entry),
            "下拉行 title 应为「事件 · matcher · 命令摘要」三元组，命令摘要不被截没"
        );
        entry.matcher = None;
        entry.command = String::new();
        let bare = HookOption::new(&entry);
        assert_eq!(
            bare.title().to_string(),
            "Stop · *",
            "空命令时 title 为事件 · matcher 两段"
        );
    }

    #[test]
    fn hook_option_label_covers_three_matcher_shapes() {
        let mut entry = entry_view(HookEntry::Stop, "Stop", Some("Bash"), Ok(false));
        entry.command = "forge hook run stop".to_string();
        assert_eq!(
            hook_option_label(&entry),
            "Stop · Bash · forge hook run stop"
        );
        entry.matcher = None;
        assert_eq!(hook_option_label(&entry), "Stop · * · forge hook run stop");
        entry.command = String::new();
        assert_eq!(hook_option_label(&entry), "Stop · *", "空命令省略命令段");
    }

    #[test]
    fn command_summary_flattens_whitespace_and_truncates() {
        assert_eq!(command_summary("forge hook run"), "forge hook run");
        assert_eq!(command_summary("a  \n b"), "a b");
        let long = "x".repeat(80);
        let summary = command_summary(&long);
        assert_eq!(summary.chars().count(), 49, "48 字符 + 省略号");
        assert!(summary.ends_with('…'));
    }

    #[test]
    fn hook_option_groups_merge_same_event_and_keep_labels_unique() {
        let entries = vec![
            entry_view(HookEntry::Stop, "Stop", Some("Bash"), Ok(false)),
            entry_view(HookEntry::Stop, "Stop", None, Ok(false)),
        ];
        let state = HooksState::initial(vec![card("Codex", entries)]);
        let groups = hook_option_groups(&state);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0, "Stop");
        let labels: Vec<_> = groups[0].1.iter().map(|o| o.label.clone()).collect();
        assert_eq!(labels.len(), 2);
        assert_ne!(labels[0], labels[1]);
        assert_eq!(groups[0].1[0].search, "Bash");
        assert_eq!(groups[0].1[1].search, "*");
    }

    #[test]
    fn hook_option_groups_follow_event_order() {
        let state = three_agents();
        let (names, lens): (Vec<_>, Vec<_>) = hook_option_groups(&state)
            .into_iter()
            .map(|(name, items)| (name, items.len()))
            .unzip();
        assert_eq!(
            names,
            vec!["PreToolUse", "SubagentStart", "SubagentStop", "Stop"]
        );
        assert_eq!(lens, vec![1, 1, 1, 1]);
    }

    #[test]
    fn resolve_hook_falls_back_to_first_entry_when_wish_absent() {
        let state = three_agents().apply(pick(HookEntry::WorkerStop));
        let state = state.apply(HooksEvent::SelectAgent(Some("Antigravity".to_string())));
        let resolved = resolve_hook(&state).expect("Antigravity 有入口");
        assert_eq!(resolved.entry, HookEntry::PreToolUse, "回落第一项");
    }

    #[test]
    fn resolve_hook_keeps_same_logical_entry_across_agents() {
        let state = three_agents().apply(pick(HookEntry::Stop));
        let state = state.apply(HooksEvent::SelectAgent(Some("Claude Code".to_string())));
        assert_eq!(
            resolve_hook(&state).expect("Claude Code 有 Stop").entry,
            HookEntry::Stop
        );
    }

    #[test]
    fn resolve_hook_matches_entry_identity_not_index() {
        let state = HooksState::initial(vec![
            card(
                "Codex",
                claude_entries([
                    HookEntry::WorkerStop,
                    HookEntry::PreToolUse,
                    HookEntry::WorkerStart,
                    HookEntry::Stop,
                ]),
            ),
            card(
                "Claude Code",
                claude_entries([
                    HookEntry::PreToolUse,
                    HookEntry::WorkerStart,
                    HookEntry::WorkerStop,
                    HookEntry::Stop,
                ]),
            ),
        ]);
        let state = state.apply(pick(HookEntry::WorkerStart));
        let state = state.apply(HooksEvent::SelectAgent(Some("Claude Code".to_string())));
        assert_eq!(
            resolve_hook(&state).expect("WorkerStart 两家都有").entry,
            HookEntry::WorkerStart,
            "保持按入口身份，WorkerStart 在两家索引不同也保持"
        );
    }

    #[test]
    fn resolve_hook_is_none_without_entries() {
        let state = HooksState::initial(vec![card("Codex", vec![])]);
        assert_eq!(resolve_hook(&state), None);
        let state = HooksState::initial(vec![]);
        assert_eq!(resolve_hook(&state), None);
    }

    #[test]
    fn select_hook_records_entry() {
        let state = three_agents().apply(pick(HookEntry::Stop));
        assert_eq!(
            resolve_hook(&state).expect("Codex 有 Stop").entry,
            HookEntry::Stop
        );
    }

    #[test]
    fn resolve_hook_matches_full_composite_key() {
        let entries = vec![
            entry_view(HookEntry::Stop, "Stop", Some("A"), Ok(false)),
            entry_view(HookEntry::Stop, "Stop", None, Ok(false)),
        ];
        let state = HooksState::initial(vec![card("Codex", entries)]);
        let state = state.apply(HooksEvent::SelectHook(HookKey {
            event_name: "Stop",
            matcher: None,
        }));
        let resolved = resolve_hook(&state).expect("完整复合键应命中精确行");
        assert_eq!(
            resolved.matcher, None,
            "同事件异 matcher 两行：完整键应命中 matcher 为空的那一行"
        );
        assert_eq!(hook_option_label(resolved), "Stop · *");
    }

    #[test]
    fn resolve_hook_event_only_key_does_not_hit_other_matcher_row() {
        let entries = vec![
            entry_view(HookEntry::Stop, "Stop", Some("A"), Ok(false)),
            entry_view(HookEntry::Stop, "Stop", None, Ok(false)),
        ];
        let state = HooksState::initial(vec![card("Codex", entries)]);
        let state = state.apply(HooksEvent::SelectHook(HookKey {
            event_name: "Stop",
            matcher: Some("B"),
        }));
        let resolved = resolve_hook(&state).expect("无精确命中应回落第一项");
        assert_eq!(
            resolved.matcher,
            Some("A"),
            "仅事件相同而 matcher 不符不应命中任一行"
        );
    }

    #[test]
    fn initial_and_first_entry_share_composite_key() {
        let entries = vec![
            entry_view(HookEntry::Stop, "Stop", Some("A"), Ok(false)),
            entry_view(HookEntry::Stop, "Stop", None, Ok(false)),
        ];
        let state = HooksState::initial(vec![card("Codex", entries)]);
        assert_eq!(
            state.selected_hook,
            Some(HookKey {
                event_name: "Stop",
                matcher: Some("A")
            }),
            "初始选中应携带第一条入口的完整复合键"
        );
        assert_eq!(
            resolve_hook(&state).and_then(|entry| entry.matcher),
            Some("A")
        );
    }

    #[test]
    fn exe_located_probe_called_once_on_refresh_and_never_on_read() {
        let mut cache = ExeLocatedCache::default();
        let mut calls = 0usize;
        let mut locate = || {
            calls += 1;
            true
        };
        assert!(cache.refresh(&mut locate), "显式重读入口应返回探测结果");
        assert_eq!(calls, 1, "显式重读应恰好探测一次");
        assert!(cache.located());
        assert!(cache.located());
        assert_eq!(calls, 1, "缓存读取（渲染路径）不应触发重扫");
        let mut locate_again = || {
            calls += 1;
            false
        };
        assert!(!cache.refresh(&mut locate_again), "重读应覆盖缓存值");
        assert_eq!(calls, 2, "第二次显式重读恰好再探测一次");
        assert!(!cache.located());
    }

    #[test]
    fn status_pill_maps_install_facts_and_unavailability() {
        assert_eq!(
            hook_status_pill(&Ok(true), false),
            (PillVariant::Green, "已安装")
        );
        assert_eq!(
            hook_status_pill(&Ok(false), false),
            (PillVariant::Default, "未安装")
        );
        assert_eq!(
            hook_status_pill(&Err("读盘失败".to_string()), false),
            (PillVariant::Amber, "不可用")
        );
        assert_eq!(
            hook_status_pill(&Ok(true), true),
            (PillVariant::Amber, "不可用")
        );
    }

    #[test]
    fn matcher_text_placeholders_missing_matcher() {
        assert_eq!(matcher_text(Some("Bash")), "Bash");
        assert_eq!(matcher_text(None), "*");
    }

    fn doc_entry(
        purpose: &'static str,
        fields: Vec<forge_agents::HookFieldDoc>,
    ) -> forge_agents::HookEntryView {
        forge_agents::HookEntryView {
            entry: HookEntry::PreToolUse,
            supported: true,
            event_name: "PreToolUse",
            matcher: None,
            command: String::new(),
            preview: String::new(),
            installed: Ok(false),
            purpose,
            fields,
        }
    }

    #[test]
    fn note_fields_lead_with_purpose_then_field_rows() {
        let entry = doc_entry(
            "拦截工具调用",
            vec![
                forge_agents::HookFieldDoc {
                    name: "session_id",
                    display_name: "会话 ID",
                    kind: forge_agents::FieldKind::Text,
                    required: true,
                },
                forge_agents::HookFieldDoc {
                    name: "tool_input",
                    display_name: "工具输入",
                    kind: forge_agents::FieldKind::Path,
                    required: false,
                },
            ],
        );
        let fields = hook_note_fields(&entry);
        assert_eq!(fields.len(), 3);
        assert_eq!(fields[0].name, "作用");
        assert_eq!(fields[0].text, "拦截工具调用");
        assert_eq!(fields[1].name, "会话 ID");
        assert_eq!(fields[1].text, "session_id · Text · 必填");
        assert_eq!(fields[2].text, "tool_input · Path");
    }

    #[test]
    fn empty_purpose_and_fields_hide_panel() {
        assert_eq!(hook_note_fields(&doc_entry("", vec![])).len(), 0);
        let with_field = doc_entry(
            "",
            vec![forge_agents::HookFieldDoc {
                name: "n",
                display_name: "N",
                kind: forge_agents::FieldKind::Text,
                required: false,
            }],
        );
        let fields = hook_note_fields(&with_field);
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].text, "n · Text");
        let purpose_only = hook_note_fields(&doc_entry("有作用", vec![]));
        assert_eq!(purpose_only.len(), 1);
        assert_eq!(purpose_only[0].name, "作用");
    }

    fn hook_view_of(
        hooks_file: &str,
        installed: impl Fn(usize) -> Result<bool, String>,
    ) -> forge_agents::HookView {
        forge_agents::HookView {
            hooks_file: PathBuf::from(hooks_file),
            entries: codex_entries(installed),
            status: ViewStatus::Ready,
        }
    }

    #[test]
    fn effective_view_takes_project_level_when_installed() {
        let user = hook_view_of("user.json", |_| Ok(false));
        let project = hook_view_of("project.json", |_| Ok(true));
        let cards = hooks_agents(MergeInput::Effective, &[user], Some(&[project]));
        let codex = &cards[0];
        assert_eq!(codex.hooks_file, "project.json", "落点取项目级那份");
        assert!(
            codex.user_only_keys.is_empty(),
            "项目级已装不渲染用户级徽标"
        );
        assert!(
            codex
                .entries
                .iter()
                .all(|entry| entry.installed == Ok(true)),
            "项目级已装徽标为已安装"
        );
    }

    #[test]
    fn project_level_view_records_user_badge_keys_when_user_installed() {
        let user = hook_view_of("user.json", |_| Ok(true));
        let project = hook_view_of("project.json", |_| Ok(false));
        let cards = hooks_agents(MergeInput::ProjectLevel, &[user], Some(&[project]));
        let codex = &cards[0];
        assert_eq!(
            codex.user_only_keys.len(),
            codex.entries.len(),
            "项目级全未装、用户级全装：全部入口记「用户级」徽标键"
        );
        assert!(
            codex
                .entries
                .iter()
                .all(|entry| entry.installed == Ok(true)),
            "用户级那份在用，按已装计数"
        );
    }

    #[test]
    fn effective_view_preserves_read_failure_as_unavailable_entry() {
        let user = hook_view_of("user.json", |_| Ok(true));
        let project = hook_view_of("project.json", |_| Err("hooks.json 无法读取".to_string()));
        let cards = hooks_agents(MergeInput::Effective, &[user], Some(&[project]));
        let codex = &cards[0];
        for entry in &codex.entries {
            assert_eq!(
                entry.installed.as_ref().err().map(String::as_str),
                Some("hooks.json 无法读取"),
                "读失败按 Unknown（已装对待）取项目级那份，保留不可用读数"
            );
        }
    }

    #[test]
    fn user_level_view_ignores_project_level() {
        let user = hook_view_of("user.json", |_| Ok(false));
        let project = hook_view_of("project.json", |_| Ok(true));
        let cards = hooks_agents(MergeInput::UserLevel, &[user], Some(&[project]));
        let codex = &cards[0];
        assert_eq!(codex.hooks_file, "user.json", "落点取用户级那份");
        assert_eq!(codex.user_only_keys, []);
        assert!(
            codex
                .entries
                .iter()
                .all(|entry| entry.installed == Ok(false)),
            "用户级口径如实显示用户级那份"
        );
    }

    #[test]
    fn project_level_without_project_root_follows_merge_rule() {
        let user = hook_view_of("user.json", |_| Ok(true));
        let cards = hooks_agents(MergeInput::ProjectLevel, &[user], None);
        let codex = &cards[0];
        assert_eq!(codex.hooks_file, "user.json", "无项目根回落用户级那份");
        assert_eq!(
            codex.user_only_keys.len(),
            codex.entries.len(),
            "与 merge_status 共享规则一致：项目级口径无项目根、用户级已装记用户级徽标"
        );
    }

    #[test]
    fn merged_entries_user_badge_entry_counts_installed_for_agent_badge() {
        let user = hook_view_of("user.json", |_| Ok(true));
        let project = hook_view_of("project.json", |_| Ok(false));
        let cards = hooks_agents(MergeInput::ProjectLevel, &[user], Some(&[project]));
        assert_eq!(
            agent_badge(&cards[0]),
            (PillVariant::Green, "已安装", None),
            "用户级入口按已装计数，Agent 行徽标保持已安装"
        );
    }

    #[test]
    fn merged_entries_pairs_by_event_name_and_matcher_regardless_of_order() {
        let user = vec![
            entry_view(HookEntry::PreToolUse, "PreToolUse", Some("Bash"), Ok(false)),
            entry_view(HookEntry::Stop, "Stop", None, Ok(false)),
        ];
        let project = vec![
            entry_view(HookEntry::Stop, "Stop", None, Ok(true)),
            entry_view(HookEntry::PreToolUse, "PreToolUse", Some("Bash"), Ok(false)),
        ];
        let (merged, user_only) = merged_entries(MergeInput::Effective, &user, Some(&project));
        assert_eq!(user_only, []);
        assert_eq!(merged[0].event_name, "PreToolUse");
        assert_eq!(merged[0].installed, Ok(false));
        assert_eq!(merged[1].event_name, "Stop");
        assert_eq!(merged[1].installed, Ok(true));
    }

    #[gpui_kit::test]
    fn render_marks_missing_forge_cli_on_expanded_preview(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut preview_entry = entry_view(HookEntry::PreToolUse, "PreToolUse", None, Ok(false));
        preview_entry.preview = "forge hook run".to_string();
        let agent = card("Antigravity", vec![preview_entry]);
        let state = HooksState::initial(vec![agent]);
        let window = cx.add_window(|window, cx| {
            let hook_select = cx.new(|cx| {
                SelectState::new(
                    hook_select_items(&state),
                    resolved_option_index(&state),
                    window,
                    cx,
                )
                .searchable(true)
            });
            let agent_picker = widgets::build_agent_picker_state(
                catalog::agent_picker_options(),
                Some("Antigravity"),
                window,
                cx,
            );
            let select_events = cx.subscribe_in(&hook_select, window, HooksPage::on_hook_confirmed);
            let agent_events =
                cx.subscribe_in(&agent_picker, window, HooksPage::on_agent_confirmed);
            HooksPage {
                state,
                hook_views: Some((Vec::new(), None)),
                exe_located: ExeLocatedCache { located: false },
                hook_select,
                agent_picker,
                expanded_keys: BTreeSet::from([HookEntry::PreToolUse.key().to_string()]),
                initial_agent: None,
                project_root: None,
                _select_events: select_events,
                _agent_events: agent_events,
            }
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .find(gpui_kit::ElementId::from("tag-未找到 Forge CLI"))
                    .visible(),
                "未找到 Forge CLI 时胶囊文案为「未找到 Forge CLI」"
            );
            assert!(
                window
                    .try_find(gpui_kit::ElementId::from("tag-exe 未定位"))
                    .is_none(),
                "旧文案「exe 未定位」不再出现"
            );
            let note = window
                .find(gpui_kit::ElementId::from("hooks-exe-note"))
                .visible();
            assert!(note, "说明行与胶囊同口径展示");
        })
        .expect("渲染 HooksPage");
    }

    #[gpui_kit::test]
    fn render_hides_install_badges_and_marks_unsupported_only(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut unsupported_entry =
            entry_view(HookEntry::WorkerStop, "WorkerStop", None, Ok(false));
        unsupported_entry.supported = false;
        let agent = card(
            "Antigravity",
            vec![
                entry_view(HookEntry::PreToolUse, "PreToolUse", None, Ok(true)),
                unsupported_entry,
            ],
        );
        let state = HooksState::initial(vec![agent]);
        let window = cx.add_window(|window, cx| {
            let hook_select = cx.new(|cx| {
                SelectState::new(
                    hook_select_items(&state),
                    resolved_option_index(&state),
                    window,
                    cx,
                )
                .searchable(true)
            });
            let agent_picker = widgets::build_agent_picker_state(
                catalog::agent_picker_options(),
                Some("Antigravity"),
                window,
                cx,
            );
            let select_events = cx.subscribe_in(&hook_select, window, HooksPage::on_hook_confirmed);
            let agent_events =
                cx.subscribe_in(&agent_picker, window, HooksPage::on_agent_confirmed);
            HooksPage {
                state,
                hook_views: Some((Vec::new(), None)),
                exe_located: ExeLocatedCache { located: true },
                hook_select,
                agent_picker,
                expanded_keys: BTreeSet::new(),
                initial_agent: None,
                project_root: None,
                _select_events: select_events,
                _agent_events: agent_events,
            }
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .try_find(gpui_kit::ElementId::from(
                        "hooks-card-unsupported-pre-tool-use"
                    ))
                    .is_none(),
                "受支持的 hook 卡保持静默，不渲染不支持胶囊"
            );
            assert!(
                window
                    .try_find(gpui_kit::ElementId::from("tag-已安装"))
                    .is_none(),
                "Hooks 页不渲染已安装徽标"
            );
            assert!(
                window
                    .find(gpui_kit::ElementId::from(
                        "hooks-card-unsupported-worker-stop"
                    ))
                    .visible(),
                "不支持的 hook 卡应渲染不支持胶囊"
            );
            assert!(
                window
                    .find(gpui_kit::ElementId::from("tag-不支持"))
                    .visible(),
                "不支持的 hook 卡应标「不支持」"
            );
        })
        .expect("渲染 HooksPage");
    }
}
