use std::path::{Path, PathBuf};

use forge_agents::views::{McpRegistered, McpRegistration, McpTarget};
use forge_agents::{DuplicatePolicy, McpFormat, McpView, ViewStatus};
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, ElementId, Entity, EventEmitter,
    FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use crate::Studio;
use crate::catalog;
use crate::pages::{NavEvent, PageSeed};
use crate::widgets::{self, PillVariant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpStatus {
    Ready,
    Registered,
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
        Ok(McpRegistered::Registered) => McpStatus::Ready,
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
        _ => None,
    }
}

#[must_use]
pub fn agent_card(display_name: &'static str, view: &McpView) -> McpAgentCard {
    McpAgentCard {
        display_name,
        format_label: format_label(view.registration.format),
        status: card_status(view),
    }
}

impl McpState {
    #[must_use]
    pub fn initial(views: &[McpView]) -> Self {
        let agents: Vec<_> = catalog::agent_display_names()
            .iter()
            .zip(views)
            .map(|(name, view)| agent_card(name, view))
            .collect();
        let selected = agents.first().map(|card| card.display_name);
        Self { selected, agents }
    }

    #[must_use]
    pub fn load(root: &Path) -> Self {
        let agent_count = catalog::agent_display_names().len();
        let views: Vec<McpView> = (0..agent_count)
            .map(|ix| catalog::mcp_view(ix, root))
            .collect();
        Self::initial(&views)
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
}

impl std::fmt::Debug for McpPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpPage")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<NavEvent> for McpPage {}

#[must_use]
pub fn user_root() -> PathBuf {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map_or_else(
            |_| std::env::current_dir().unwrap_or_default(),
            PathBuf::from,
        )
}

pub fn build(_window: &mut Window, cx: &mut Context<Studio>, _seed: &PageSeed) -> Entity<McpPage> {
    let root = user_root();
    let state = McpState::load(&root);
    cx.new(|_| McpPage { state })
}

fn section_block(
    cx: &App,
    title: &str,
    count: Option<String>,
    body: impl IntoElement,
) -> impl IntoElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    v_flex()
        .flex_shrink_0()
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius)
        .overflow_hidden()
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .px(px(14.))
                .py(px(8.))
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.to_string()),
                )
                .when_some(count, |row, count| {
                    row.child(div().text_size(px(11.5)).text_color(muted).child(count))
                }),
        )
        .child(body)
}

fn kv_row(cx: &App, key: &str, value: impl IntoElement) -> impl IntoElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    h_flex()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .w(px(84.))
                .flex_shrink_0()
                .self_stretch()
                .px(px(10.))
                .py(px(6.))
                .text_size(px(12.))
                .text_color(muted)
                .child(key.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px(px(10.))
                .py(px(6.))
                .text_size(px(12.5))
                .child(value),
        )
}

fn mono_value(cx: &App, text: &str) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .font_family(theme.mono_font_family.clone())
        .text_size(px(11.5))
        .child(text.to_string())
}

fn copy_button(id: impl Into<ElementId>, text: String) -> impl IntoElement {
    Button::new(id)
        .small()
        .label("复制")
        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
}

fn command_row(cx: &App, label: &str, id: impl Into<ElementId>, command: &str) -> impl IntoElement {
    let theme = cx.theme();
    h_flex()
        .items_center()
        .gap_2()
        .px(px(14.))
        .py(px(8.))
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(11.5))
                .text_color(theme.muted_foreground)
                .child(label.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(12.))
                .child(command.to_string()),
        )
        .child(copy_button(id, command.to_string()))
}

impl McpPage {
    fn selected_view(&self, root: &Path) -> Option<(usize, McpView)> {
        let ix = self.state.selected_index()?;
        Some((ix, catalog::mcp_view(ix, root)))
    }

    fn render_agent_list(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let hover_bg = theme.secondary_hover;
        let active_bg = theme.secondary_active;
        let selected = self.state.selected;
        v_flex()
            .w(px(285.))
            .flex_shrink_0()
            .self_stretch()
            .id("mcp-agent-list")
            .overflow_y_scroll()
            .py(px(6.))
            .px(px(6.))
            .children(self.state.agents.iter().enumerate().map(|(ix, card)| {
                let name = card.display_name;
                let is_active = selected == Some(name);
                let (variant, text) = status_pill(card.status);
                let format_label = card.format_label;
                div()
                    .id(SharedString::from(format!("mcp-agent-{ix}")))
                    .flex_shrink_0()
                    .px(px(12.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(theme.border)
                    .when(is_active, |card| card.bg(active_bg))
                    .when(!is_active, |card| card.hover(|card| card.bg(hover_bg)))
                    .on_click(cx.listener(move |page, _, _, cx| {
                        page.state = page
                            .state
                            .clone()
                            .apply(McpEvent::SelectAgent(Some(name.to_string())));
                        cx.notify();
                    }))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(muted)
                            .text_ellipsis()
                            .child(format_label),
                    )
                    .child(h_flex().mt_1().child(widgets::pill(cx, variant, text)))
            }))
    }

    fn render_detail(&mut self, root: &Path, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let border = theme.border;
        let Some((ix, view)) = self.selected_view(root) else {
            return div()
                .flex_1()
                .items_center()
                .justify_center()
                .text_size(px(12.5))
                .text_color(muted)
                .child("未选择 Agent")
                .into_any_element();
        };
        let name = self.state.agents[ix].display_name;
        let (status_variant, status_text) = status_pill(card_status(&view));

        let head = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .flex_wrap()
            .px(px(16.))
            .py(px(10.))
            .border_b_1()
            .border_color(border)
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            )
            .child(h_flex().child(widgets::pill(cx, status_variant, status_text)));

        let description = description_block(cx, &view);

        let preview = preview_block(cx, &view.registration);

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
                    .id("mcp-detail")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(16.))
                    .child(
                        v_flex()
                            .max_w(px(660.))
                            .gap_3()
                            .child(description)
                            .child(preview)
                            .when(!view.registration.hints.is_empty(), |col| {
                                col.child(hints_block(cx, &view.registration))
                            }),
                    ),
            )
            .into_any_element()
    }
}

fn description_block(cx: &App, view: &McpView) -> AnyElement {
    let registration = &view.registration;
    let (variant, text) = status_pill(card_status(view));
    let reason = detail_reason(view);
    section_block(
        cx,
        "登记描述",
        None,
        v_flex()
            .child(kv_row(
                cx,
                "形态",
                div().child(format_label(registration.format)),
            ))
            .child(kv_row(
                cx,
                "落点",
                mono_value(cx, &target_text(&registration.target)),
            ))
            .child(kv_row(
                cx,
                "重复策略",
                div().child(duplicate_label(registration.duplicate)),
            ))
            .child(
                kv_row(
                    cx,
                    "状态",
                    h_flex()
                        .items_center()
                        .gap_2()
                        .flex_wrap()
                        .child(widgets::pill(cx, variant, text))
                        .when_some(reason, |row, reason| {
                            row.child(
                                div()
                                    .min_w_0()
                                    .text_size(px(11.5))
                                    .text_color(cx.theme().muted_foreground)
                                    .child(reason),
                            )
                        }),
                )
                .into_any_element(),
            )
            .into_any_element(),
    )
    .into_any_element()
}

fn preview_block(cx: &App, registration: &McpRegistration) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    section_block(
        cx,
        "条目预览",
        file_target_text(&registration.target),
        match &registration.entry_text {
            Some(text) => widgets::mono_text_lines(cx, text).into_any_element(),
            None => v_flex()
                .child(
                    div()
                        .px(px(14.))
                        .py(px(8.))
                        .text_size(px(12.5))
                        .text_color(muted)
                        .child("注册表登记，需在 Claude Code 内查看"),
                )
                .when_some(registration.manual.as_ref(), |col, manual| {
                    col.child(command_row(
                        cx,
                        "登记",
                        "mcp-copy-register",
                        &manual.register,
                    ))
                    .child(command_row(
                        cx,
                        "移除",
                        "mcp-copy-remove",
                        &manual.remove,
                    ))
                })
                .into_any_element(),
        },
    )
    .into_any_element()
}

fn hints_block(cx: &App, registration: &McpRegistration) -> AnyElement {
    section_block(
        cx,
        "安装提示",
        Some(format!("{} 条", registration.hints.len())),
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
        let root = user_root();
        let list = self.render_agent_list(cx);
        let detail = self.render_detail(&root, cx);
        let count = format!("{} 个 Agent", self.state.agents.len());
        let header = widgets::page_header(cx, "MCP", &count, div().into_any_element());
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(header)
            .child(h_flex().flex_1().min_h_0().child(list).child(detail))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use forge_agents::views::{McpManualCommands, McpRegistration};
    use forge_agents::{DuplicatePolicy, ViewStatus};

    use super::*;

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

    fn view(format: McpFormat, registered: Result<McpRegistered, String>) -> McpView {
        McpView {
            registration: registration(format),
            registered,
            status: ViewStatus::Ready,
        }
    }

    fn initial_state() -> McpState {
        let views = vec![
            view(McpFormat::JsonEntry, Ok(McpRegistered::Registered)),
            view(McpFormat::Toml, Ok(McpRegistered::Absent)),
            view(McpFormat::Registry, Ok(McpRegistered::RegistryForm)),
        ];
        McpState::initial(&views)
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
            card_status(&view(McpFormat::JsonEntry, Ok(McpRegistered::Registered))),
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
        let card = agent_card("显示名", &view(McpFormat::Toml, Ok(McpRegistered::Absent)));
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
            registered: Ok(McpRegistered::RegistryForm),
            status: ViewStatus::Ready,
        };
        let card = agent_card("Claude Code", &registered);
        assert_eq!(card.status, McpStatus::RegistryForm);
    }

    #[test]
    fn initial_state_zips_agent_names_with_views_in_order() {
        let names = catalog::agent_display_names();
        let views: Vec<McpView> = (0..names.len())
            .map(|_ix| view(McpFormat::JsonEntry, Ok(McpRegistered::Registered)))
            .collect();
        let state = McpState::initial(&views);
        let card_names: Vec<&str> = state.agents.iter().map(|card| card.display_name).collect();
        assert_eq!(card_names, names);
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
        fn scan(dir: &Path, hits: &mut Vec<PathBuf>) {
            for entry in fs::read_dir(dir).expect("src 目录可读").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    scan(&path, hits);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    let text = fs::read_to_string(&path).expect("源码可读");
                    let imports_install_view_shapes = text.lines().any(|line| {
                        line.trim_start().starts_with("use forge_agents::install")
                            && line.contains("Mcp")
                    });
                    if imports_install_view_shapes {
                        hits.push(path);
                    }
                }
            }
        }
        let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut hits = Vec::new();
        scan(&src, &mut hits);
        assert!(
            hits.is_empty(),
            "forge-ui 源码只经 forge_agents::views 取视图，不得直引 install：{hits:?}"
        );
    }
}
