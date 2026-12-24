use std::fmt::Write as _;

use forge_agents::ViewStatus;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectEvent, SelectGroup, SelectState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, IndexPath, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _,
    Window, div, px,
};

use crate::Studio;
use crate::catalog;
use crate::common::pager::LEFT_RAIL_WIDTH;
use crate::common::widgets::{self, PillVariant};
use crate::pages::PageSeed;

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
}

#[derive(Clone, Debug, PartialEq)]
pub struct HooksState {
    pub agents: Vec<AgentHooksCard>,
    pub selected_agent: Option<&'static str>,
    pub selected_hook: Option<HookKey>,
    pub panel: widgets::FloatingPanelState,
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
    TogglePanel,
    CollapsePanel,
    MovePanel { dx: f32, dy: f32 },
}

#[must_use]
pub fn hooks_agents(views: &[forge_agents::HookView]) -> Vec<AgentHooksCard> {
    catalog::agent_display_names()
        .iter()
        .zip(views)
        .map(|(name, view)| AgentHooksCard {
            display_name: name,
            hooks_file: view.hooks_file.display().to_string(),
            unavailable_reason: match &view.status {
                ViewStatus::Unavailable(reason) => Some(reason.clone()),
                ViewStatus::Ready => None,
            },
            entries: view.entries.clone(),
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
            panel: widgets::FloatingPanelState::docked(),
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
            HooksEvent::TogglePanel => state.panel.collapsed = !state.panel.collapsed,
            HooksEvent::CollapsePanel => state.panel.collapsed = true,
            HooksEvent::MovePanel { dx, dy } => {
                state.panel.dx = (state.panel.dx - dx).max(0.0);
                state.panel.dy = (state.panel.dy - dy).max(0.0);
            }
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

/// 选项全标签：事件 · matcher（无值显示「任意」）· 命令摘要（空命令省略段）。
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
        _ => (PillVariant::Amber, "不可用"),
    }
}

#[must_use]
pub fn matcher_text(matcher: Option<&str>) -> String {
    matcher.unwrap_or("任意").to_string()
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
    exe_located: ExeLocatedCache,
    hook_select: Entity<HookSelectState>,
    panel_ctl: widgets::FloatingPanelCtl,
    panel_drag: Option<(f32, f32)>,
    panel_moved: f32,
    _select_events: Subscription,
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

impl HooksPage {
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
        self.sync_hook_select(window, cx);
        cx.notify();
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

impl EventEmitter<crate::shell_counts::ShellStatus> for HooksPage {}

pub fn build(window: &mut Window, cx: &mut Context<Studio>, _seed: &PageSeed) -> Entity<HooksPage> {
    let root = catalog::user_root();
    let views: Vec<forge_agents::HookView> = (0..catalog::agent_display_names().len())
        .map(|agent_ix| catalog::hook_view(agent_ix, &root))
        .collect();
    let state = HooksState::initial(hooks_agents(&views));
    let mut exe_located = ExeLocatedCache::default();
    exe_located.refresh(catalog::forge_exe_located);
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
        let select_events = cx.subscribe_in(&hook_select, window, HooksPage::on_hook_confirmed);
        HooksPage {
            state,
            exe_located,
            hook_select,
            panel_ctl: widgets::FloatingPanelCtl::default(),
            panel_drag: None,
            panel_moved: 0.0,
            _select_events: select_events,
        }
    })
}

impl HooksPage {
    #[must_use]
    pub fn state(&self) -> &HooksState {
        &self.state
    }

    #[must_use]
    pub fn exe_located(&self) -> bool {
        self.exe_located.located()
    }

    fn note_fields(&self) -> Vec<widgets::NoteField> {
        resolve_hook(&self.state).map_or_else(Vec::new, hook_note_fields)
    }

    fn panel_down_listener(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
            page.state = page.state.clone().apply(HooksEvent::MovePanel { dx, dy });
            page.panel_drag = Some((event.position.x.as_f32(), event.position.y.as_f32()));
            page.panel_moved += dx.abs() + dy.abs();
            cx.notify();
        });
        let on_up = Self::panel_up_listener(cx);
        let agent_name = selected_card(&self.state).map_or("", |card| card.display_name);
        let title = format!("说明 · {agent_name}");
        let fields = self.note_fields();
        div()
            .id("hooks-note-panel")
            .test_support()
            .child(div().id("hooks-note-header").test_support().child(
                widgets::floating_note_panel(
                    cx,
                    window.viewport_size().width,
                    &title,
                    &fields,
                    self.state.panel,
                    &self.panel_ctl,
                    widgets::FloatingPanelHandlers {
                        on_down: Box::new(on_down),
                        on_move: Box::new(on_move),
                        on_up: Box::new(on_up),
                    },
                ),
            ))
            .into_any_element()
    }

    fn panel_up_listener(
        cx: &mut Context<Self>,
    ) -> impl Fn(&MouseUpEvent, &mut Window, &mut App) + 'static {
        cx.listener(|page, _: &MouseUpEvent, _, cx| {
            let clicked = page.panel_drag.is_some() && page.panel_moved < 4.0;
            page.panel_drag = None;
            if clicked {
                page.state = page.state.clone().apply(HooksEvent::TogglePanel);
            }
            cx.notify();
        })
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
    fn render_agent_list(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let selected = self.state.selected_agent;
        v_flex()
            .id("hooks-agent-list")
            .test_support()
            .size_full()
            .child(
                v_flex()
                    .overflow_y_scrollbar()
                    .py(px(6.))
                    .px(px(6.))
                    .children(self.state.agents.iter().enumerate().map(|(ix, card)| {
                        let (variant, text, reason) = agent_badge(card);
                        let name = card.display_name;
                        let subtitle = format!("{} 个 hook 入口", card.entries.len());
                        let tooltip = reason.clone();
                        let badge = div()
                            .id(SharedString::from(format!("hooks-agent-badge-{ix}")))
                            .test_support()
                            .when_some(tooltip, |badge, reason| {
                                badge.tooltip(move |window, cx| {
                                    Tooltip::new(SharedString::from(reason.clone()))
                                        .build(window, cx)
                                })
                            })
                            .child(widgets::pill(cx, variant, text))
                            .into_any_element();
                        let on_select = cx.listener(move |page, _, window, cx| {
                            page.select_agent(Some(name.to_string()), window, cx);
                        });
                        div()
                            .id(SharedString::from(format!("hooks-agent-row-{ix}")))
                            .test_support()
                            .child(widgets::entry_card(
                                cx,
                                widgets::EntryCard {
                                    index: ix,
                                    active: selected == Some(name),
                                    name,
                                    description: &subtitle,
                                    builtin: false,
                                    badges: badge,
                                    toggle: None,
                                },
                                on_select,
                            ))
                    })),
            )
    }

    fn render_head(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let border = cx.theme().border;
        let entry_empty = selected_card(&self.state).is_none_or(|card| card.entries.is_empty());
        let unavailable =
            selected_card(&self.state).is_some_and(|card| card.unavailable_reason.is_some());
        let status = resolve_hook(&self.state).map(|entry| {
            let (variant, text) = hook_status_pill(&entry.installed, unavailable);
            h_flex()
                .child(widgets::pill(cx, variant, text))
                .into_any_element()
        });
        let select = div().w(px(300.)).child(
            Select::new(&self.hook_select)
                .id("hooks-hook-select")
                .small()
                .w_full()
                .menu_width(px(320.))
                .when(entry_empty, |select| {
                    select.disabled(true).placeholder("—（无 hook 入口）")
                }),
        );
        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .px(px(16.))
            .py(px(10.))
            .border_b_1()
            .border_color(border)
            .child(select)
            .children(status)
            .into_any_element()
    }

    fn render_right(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let border = theme.border;
        let empty_center = |message: &'static str| {
            div()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .text_size(px(12.5))
                .text_color(muted)
                .child(message)
                .into_any_element()
        };
        let Some(card) = selected_card(&self.state) else {
            return empty_center("未选择 Agent");
        };
        if card.entries.is_empty() {
            let head = self.render_head(cx);
            return v_flex()
                .flex_1()
                .self_stretch()
                .min_w_0()
                .border_l_1()
                .border_color(border)
                .child(head)
                .child(
                    div()
                        .id("hooks-detail")
                        .test_support()
                        .flex_1()
                        .min_h_0()
                        .child(empty_center("该 Agent 未定义 hook 入口")),
                )
                .into_any_element();
        }
        let Some(entry) = resolve_hook(&self.state) else {
            return empty_center("该 Agent 未定义 hook 入口");
        };
        let detail = detail_column(cx, card, entry);
        let preview = preview_column(cx, entry, self.exe_located.located());
        let head = self.render_head(cx);
        v_flex()
            .flex_1()
            .self_stretch()
            .min_w_0()
            .min_h_0()
            .border_l_1()
            .border_color(border)
            .child(head)
            .child(
                div()
                    .id("hooks-detail")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("hooks-detail-scroll")
                            .test_support()
                            .flex_1()
                            .min_h_0()
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scrollbar()
                                    .p(px(16.))
                                    .child(v_flex().gap_3().child(detail).child(preview)),
                            ),
                    ),
            )
            .into_any_element()
    }
}

fn mono_value(cx: &App, text: &str) -> AnyElement {
    let theme = cx.theme();
    div()
        .id("hooks-kv-target")
        .test_support()
        .font_family(theme.mono_font_family.clone())
        .text_size(px(11.5))
        .child(text.to_string())
        .into_any_element()
}

fn preview_column(cx: &App, entry: &forge_agents::HookEntryView, exe_located: bool) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let tools = h_flex()
        .items_center()
        .gap_2()
        .when(!exe_located, |row| {
            row.child(h_flex().child(widgets::pill(cx, PillVariant::Amber, "exe 未定位")))
        })
        .children(
            (!entry.preview.is_empty())
                .then(|| widgets::copy_button("hooks-copy-preview", entry.preview.clone())),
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
                    .child("未在本机定位到 forge 可执行文件，片段以占位路径展示"),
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
        .id("hooks-preview")
        .test_support()
        .child(widgets::section_block(cx, "JSON 配置片段预览", tools, body))
        .into_any_element()
}

fn detail_column(
    cx: &App,
    card: &AgentHooksCard,
    entry: &forge_agents::HookEntryView,
) -> AnyElement {
    let unavailable = card.unavailable_reason.is_some();
    let (variant, pill_text) = hook_status_pill(&entry.installed, unavailable);
    let amber = unavailable || entry.installed.is_err();
    let reason = card
        .unavailable_reason
        .clone()
        .or_else(|| entry.installed.as_ref().err().cloned());
    let body = v_flex()
        .child(widgets::kv_row(
            cx,
            "事件",
            kv_value(cx, entry.event_name, amber),
        ))
        .child(widgets::kv_row(
            cx,
            "匹配器",
            kv_value(cx, &matcher_text(entry.matcher), amber),
        ))
        .children((!entry.command.is_empty()).then(|| {
            widgets::command_row(cx, "执行命令", "hooks-copy-command", &entry.command, amber)
        }))
        .child(widgets::kv_row(
            cx,
            "落点",
            mono_value(cx, &card.hooks_file),
        ))
        .child(widgets::kv_row(
            cx,
            "状态",
            h_flex()
                .items_center()
                .gap_2()
                .flex_wrap()
                .child(widgets::pill(cx, variant, pill_text))
                .when_some(reason, |row, reason| {
                    row.child(
                        div()
                            .min_w_0()
                            .text_size(px(11.5))
                            .text_color(cx.theme().muted_foreground)
                            .child(reason),
                    )
                })
                .into_any_element(),
        ));
    widgets::section_block(cx, "hook 详情", div().into_any_element(), body).into_any_element()
}

impl Render for HooksPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let count = format!("{} 个 Agent", self.state.agents.len());
        let list = self.render_agent_list(cx);
        let right = self.render_right(cx);
        let panel = (!self.note_fields().is_empty()).then(|| self.panel_down_listener(window, cx));
        let header = widgets::page_header(cx, "Hooks", &count, div().into_any_element());
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(header)
            .child(
                div().relative().flex_1().min_h_0().child(
                    h_flex()
                        .flex_1()
                        .min_h_0()
                        .child(
                            div()
                                .w(LEFT_RAIL_WIDTH)
                                .self_stretch()
                                .flex_shrink_0()
                                .min_h_0()
                                .child(list),
                        )
                        .child(right),
                ),
            )
            .children(panel)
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
        assert_eq!(state.panel, widgets::FloatingPanelState::docked());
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
        let cards = hooks_agents(&views);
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
            "Stop · 任意",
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
        assert_eq!(
            hook_option_label(&entry),
            "Stop · 任意 · forge hook run stop"
        );
        entry.command = String::new();
        assert_eq!(hook_option_label(&entry), "Stop · 任意", "空命令省略命令段");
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
        assert_eq!(groups[0].1[1].search, "任意");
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
        assert_eq!(hook_option_label(resolved), "Stop · 任意");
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
    fn toggle_panel_flips_collapsed_roundtrip() {
        let state = HooksState::initial(vec![]);
        let collapsed = state.clone().apply(HooksEvent::TogglePanel);
        assert!(collapsed.panel.collapsed);
        let restored = collapsed.apply(HooksEvent::TogglePanel);
        assert!(!restored.panel.collapsed);
    }

    #[test]
    fn collapse_panel_collapses_without_resurrection() {
        let state = HooksState::initial(vec![]).apply(HooksEvent::CollapsePanel);
        assert!(state.panel.collapsed);
        let state = state.apply(HooksEvent::CollapsePanel);
        assert!(state.panel.collapsed);
    }

    #[test]
    fn move_panel_shifts_corner_offsets() {
        let state = HooksState::initial(vec![]).apply(HooksEvent::MovePanel {
            dx: -24.0,
            dy: -10.0,
        });
        assert_eq!(state.panel.dx, 40.0);
        assert_eq!(state.panel.dy, 26.0);
    }

    #[test]
    fn move_panel_clamps_at_zero() {
        let state = HooksState::initial(vec![]).apply(HooksEvent::MovePanel {
            dx: f32::MAX,
            dy: f32::MAX,
        });
        assert_eq!(state.panel.dx, 0.0);
        assert_eq!(state.panel.dy, 0.0);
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
        assert_eq!(matcher_text(None), "任意");
    }

    fn doc_entry(
        purpose: &'static str,
        fields: Vec<forge_agents::HookFieldDoc>,
    ) -> forge_agents::HookEntryView {
        forge_agents::HookEntryView {
            entry: HookEntry::PreToolUse,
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
}
