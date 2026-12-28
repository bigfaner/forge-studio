use std::path::{Path, PathBuf};

use forge_agents::views::{McpRegistered, McpRegisteredEntry, McpRegistration, McpTarget};
use forge_agents::{DuplicatePolicy, McpFormat, McpView, Scope, ViewStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::SelectEvent;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window, div,
    px,
};

use crate::catalog::{self, MergeInput, MergedStatus};
use crate::common::widgets::{self, PillVariant};
use crate::pages::{NavEvent, NavTarget, PageSeed};
use crate::shell_counts::ShellStatus;
use crate::studio_read::studio_forge_root;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpStatus {
    Ready,
    Registered,
    Stale,
    Absent,
    Invalid,
    RegistryForm,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq)]
pub struct McpAgentCard {
    pub display_name: &'static str,
    pub format_label: &'static str,
    pub status: McpStatus,
    /// 项目级未装而用户级已装：行徽标渲染「用户级」（user_badge）。
    pub user_only: bool,
}

/// 行徽标二态：常规状态 pill 或「用户级」徽标。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentBadge {
    Pill(PillVariant, &'static str),
    User,
}

#[must_use]
pub fn agent_badge(card: &McpAgentCard) -> AgentBadge {
    if card.user_only {
        AgentBadge::User
    } else {
        let (variant, text) = status_pill(card.status);
        AgentBadge::Pill(variant, text)
    }
}

#[must_use]
pub fn badge_element(cx: &App, badge: &AgentBadge) -> AnyElement {
    match badge {
        AgentBadge::Pill(variant, text) => widgets::pill(cx, *variant, *text).into_any_element(),
        AgentBadge::User => widgets::user_badge(cx),
    }
}

/// 当前口径显示的那一份视图：项目级口径取项目级，生效口径在项目级已装时
/// 取项目级，其余（含无项目根）回落用户级。
#[must_use]
pub fn displayed_view<'a>(
    input: MergeInput,
    user: &'a McpView,
    project: Option<&'a McpView>,
) -> &'a McpView {
    match input {
        MergeInput::UserLevel => user,
        MergeInput::ProjectLevel => project.unwrap_or(user),
        MergeInput::Effective => project
            .filter(|view| {
                catalog::level_installed(&catalog::mcp_entry_status(&view.registered, &view.status))
            })
            .unwrap_or(user),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct McpState {
    pub selected: Option<&'static str>,
    pub agents: Vec<McpAgentCard>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpEvent {
    SelectAgent(Option<String>),
}

#[must_use]
pub fn format_label(format: McpFormat) -> &'static str {
    match format {
        McpFormat::Registry => "注册表",
        McpFormat::JsonEntry => "JSON 条目",
        McpFormat::JsonEntryWithEagerTools => "JSON 条目（含 eager 清单）",
        McpFormat::Toml => "TOML 表",
    }
}

#[must_use]
pub fn duplicate_label(policy: DuplicatePolicy) -> &'static str {
    match policy {
        DuplicatePolicy::Skip => "同名键已存在时跳过",
        DuplicatePolicy::Overwrite => "同名键已存在时覆盖",
    }
}

#[must_use]
pub fn target_text(target: &McpTarget) -> String {
    match target {
        McpTarget::File(path) => path.display().to_string(),
        McpTarget::Registry(text) => text.clone(),
    }
}

#[must_use]
pub fn file_target_text(target: &McpTarget) -> Option<String> {
    match target {
        McpTarget::File(path) => Some(path.display().to_string()),
        McpTarget::Registry(_) => None,
    }
}

#[must_use]
pub fn status_pill(status: McpStatus) -> (PillVariant, &'static str) {
    match status {
        McpStatus::Ready | McpStatus::Registered => (PillVariant::Green, "已登记"),
        McpStatus::Stale => (PillVariant::Amber, "待更新"),
        McpStatus::Absent => (PillVariant::Default, "未登记"),
        McpStatus::RegistryForm => (PillVariant::Default, "注册表登记"),
        McpStatus::Invalid => (PillVariant::Red, "配置无效"),
        McpStatus::Unavailable => (PillVariant::Amber, "不可用"),
    }
}

#[must_use]
pub fn card_status(view: &McpView) -> McpStatus {
    if let ViewStatus::Unavailable(_) = view.status {
        return McpStatus::Unavailable;
    }
    match &view.registered {
        Ok(McpRegistered::Registered(_)) => McpStatus::Ready,
        Ok(McpRegistered::Stale(_)) => McpStatus::Stale,
        Ok(McpRegistered::Absent) => McpStatus::Absent,
        Ok(McpRegistered::RegistryForm) => McpStatus::RegistryForm,
        Ok(McpRegistered::Invalid(_)) | Err(_) => McpStatus::Invalid,
    }
}

#[must_use]
pub fn detail_reason(view: &McpView) -> Option<String> {
    match (&view.status, &view.registered) {
        (_, Err(reason) | Ok(McpRegistered::Invalid(reason)))
        | (ViewStatus::Unavailable(reason), _) => Some(reason.clone()),
        (_, Ok(McpRegistered::Stale(entry))) => Some(stale_reason(entry)),
        _ => None,
    }
}

#[must_use]
pub fn stale_reason(entry: &McpRegisteredEntry) -> String {
    format!("已登记但内容过期：{}", registered_facts(entry))
}

#[must_use]
pub fn registered_facts(entry: &McpRegisteredEntry) -> String {
    let command = entry.command.as_deref().unwrap_or("未记录");
    match entry.forge_home.as_deref() {
        Some(forge_home) => format!("登记的 command 为 {command}，FORGE_HOME 为 {forge_home}"),
        None => format!("登记的 command 为 {command}"),
    }
}

fn snippet_missing(registration: &McpRegistration) -> bool {
    registration.entry_text.is_none() && registration.manual.is_none()
}

/// 未定位 Forge CLI 时读面不比对内容、维持「已登记」；展开态仍写明现在登记的是什么。
fn missing_cli_reason(view: &McpView) -> Option<String> {
    match &view.registered {
        Ok(McpRegistered::Registered(entry)) if snippet_missing(&view.registration) => {
            Some(registered_facts(entry))
        }
        _ => None,
    }
}

#[must_use]
pub fn agent_card(display_name: &'static str, view: &McpView, user_only: bool) -> McpAgentCard {
    McpAgentCard {
        display_name,
        format_label: format_label(view.registration.format),
        status: card_status(view),
        user_only,
    }
}

impl McpState {
    /// 两级视图 → 合并卡片（纯函数，单测入口）。
    #[must_use]
    pub fn merged(input: MergeInput, views: &[(McpView, Option<McpView>)]) -> Self {
        let agents: Vec<_> = catalog::agent_display_names()
            .iter()
            .zip(views)
            .map(|(name, (user, project))| {
                let merged = catalog::merge_status(
                    input,
                    catalog::mcp_entry_status(&user.registered, &user.status),
                    project
                        .as_ref()
                        .map(|view| catalog::mcp_entry_status(&view.registered, &view.status)),
                );
                let displayed = displayed_view(input, user, project.as_ref());
                agent_card(name, displayed, merged == MergedStatus::UserBadge)
            })
            .collect();
        let selected = agents.first().map(|card| card.display_name);
        Self { selected, agents }
    }

    #[must_use]
    pub fn apply(self, event: McpEvent) -> Self {
        let mut state = self;
        match event {
            McpEvent::SelectAgent(selection) => {
                state.selected = selection.and_then(|name| {
                    state
                        .agents
                        .iter()
                        .find(|card| card.display_name == name)
                        .map(|card| card.display_name)
                });
            }
        }
        state
    }

    #[must_use]
    pub fn selected_index(&self) -> Option<usize> {
        self.agents
            .iter()
            .position(|card| Some(card.display_name) == self.selected)
    }
}

pub struct McpPage {
    state: McpState,
    views: Option<Vec<(McpView, Option<McpView>)>>,
    agent_picker: Entity<widgets::AgentPickerState>,
    expanded_scopes: [bool; 2],
    initial_agent: Option<String>,
    user_root: PathBuf,
    project_root: Option<PathBuf>,
    _agent_events: Subscription,
}

impl std::fmt::Debug for McpPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpPage")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<NavEvent> for McpPage {}

impl EventEmitter<ShellStatus> for McpPage {}

#[must_use]
pub fn user_root() -> PathBuf {
    catalog::user_root()
}

pub fn build<W: 'static>(
    window: &mut Window,
    cx: &mut Context<W>,
    seed: &PageSeed,
) -> Entity<McpPage> {
    let user_root = user_root();
    let state = McpState::merged(MergeInput::Effective, &[]);
    let initial_agent = seed
        .selected_agent
        .clone()
        .or_else(|| seed.selection.clone());
    let expanded_scopes = match &seed.nav {
        Some(NavTarget::AgentMcp { expand: Some(key) }) => {
            let k = key.to_lowercase();
            if k.contains("project") {
                [false, true]
            } else if k.contains("user") {
                [true, false]
            } else {
                [true, true]
            }
        }
        _ => [true, false],
    };
    cx.new(|cx| {
        let agent_picker = widgets::build_agent_picker_state(
            catalog::agent_picker_options(),
            initial_agent.as_deref(),
            window,
            cx,
        );
        let agent_events = cx.subscribe_in(&agent_picker, window, McpPage::on_agent_confirmed);
        let mut page = McpPage {
            state,
            views: None,
            agent_picker,
            expanded_scopes,
            initial_agent,
            user_root,
            project_root: seed.project_root.clone(),
            _agent_events: agent_events,
        };
        page.reload_views(cx);
        page
    })
}

fn count_text(cx: &App, text: Option<String>) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .text_size(px(11.5))
        .text_color(theme.muted_foreground)
        .when_some(text, ParentElement::child)
}

/// 逐 Agent 两级 MCP 视图扫描（仅供装配期后台 Task 调用）。
fn two_level_mcp_views(
    user_root: &Path,
    project_root: Option<&Path>,
    forge_home: &Path,
) -> Vec<(McpView, Option<McpView>)> {
    let exe = catalog::forge_cli_location(forge_home).map(|location| location.path);
    (0..catalog::agent_display_names().len())
        .map(|ix| {
            let user = catalog::mcp_view(
                ix,
                Scope::User,
                user_root,
                user_root,
                exe.as_deref(),
                forge_home,
            );
            let project = project_root.map(|root| {
                catalog::mcp_view(
                    ix,
                    Scope::Project,
                    user_root,
                    root,
                    exe.as_deref(),
                    forge_home,
                )
            });
            (user, project)
        })
        .collect()
}

impl McpPage {
    /// 两级视图快照是否就绪（装配期后台 Task 完成后为 true）。
    #[must_use]
    pub fn load_is_ready(&self) -> bool {
        self.views.is_some()
    }

    /// 装配期后台 Task：两级视图一次算好存快照；render 只读快照，零读盘。
    pub fn reload_views(&mut self, cx: &mut Context<Self>) {
        let user_root = self.user_root.clone();
        let project_root = self.project_root.clone();
        let forge_home = studio_forge_root(cx);
        cx.spawn(async move |page, cx| {
            let views = cx
                .background_spawn(async move {
                    two_level_mcp_views(&user_root, project_root.as_deref(), &forge_home)
                })
                .await;
            let _ = page.update_in(cx, |page, window, cx| {
                let mut next = McpState::merged(MergeInput::Effective, &views);
                if let Some(agent) = page.initial_agent.take() {
                    next = next.apply(McpEvent::SelectAgent(Some(agent)));
                }
                page.state = next;
                page.views = Some(views);
                widgets::sync_agent_picker_selection(
                    &page.agent_picker,
                    page.state.selected,
                    window,
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
    }

    fn selected_two_level_views(&self) -> Option<(usize, &McpView, Option<&McpView>)> {
        let ix = self.state.selected_index()?;
        let (user, project) = self.views.as_ref()?.get(ix)?;
        Some((ix, user, project.as_ref()))
    }

    fn on_agent_confirmed(
        &mut self,
        _: &Entity<widgets::AgentPickerState>,
        event: &SelectEvent<SearchableVec<widgets::AgentPickerOption>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(value) = event;
        let Some(name) = value.clone() else {
            return;
        };
        self.state = self
            .state
            .clone()
            .apply(McpEvent::SelectAgent(Some(name.clone())));
        cx.emit(ShellStatus::SelectAgent(name));
        cx.notify();
    }

    fn toggle_scope(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(open) = self.expanded_scopes.get_mut(ix) {
            *open = !*open;
            cx.notify();
        }
    }

    fn render_cards(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let user_open = self.expanded_scopes[0];
        let project_open = self.expanded_scopes[1];
        let user_listener = cx.listener(|page, _, _, cx| page.toggle_scope(0, cx));
        let project_listener = cx.listener(|page, _, _, cx| page.toggle_scope(1, cx));
        let Some((_ix, user, project)) = self.selected_two_level_views() else {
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

        let has_hints = !user.registration.hints.is_empty();
        let user_card = scope_card(cx, "user", "用户级", Some(user), user_open, user_listener);
        let project_card = scope_card(
            cx,
            "project",
            "项目级",
            project,
            project_open,
            project_listener,
        );

        div()
            .id("mcp-detail")
            .test_support()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p(px(16.))
            .child(
                v_flex()
                    .max_w(px(860.))
                    .gap_3()
                    .child(user_card)
                    .child(project_card)
                    .when(has_hints, |col| {
                        col.child(hints_block(cx, &user.registration))
                    }),
            )
            .into_any_element()
    }
}

fn wrapping_mono_row(cx: &App, label: &str, copy_id: SharedString, text: &str) -> AnyElement {
    let theme = cx.theme();
    let value = h_flex()
        .w_full()
        .min_w_0()
        .items_start()
        .justify_between()
        .gap_2()
        .child(
            div()
                .id(SharedString::from(format!("{copy_id}-value")))
                .test_support()
                .flex_1()
                .min_w_0()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(12.))
                .text_color(theme.foreground)
                .child(text.to_string()),
        )
        .child(
            div()
                .flex_shrink_0()
                .child(widgets::copy_button(copy_id, text.to_string())),
        );
    widgets::kv_row(cx, label, value)
}

fn scope_card_body(
    cx: &App,
    scope_id: &str,
    view: Option<&McpView>,
) -> (AnyElement, String, AnyElement) {
    let theme = cx.theme();
    let border = theme.border;
    let muted = theme.muted_foreground;
    if let Some(view) = view {
        let (variant, text) = status_pill(card_status(view));
        let pill = widgets::pill(cx, variant, text);
        let registration = &view.registration;
        let target = target_text(&registration.target);
        let summary = format!(
            "{} · {} · {}",
            format_label(registration.format),
            view.service_name,
            target
        );
        let reason = detail_reason(view).or_else(|| missing_cli_reason(view));
        let target_copy_id = SharedString::from(format!("mcp-{scope_id}-copy-target"));
        let body = v_flex()
            .w_full()
            .min_w_0()
            .gap_1()
            .px(px(14.))
            .pb(px(14.))
            .pt(px(8.))
            .border_t_1()
            .border_color(border)
            .child(widgets::kv_row(
                cx,
                "形态",
                div()
                    .min_w_0()
                    .child(format_label(registration.format))
                    .into_any_element(),
            ))
            .child(widgets::kv_row(
                cx,
                "服务",
                div()
                    .min_w_0()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(12.))
                    .child(view.service_name)
                    .into_any_element(),
            ))
            .child(wrapping_mono_row(cx, "落点", target_copy_id, &target))
            .child(widgets::kv_row(
                cx,
                "重复策略",
                div()
                    .min_w_0()
                    .child(duplicate_label(registration.duplicate))
                    .into_any_element(),
            ))
            .when_some(reason, |col, reason| {
                col.child(widgets::kv_row(
                    cx,
                    "说明",
                    div()
                        .id(SharedString::from(format!("mcp-{scope_id}-reason")))
                        .test_support()
                        .w_full()
                        .min_w_0()
                        .text_size(px(12.))
                        .text_color(muted)
                        .child(reason)
                        .into_any_element(),
                ))
            })
            .child(preview_content(cx, scope_id, registration))
            .into_any_element();
        (pill, summary, body)
    } else {
        let pill = widgets::pill(cx, PillVariant::Gray, "未选项目");
        let summary = "选择项目后可查看项目级 MCP 配置".to_string();
        let body = div()
            .px(px(14.))
            .py(px(10.))
            .border_t_1()
            .border_color(border)
            .text_size(px(12.))
            .text_color(muted)
            .child("选择项目后可查看项目级 MCP 配置")
            .into_any_element();
        (pill, summary, body)
    }
}

fn scope_card(
    cx: &App,
    scope_id: &str,
    title: &'static str,
    view: Option<&McpView>,
    is_open: bool,
    on_toggle: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let theme = cx.theme();
    let border = theme.border;
    let muted = theme.muted_foreground;
    let chevron = if is_open {
        Icon::new(IconName::ChevronDown).size_3()
    } else {
        Icon::new(IconName::ChevronRight).size_3()
    };
    let (pill, summary_text, body) = scope_card_body(cx, scope_id, view);

    let header = h_flex()
        .id(SharedString::from(format!("mcp-{scope_id}-header")))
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
                        .child(title),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .text_color(muted)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(summary_text),
                ),
        )
        .child(div().flex_shrink_0().child(pill));

    div()
        .id(SharedString::from(format!("mcp-{scope_id}-card")))
        .test_support()
        .rounded(px(6.))
        .border_1()
        .border_color(border)
        .bg(theme.background)
        .child(Collapsible::new().open(is_open).child(header).content(body))
        .into_any_element()
}

fn preview_content(cx: &App, scope_id: &str, registration: &McpRegistration) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let snippet_copy_id = SharedString::from(format!("mcp-{scope_id}-copy-snippet"));
    match (&registration.entry_text, &registration.manual) {
        (Some(text), _) => v_flex()
            .w_full()
            .min_w_0()
            .gap_1p5()
            .pt(px(6.))
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted)
                            .child("配置片段"),
                    )
                    .child(widgets::copy_button(snippet_copy_id, text.clone())),
            )
            .child(widgets::mono_text_lines(cx, text))
            .into_any_element(),
        (None, Some(manual)) => v_flex()
            .w_full()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .py(px(6.))
                    .text_size(px(12.5))
                    .text_color(muted)
                    .child("注册表登记，需在 Claude Code 内核对或使用以下手工命令："),
            )
            .child(wrapping_mono_row(
                cx,
                "登记",
                SharedString::from(format!("mcp-{scope_id}-copy-register")),
                &manual.register,
            ))
            .child(wrapping_mono_row(
                cx,
                "移除",
                SharedString::from(format!("mcp-{scope_id}-copy-remove")),
                &manual.remove,
            ))
            .into_any_element(),
        (None, None) => div()
            .id(SharedString::from(format!(
                "mcp-{scope_id}-snippet-missing"
            )))
            .test_support()
            .w_full()
            .pt(px(6.))
            .text_size(px(12.))
            .text_color(muted)
            .child("未找到 Forge CLI，无法生成配置片段")
            .into_any_element(),
    }
}

fn hints_block(cx: &App, registration: &McpRegistration) -> AnyElement {
    widgets::section_block(
        cx,
        "安装提示",
        count_text(cx, Some(format!("{} 条", registration.hints.len()))).into_any_element(),
        v_flex()
            .px(px(14.))
            .py(px(8.))
            .gap_1p5()
            .children(
                registration
                    .hints
                    .iter()
                    .map(|hint| div().text_size(px(12.5)).child((*hint).to_string())),
            )
            .into_any_element(),
    )
    .into_any_element()
}

impl Render for McpPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let count = "用户级与项目级".to_string();
        let cards = self.render_cards(cx);
        let picker = widgets::agent_picker(
            cx,
            &self.agent_picker,
            "mcp-agent-picker",
            widgets::AgentPickerVariant::Full,
        );
        let header = widgets::page_header(cx, "MCP", &count, picker);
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
    use std::fs;
    use std::path::PathBuf;

    use forge_agents::views::{McpManualCommands, McpRegisteredEntry, McpRegistration};
    use forge_agents::{DuplicatePolicy, ViewStatus};

    use super::*;
    use catalog::MergeInput;

    fn registration(format: McpFormat) -> McpRegistration {
        McpRegistration {
            format,
            target: McpTarget::File(PathBuf::from("C:\\agents\\config.json")),
            duplicate: DuplicatePolicy::Skip,
            entry_text: None,
            manual: None,
            hints: Vec::new(),
        }
    }

    fn registered() -> McpRegistered {
        McpRegistered::Registered(McpRegisteredEntry {
            command: None,
            forge_home: None,
        })
    }

    fn stale() -> McpRegistered {
        McpRegistered::Stale(McpRegisteredEntry {
            command: Some("/old/bin/forge".to_string()),
            forge_home: None,
        })
    }

    fn view(format: McpFormat, registered: Result<McpRegistered, String>) -> McpView {
        McpView {
            service_name: "forge",
            display_name: "Forge MCP",
            description: "Forge Studio MCP 服务",
            scope: Scope::User,
            command: Some("forge mcp serve".to_string()),
            registration: registration(format),
            registered,
            status: ViewStatus::Ready,
        }
    }

    fn initial_state() -> McpState {
        let views = vec![
            (view(McpFormat::JsonEntry, Ok(registered())), None),
            (view(McpFormat::Toml, Ok(McpRegistered::Absent)), None),
            (
                view(McpFormat::Registry, Ok(McpRegistered::RegistryForm)),
                None,
            ),
        ];
        McpState::merged(MergeInput::Effective, &views)
    }

    #[test]
    fn initial_state_selects_first_agent() {
        let state = initial_state();
        assert_eq!(state.selected, Some(state.agents[0].display_name));
        assert_eq!(state.agents.len(), 3);
    }

    #[test]
    fn select_agent_updates_selected_display_name() {
        let state = initial_state();
        let selected = state
            .agents
            .get(1)
            .expect("agent card")
            .display_name
            .to_string();
        let state = state.apply(McpEvent::SelectAgent(Some(selected)));
        assert_eq!(state.selected, Some(state.agents[1].display_name));
    }

    #[test]
    fn select_agent_none_clears_selection() {
        let name = initial_state().agents[0].display_name.to_string();
        let state = initial_state().apply(McpEvent::SelectAgent(Some(name)));
        assert_eq!(state.selected, Some(initial_state().agents[0].display_name));
        let state = state.apply(McpEvent::SelectAgent(None));
        assert_eq!(state.selected, None);
    }

    #[test]
    fn select_agent_unknown_name_is_rejected() {
        let state =
            initial_state().apply(McpEvent::SelectAgent(Some("不存在的 Agent".to_string())));
        assert_eq!(state.selected, None);
    }

    #[test]
    fn state_is_cloneable_and_comparable() {
        let state = initial_state();
        let clone = state.clone();
        assert_eq!(state, clone);
        let name = clone.agents[1].display_name.to_string();
        let changed = clone.apply(McpEvent::SelectAgent(Some(name)));
        assert_ne!(state, changed);
    }

    #[test]
    fn status_maps_registered_read_to_ready() {
        assert_eq!(
            card_status(&view(McpFormat::JsonEntry, Ok(registered()))),
            McpStatus::Ready
        );
        assert_eq!(
            card_status(&view(McpFormat::JsonEntry, Ok(McpRegistered::Absent))),
            McpStatus::Absent
        );
        assert_eq!(
            card_status(&view(McpFormat::Registry, Ok(McpRegistered::RegistryForm))),
            McpStatus::RegistryForm
        );
        assert_eq!(
            card_status(&view(McpFormat::JsonEntry, Ok(stale()))),
            McpStatus::Stale
        );
        assert_eq!(
            status_pill(McpStatus::Stale),
            (PillVariant::Amber, "待更新")
        );
    }

    #[test]
    fn status_maps_read_and_parse_failures_to_invalid() {
        assert_eq!(
            card_status(&view(
                McpFormat::Toml,
                Ok(McpRegistered::Invalid("config.toml: 无法解析".to_string()))
            )),
            McpStatus::Invalid
        );
        assert_eq!(
            card_status(&view(
                McpFormat::Toml,
                Err("config.toml: 无法读取".to_string())
            )),
            McpStatus::Invalid
        );
    }

    #[test]
    fn unavailable_status_maps_to_unavailable() {
        let mut unavailable = view(McpFormat::Toml, Ok(McpRegistered::Absent));
        unavailable.status = ViewStatus::Unavailable("config.toml: 无法读取".to_string());
        assert_eq!(card_status(&unavailable), McpStatus::Unavailable);
    }

    #[test]
    fn detail_reason_prefers_view_status_then_registration_read() {
        let mut unavailable = view(McpFormat::Toml, Ok(McpRegistered::Absent));
        unavailable.status = ViewStatus::Unavailable("config.toml: 无法读取".to_string());
        assert_eq!(
            detail_reason(&unavailable),
            Some("config.toml: 无法读取".to_string())
        );
        assert_eq!(
            detail_reason(&view(
                McpFormat::Toml,
                Ok(McpRegistered::Invalid("config.toml: 无法解析".to_string()))
            )),
            Some("config.toml: 无法解析".to_string())
        );
        assert_eq!(
            detail_reason(&view(
                McpFormat::Toml,
                Err("config.toml: 无法读取".to_string())
            )),
            Some("config.toml: 无法读取".to_string())
        );
        assert_eq!(
            detail_reason(&view(McpFormat::Toml, Ok(McpRegistered::Absent))),
            None
        );
        assert_eq!(
            detail_reason(&view(McpFormat::Toml, Ok(stale()))),
            Some("已登记但内容过期：登记的 command 为 /old/bin/forge".to_string())
        );
        assert_eq!(
            detail_reason(&view(
                McpFormat::Toml,
                Ok(McpRegistered::Stale(McpRegisteredEntry {
                    command: Some("/bin/forge".to_string()),
                    forge_home: Some("/old/root".to_string()),
                }))
            )),
            Some(
                "已登记但内容过期：登记的 command 为 /bin/forge，FORGE_HOME 为 /old/root"
                    .to_string()
            )
        );
        assert_eq!(
            detail_reason(&view(McpFormat::JsonEntry, Ok(registered()))),
            None
        );
    }

    #[test]
    fn missing_cli_reason_lists_registered_facts_only_without_snippet() {
        let mut missing = view(McpFormat::JsonEntry, Ok(stale()));
        missing.registered = Ok(McpRegistered::Registered(McpRegisteredEntry {
            command: Some("/old/bin/forge".to_string()),
            forge_home: Some("/old/home".to_string()),
        }));
        assert_eq!(
            missing_cli_reason(&missing),
            Some("登记的 command 为 /old/bin/forge，FORGE_HOME 为 /old/home".to_string())
        );

        let mut current = missing.clone();
        current.registration.entry_text = Some("{}".to_string());
        assert_eq!(missing_cli_reason(&current), None);

        let mut absent = missing.clone();
        absent.registered = Ok(McpRegistered::Absent);
        assert_eq!(missing_cli_reason(&absent), None);
    }

    #[test]
    fn status_pill_covers_every_variant() {
        let (variant_ready, ready_text) = status_pill(McpStatus::Ready);
        assert_eq!(variant_ready, PillVariant::Green);
        assert_eq!(ready_text, "已登记");
        assert_eq!(status_pill(McpStatus::Registered).1, "已登记");
        assert_eq!(
            status_pill(McpStatus::Absent),
            (PillVariant::Default, "未登记")
        );
        assert_eq!(
            status_pill(McpStatus::RegistryForm),
            (PillVariant::Default, "注册表登记")
        );
        assert_eq!(
            status_pill(McpStatus::Invalid),
            (PillVariant::Red, "配置无效")
        );
        assert_eq!(
            status_pill(McpStatus::Unavailable),
            (PillVariant::Amber, "不可用")
        );
    }

    #[test]
    fn duplicate_labels_describe_existing_key_handling() {
        assert_eq!(duplicate_label(DuplicatePolicy::Skip), "同名键已存在时跳过");
        assert_eq!(
            duplicate_label(DuplicatePolicy::Overwrite),
            "同名键已存在时覆盖"
        );
    }

    #[test]
    fn target_text_is_path_for_file_and_note_for_registry() {
        assert_eq!(
            target_text(&McpTarget::File(PathBuf::from("C:\\agents\\config.json"))),
            "C:\\agents\\config.json"
        );
        assert_eq!(
            target_text(&McpTarget::Registry("注册表说明".to_string())),
            "注册表说明"
        );
    }

    #[test]
    fn format_labels_follow_view_format() {
        assert_eq!(format_label(McpFormat::Registry), "注册表");
        assert_eq!(format_label(McpFormat::JsonEntry), "JSON 条目");
        assert_eq!(
            format_label(McpFormat::JsonEntryWithEagerTools),
            "JSON 条目（含 eager 清单）"
        );
        assert_eq!(format_label(McpFormat::Toml), "TOML 表");
    }

    #[test]
    fn cards_carry_format_label_and_status_from_view() {
        let card = agent_card(
            "显示名",
            &view(McpFormat::Toml, Ok(McpRegistered::Absent)),
            false,
        );
        assert_eq!(card.display_name, "显示名");
        assert_eq!(card.format_label, "TOML 表");
        assert_eq!(card.status, McpStatus::Absent);
    }

    #[test]
    fn registry_form_carries_manual_commands() {
        let registration = McpRegistration {
            manual: Some(McpManualCommands {
                register: "claude mcp add".to_string(),
                remove: "claude mcp remove".to_string(),
            }),
            ..registration(McpFormat::Registry)
        };
        let registered = McpView {
            registration,
            ..view(McpFormat::Registry, Ok(McpRegistered::RegistryForm))
        };
        let card = agent_card("Claude Code", &registered, false);
        assert_eq!(card.status, McpStatus::RegistryForm);
    }

    #[test]
    fn initial_state_zips_agent_names_with_views_in_order() {
        let names = catalog::agent_display_names();
        let views: Vec<_> = (0..names.len())
            .map(|_ix| (view(McpFormat::JsonEntry, Ok(registered())), None))
            .collect();
        let state = McpState::merged(MergeInput::Effective, &views);
        let card_names: Vec<&str> = state.agents.iter().map(|card| card.display_name).collect();
        assert_eq!(card_names, names);
    }

    #[test]
    fn effective_view_prefers_registered_project_level() {
        let views = vec![(
            view(McpFormat::Toml, Ok(McpRegistered::Absent)),
            Some(view(McpFormat::JsonEntry, Ok(registered()))),
        )];
        let state = McpState::merged(MergeInput::Effective, &views);
        let card = &state.agents[0];
        assert!(!card.user_only, "项目级已装时不渲染用户级徽标");
        assert_eq!(card.status, McpStatus::Ready, "徽标取项目级那份的状态");
        assert_eq!(card.format_label, "JSON 条目", "预览取项目级那份的形态");
    }

    #[test]
    fn effective_view_falls_back_to_user_level_when_project_absent() {
        let views = vec![(
            view(McpFormat::Registry, Ok(McpRegistered::RegistryForm)),
            Some(view(McpFormat::Toml, Ok(McpRegistered::Absent))),
        )];
        let state = McpState::merged(MergeInput::Effective, &views);
        let card = &state.agents[0];
        assert!(!card.user_only);
        assert_eq!(card.format_label, "注册表");
    }

    #[test]
    fn project_level_view_shows_user_badge_when_user_registered_project_absent() {
        let views = vec![(
            view(McpFormat::JsonEntry, Ok(registered())),
            Some(view(McpFormat::Toml, Ok(McpRegistered::Absent))),
        )];
        let state = McpState::merged(MergeInput::ProjectLevel, &views);
        let card = &state.agents[0];
        assert!(card.user_only, "项目级未装、用户级已装应渲染「用户级」徽标");
        assert_eq!(agent_badge(card), AgentBadge::User);
    }

    #[test]
    fn project_level_view_shows_missing_when_neither_level_registered() {
        let views = vec![(
            view(McpFormat::JsonEntry, Ok(McpRegistered::Absent)),
            Some(view(McpFormat::Toml, Ok(McpRegistered::Absent))),
        )];
        let state = McpState::merged(MergeInput::ProjectLevel, &views);
        let card = &state.agents[0];
        assert!(!card.user_only);
        assert_eq!(
            agent_badge(card),
            AgentBadge::Pill(PillVariant::Default, "未登记")
        );
    }

    #[test]
    fn project_level_view_displays_project_level_manual_commands() {
        let manual = McpRegistration {
            manual: Some(McpManualCommands {
                register: "claude mcp add --scope project".to_string(),
                remove: "claude mcp remove --scope project".to_string(),
            }),
            ..registration(McpFormat::Registry)
        };
        let views = vec![(
            view(McpFormat::Registry, Ok(McpRegistered::RegistryForm)),
            Some(McpView {
                registration: manual,
                ..view(McpFormat::Registry, Ok(McpRegistered::RegistryForm))
            }),
        )];
        let state = McpState::merged(MergeInput::ProjectLevel, &views);
        let card = &state.agents[0];
        assert!(!card.user_only);
        assert_eq!(
            card.format_label, "注册表",
            "项目级口径预览取项目级那份的 registration"
        );
    }

    #[test]
    fn user_level_view_ignores_project_level() {
        let views = vec![(
            view(McpFormat::Toml, Ok(McpRegistered::Absent)),
            Some(view(McpFormat::JsonEntry, Ok(registered()))),
        )];
        let state = McpState::merged(MergeInput::UserLevel, &views);
        let card = &state.agents[0];
        assert!(!card.user_only);
        assert_eq!(
            card.status,
            McpStatus::Absent,
            "用户级口径如实显示用户级那份"
        );
        assert_eq!(card.format_label, "TOML 表");
    }

    #[test]
    fn displayed_view_selects_level_by_input_and_installation() {
        let user = view(McpFormat::Toml, Ok(McpRegistered::Absent));
        let project = view(McpFormat::JsonEntry, Ok(registered()));
        let absent_project = view(
            McpFormat::JsonEntryWithEagerTools,
            Ok(McpRegistered::Absent),
        );
        assert_eq!(
            displayed_view(MergeInput::UserLevel, &user, Some(&project))
                .registration
                .format,
            McpFormat::Toml,
            "用户级口径恒显用户级那份"
        );
        assert_eq!(
            displayed_view(MergeInput::ProjectLevel, &user, Some(&project))
                .registration
                .format,
            McpFormat::JsonEntry,
            "项目级口径恒显项目级那份"
        );
        assert_eq!(
            displayed_view(MergeInput::Effective, &user, Some(&project))
                .registration
                .format,
            McpFormat::JsonEntry,
            "生效口径项目级已装取项目级"
        );
        assert_eq!(
            displayed_view(MergeInput::Effective, &user, Some(&absent_project))
                .registration
                .format,
            McpFormat::Toml,
            "生效口径项目级未装回落用户级"
        );
        assert_eq!(
            displayed_view(MergeInput::ProjectLevel, &user, None)
                .registration
                .format,
            McpFormat::Toml,
            "无项目根回落用户级那份"
        );
    }

    #[test]
    fn badge_element_renders_user_badge_and_pill_variants() {
        let user_card = McpAgentCard {
            display_name: "Claude Code",
            format_label: "注册表",
            status: McpStatus::Absent,
            user_only: true,
        };
        assert_eq!(agent_badge(&user_card), AgentBadge::User);
        let pill_card = McpAgentCard {
            user_only: false,
            status: McpStatus::Ready,
            ..user_card
        };
        assert_eq!(
            agent_badge(&pill_card),
            AgentBadge::Pill(PillVariant::Green, "已登记")
        );
    }

    #[test]
    fn selected_index_resolves_selection_position() {
        let state = initial_state();
        assert_eq!(state.selected_index(), Some(0));
        let name = state.agents[2].display_name.to_string();
        let state = state.apply(McpEvent::SelectAgent(Some(name)));
        assert_eq!(state.selected_index(), Some(2));
        assert_eq!(
            state
                .clone()
                .apply(McpEvent::SelectAgent(None))
                .selected_index(),
            None
        );
    }

    #[test]
    fn status_variants_are_copy_and_comparable() {
        assert_ne!(McpStatus::Ready, McpStatus::Registered);
        assert_ne!(McpStatus::Absent, McpStatus::Invalid);
        assert_ne!(McpStatus::Unavailable, McpStatus::Invalid);
        assert_eq!(McpStatus::RegistryForm, McpStatus::RegistryForm);
    }

    #[test]
    fn forge_ui_never_imports_view_shape_types_from_install() {
        fn rust_sources(dir: &Path) -> Vec<PathBuf> {
            fs::read_dir(dir)
                .expect("src 目录可读")
                .flatten()
                .map(|entry| entry.path())
                .flat_map(|path| {
                    if path.is_dir() {
                        rust_sources(&path)
                    } else if path.extension().is_some_and(|ext| ext == "rs") {
                        vec![path]
                    } else {
                        Vec::new()
                    }
                })
                .collect()
        }
        fn imports_install_view_shapes(path: &Path) -> bool {
            let text = fs::read_to_string(path).expect("源码可读");
            text.lines().any(|line| {
                line.trim_start().starts_with("use forge_agents::install") && line.contains("Mcp")
            })
        }
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
        let hits: Vec<PathBuf> = rust_sources(&src)
            .into_iter()
            .filter(|path| imports_install_view_shapes(path))
            .collect();
        assert!(
            hits.is_empty(),
            "forge-ui 源码只经 forge_agents::views 取视图，不得直引 install：{hits:?}"
        );
    }

    #[gpui_kit::test]
    fn render_tiles_user_and_project_cards_with_readonly_status_pills(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt as _;
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::apply_studio_theme(cx);
        });
        let mut user_view = view(McpFormat::Registry, Ok(McpRegistered::RegistryForm));
        user_view.registration.manual = Some(McpManualCommands {
            register: "claude mcp add --scope user forge -- /usr/local/bin/forge mcp serve"
                .to_string(),
            remove: "claude mcp remove --scope user forge".to_string(),
        });
        let project_view = view(McpFormat::JsonEntry, Ok(McpRegistered::Absent));
        let views = vec![(user_view, Some(project_view))];
        let mut state = McpState::merged(MergeInput::Effective, &views);
        state.agents.truncate(1);
        state.selected = state.agents.first().map(|card| card.display_name);
        let window = cx.add_window(|window, cx| {
            let agent_picker = widgets::build_agent_picker_state(
                catalog::agent_picker_options(),
                state.selected,
                window,
                cx,
            );
            let agent_events = cx.subscribe_in(&agent_picker, window, McpPage::on_agent_confirmed);
            McpPage {
                state,
                views: Some(views),
                agent_picker,
                expanded_scopes: [true, false],
                initial_agent: None,
                user_root: PathBuf::from("/tmp/user"),
                project_root: Some(PathBuf::from("/tmp/project")),
                _agent_events: agent_events,
            }
        });
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window
                    .find(gpui_kit::ElementId::from("mcp-user-card"))
                    .visible(),
                "应平铺用户级卡片"
            );
            assert!(
                window
                    .find(gpui_kit::ElementId::from("mcp-project-card"))
                    .visible(),
                "应平铺项目级卡片"
            );
            assert!(
                window
                    .within(gpui_kit::ElementId::from("mcp-user-card"))
                    .try_find(gpui_kit::ElementId::from("tag-注册表登记"))
                    .expect("用户级卡片应展示只读状态胶囊「注册表登记」")
                    .visible(),
                "用户级卡片只读状态胶囊「注册表登记」应可见"
            );
            assert!(
                window
                    .within(gpui_kit::ElementId::from("mcp-project-card"))
                    .try_find(gpui_kit::ElementId::from("tag-未登记"))
                    .expect("项目级卡片应展示只读状态胶囊「未登记」")
                    .visible(),
                "项目级卡片只读状态胶囊「未登记」应可见"
            );
            assert!(
                window
                    .find(gpui_kit::ElementId::from("mcp-user-copy-register-value"))
                    .visible(),
                "展开态手工登记命令应完整可见且支持换行不裁切"
            );
        })
        .expect("渲染 McpPage");
    }
}
