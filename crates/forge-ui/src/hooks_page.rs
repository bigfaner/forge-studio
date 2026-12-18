use std::path::Path;

use forge_agents::{AGENTS, ViewStatus};
use gpui_kit::component::button::Button;
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{ActiveTheme as _, IndexPath, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, ElementId, Entity, EventEmitter,
    FontWeight, InteractiveElement as _, IntoElement, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, Window, div, px,
};

use crate::Studio;
use crate::catalog;
use crate::pages::PageSeed;
use crate::widgets::{self, MiniBadgeState, PillVariant};

type AgentSelectState = SelectState<Vec<&'static str>>;

#[derive(Clone, Debug, PartialEq)]
pub struct HookEntryCard {
    pub event_name: &'static str,
    pub matcher: Option<&'static str>,
    pub installed: Vec<Result<bool, String>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HooksState {
    pub selected_entry: Option<usize>,
    pub preview_agent_ix: usize,
    pub entries: Vec<HookEntryCard>,
    pub panel: widgets::FloatingPanelState,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HooksEvent {
    SelectEntry(usize),
    SetPreviewAgent(usize),
    TogglePanel,
    CollapsePanel,
    MovePanel { dx: f32, dy: f32 },
}

impl HooksState {
    #[must_use]
    pub fn initial(entries: Vec<HookEntryCard>) -> Self {
        Self {
            selected_entry: None,
            preview_agent_ix: 0,
            entries,
            panel: widgets::FloatingPanelState::docked(),
        }
    }

    #[must_use]
    pub fn apply(self, event: HooksEvent) -> Self {
        let mut state = self;
        match event {
            HooksEvent::SelectEntry(index) => state.selected_entry = Some(index),
            HooksEvent::SetPreviewAgent(index) => {
                state.preview_agent_ix = if index < AGENTS.len() { index } else { 0 };
            }
            HooksEvent::TogglePanel => state.panel.collapsed = !state.panel.collapsed,
            HooksEvent::CollapsePanel => state.panel.collapsed = true,
            HooksEvent::MovePanel { dx, dy } => {
                state.panel.dx = (state.panel.dx - dx).max(0.0);
                state.panel.dy = (state.panel.dy - dy).max(0.0);
            }
        }
        state
    }

    #[must_use]
    pub fn active_entry(&self) -> usize {
        self.selected_entry.unwrap_or(0)
    }
}

#[must_use]
pub fn entry_cards(root: &Path) -> Vec<HookEntryCard> {
    let views: Vec<forge_agents::HookView> = (0..AGENTS.len())
        .map(|agent_ix| catalog::hook_view(agent_ix, root))
        .collect();
    entry_cards_from(&views)
}

#[must_use]
fn entry_cards_from(views: &[forge_agents::HookView]) -> Vec<HookEntryCard> {
    let entry_count = views
        .iter()
        .map(|view| view.entries.len())
        .max()
        .unwrap_or(0);
    (0..entry_count)
        .map(|entry_ix| {
            let event_name = views
                .iter()
                .find_map(|view| {
                    view.entries
                        .get(entry_ix)
                        .map(|entry| entry.event_name)
                        .filter(|name| !name.is_empty())
                })
                .unwrap_or("—");
            let base = views.iter().find_map(|view| view.entries.get(entry_ix));
            HookEntryCard {
                event_name,
                matcher: base.and_then(|entry| entry.matcher),
                installed: views
                    .iter()
                    .map(|view| {
                        view.entries.get(entry_ix).map_or_else(
                            || Err("该 Agent 未定义此入口".to_string()),
                            |e| e.installed.clone(),
                        )
                    })
                    .collect(),
            }
        })
        .collect()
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
pub fn mini_badge_state(installed: &Result<bool, String>) -> MiniBadgeState {
    match installed {
        Ok(true) => MiniBadgeState::Synced,
        Ok(false) => MiniBadgeState::Default,
        Err(_) => MiniBadgeState::Warn,
    }
}

#[must_use]
pub fn matcher_text(matcher: Option<&str>) -> String {
    matcher.unwrap_or("—").to_string()
}

struct AgentHookBlock {
    display_name: &'static str,
    hooks_file: String,
    installed: Result<bool, String>,
    unavailable_reason: Option<String>,
    event_name: Option<&'static str>,
    matcher: Option<&'static str>,
    command: Option<String>,
    preview: Option<String>,
}

impl AgentHookBlock {
    fn unavailable(&self) -> bool {
        self.unavailable_reason.is_some()
    }
}

#[must_use]
fn agent_hook_block(agent_ix: usize, entry_ix: usize, root: &Path) -> AgentHookBlock {
    let view = catalog::hook_view(agent_ix, root);
    let entry = view.entries.get(entry_ix);
    AgentHookBlock {
        display_name: catalog::agent_display_names()
            .get(agent_ix)
            .copied()
            .unwrap_or(""),
        hooks_file: view.hooks_file.display().to_string(),
        installed: entry.map_or_else(
            || Err("该 Agent 未定义此入口".to_string()),
            |e| e.installed.clone(),
        ),
        unavailable_reason: match view.status {
            ViewStatus::Unavailable(reason) => Some(reason),
            ViewStatus::Ready => None,
        },
        event_name: entry.map(|e| e.event_name),
        matcher: entry.and_then(|e| e.matcher),
        command: entry.map(|e| e.command.clone()),
        preview: entry.map(|e| e.preview.clone()),
    }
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
    agent_select: Entity<AgentSelectState>,
    panel_ctl: widgets::FloatingPanelCtl,
    panel_drag: Option<(f32, f32)>,
    panel_moved: f32,
}

impl std::fmt::Debug for HooksPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HooksPage")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<crate::pages::NavEvent> for HooksPage {}

pub fn build(window: &mut Window, cx: &mut Context<Studio>, _seed: &PageSeed) -> Entity<HooksPage> {
    let entries = entry_cards(&catalog::user_root());
    cx.new(|cx| {
        let agent_names = catalog::agent_display_names();
        let agent_select =
            cx.new(|cx| SelectState::new(agent_names.clone(), Some(IndexPath::new(0)), window, cx));
        cx.subscribe_in(&agent_select, window, HooksPage::on_agent_confirmed)
            .detach();
        HooksPage {
            state: HooksState::initial(entries),
            agent_select,
            panel_ctl: widgets::FloatingPanelCtl::default(),
            panel_drag: None,
            panel_moved: 0.0,
        }
    })
}

impl HooksPage {
    #[must_use]
    pub fn state(&self) -> &HooksState {
        &self.state
    }

    fn hook_note_fields(&self, root: &Path) -> Vec<widgets::NoteField> {
        let view = catalog::hook_view(self.state.preview_agent_ix, root);
        view.entries
            .get(self.state.active_entry())
            .map_or_else(Vec::new, hook_note_fields)
    }

    fn panel_down_listener(&mut self, cx: &mut Context<Self>) -> AnyElement {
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
        let agent_name = catalog::agent_display_names()
            .get(self.state.preview_agent_ix)
            .copied()
            .unwrap_or("");
        let title = format!("说明 · {agent_name}");
        let fields = self.hook_note_fields(&catalog::user_root());
        div()
            .id("hooks-note-panel")
            .test_support()
            .child(div().id("hooks-note-header").test_support().child(
                widgets::floating_note_panel(
                    cx,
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
            self.state = self.state.clone().apply(HooksEvent::SetPreviewAgent(ix));
            cx.notify();
        }
    }
}

fn copy_button(id: impl Into<ElementId>, text: String) -> impl IntoElement {
    Button::new(id)
        .small()
        .label("复制")
        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
}

fn command_row(
    cx: &App,
    label: &str,
    id: impl Into<ElementId>,
    command: &str,
    amber: bool,
) -> AnyElement {
    let id = id.into();
    let theme = cx.theme();
    let amber_text = crate::soft_amber().text;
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
                .id(id.clone())
                .flex_1()
                .min_w_0()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(12.))
                .when(amber, |row| row.text_color(amber_text))
                .child(command.to_string()),
        )
        .child(copy_button(id, command.to_string()))
        .into_any_element()
}

fn kv_value(cx: &App, text: &str, amber: bool) -> AnyElement {
    let theme = cx.theme();
    let amber_text = crate::soft_amber().text;
    div()
        .flex_1()
        .min_w_0()
        .font_family(theme.mono_font_family.clone())
        .text_size(px(12.))
        .when(amber, |row| row.text_color(amber_text))
        .child(text.to_string())
        .into_any_element()
}

fn kv_row(cx: &App, key: &str, value: AnyElement) -> AnyElement {
    let theme = cx.theme();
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
                .text_color(theme.muted_foreground)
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
        .into_any_element()
}

fn section_block(
    cx: &App,
    title: &str,
    tools: impl IntoElement,
    body: impl IntoElement,
) -> impl IntoElement {
    let theme = cx.theme();
    v_flex()
        .flex_shrink_0()
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius)
        .overflow_hidden()
        .child(
            h_flex()
                .items_center()
                .justify_between()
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
                .child(tools),
        )
        .child(body)
}

impl HooksPage {
    fn render_entry_list(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let hover_bg = theme.secondary_hover;
        let active_bg = theme.secondary_active;
        let active = self.state.active_entry();
        let agent_names = catalog::agent_display_names();
        v_flex()
            .id("hooks-entry-list")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .py(px(6.))
            .px(px(6.))
            .border_r_1()
            .border_color(theme.border)
            .children(self.state.entries.iter().enumerate().map(|(ix, card)| {
                let badges: Vec<_> = card
                    .installed
                    .iter()
                    .enumerate()
                    .map(|(agent_ix, installed)| {
                        widgets::mini_badge(
                            cx,
                            mini_badge_state(installed),
                            agent_names.get(agent_ix).copied().unwrap_or(""),
                        )
                    })
                    .collect();
                let matcher = card.matcher.map(ToString::to_string);
                v_flex()
                    .id(SharedString::from(format!("hooks-entry-{ix}")))
                    .test_support()
                    .flex_shrink_0()
                    .px(px(12.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(theme.border)
                    .when(ix == active, |row| row.bg(active_bg))
                    .when(ix != active, |row| row.hover(|row| row.bg(hover_bg)))
                    .on_click(cx.listener(move |page, _, _, cx| {
                        page.state = page.state.clone().apply(HooksEvent::SelectEntry(ix));
                        cx.notify();
                    }))
                    .child(
                        div()
                            .font_family(theme.mono_font_family.clone())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(13.))
                            .child(card.event_name),
                    )
                    .when_some(matcher.clone(), |row, matcher| {
                        row.child(
                            div()
                                .text_size(px(12.))
                                .text_color(muted)
                                .text_ellipsis()
                                .child(matcher),
                        )
                    })
                    .child(h_flex().flex_wrap().gap_1().mt_1().children(badges))
            }))
    }

    fn render_agent_blocks(
        entry_ix: usize,
        root: &Path,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let border = theme.border;
        (0..AGENTS.len())
            .map(|agent_ix| {
                let block = agent_hook_block(agent_ix, entry_ix, root);
                let (variant, pill_text) = hook_status_pill(&block.installed, block.unavailable());
                let amber = block.unavailable() || block.installed.is_err();
                let reason = block
                    .unavailable_reason
                    .clone()
                    .or_else(|| block.installed.as_ref().err().cloned());
                let command_id = SharedString::from(format!("hooks-copy-command-{agent_ix}"));
                let event_value = block
                    .event_name
                    .map_or_else(|| "—".to_string(), ToString::to_string);
                let matcher_value = matcher_text(block.matcher);
                let head = h_flex()
                    .items_center()
                    .justify_between()
                    .px(px(16.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(block.display_name),
                            )
                            .child(h_flex().child(widgets::pill(cx, variant, pill_text))),
                    );
                let reason_line = reason.map(|reason| {
                    div()
                        .px(px(16.))
                        .py(px(6.))
                        .text_size(px(11.5))
                        .text_color(muted)
                        .child(reason)
                });
                let file_row = div()
                    .id(SharedString::from(format!("hooks-file-{agent_ix}")))
                    .px(px(16.))
                    .py(px(8.))
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child(block.hooks_file.clone());
                let body =
                    v_flex()
                        .child(file_row)
                        .children(reason_line)
                        .child(kv_row(cx, "事件", kv_value(cx, &event_value, amber)))
                        .child(kv_row(cx, "匹配器", kv_value(cx, &matcher_value, amber)))
                        .children(block.command.clone().map(|command| {
                            command_row(cx, "执行命令", command_id, &command, amber)
                        }));
                div()
                    .id(SharedString::from(format!("hooks-agent-block-{agent_ix}")))
                    .test_support()
                    .child(
                        v_flex()
                            .flex_shrink_0()
                            .border_1()
                            .border_color(border)
                            .rounded(theme.radius)
                            .overflow_hidden()
                            .child(head)
                            .child(body),
                    )
                    .into_any_element()
            })
            .collect()
    }

    fn render_preview(
        &mut self,
        entry_ix: usize,
        root: &Path,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let exe_located = catalog::forge_exe_located();
        let block = agent_hook_block(self.state.preview_agent_ix, entry_ix, root);
        let tools = h_flex()
            .items_center()
            .gap_2()
            .child(
                Select::new(&self.agent_select)
                    .id("hooks-preview-agent")
                    .small(),
            )
            .child(
                div()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(11.5))
                    .text_color(muted)
                    .child(block.hooks_file.clone()),
            )
            .when(!exe_located, |row| {
                row.child(h_flex().child(widgets::pill(cx, PillVariant::Amber, "exe 未定位")))
            })
            .children(
                block
                    .preview
                    .clone()
                    .map(|preview| copy_button("hooks-copy-preview", preview)),
            );
        let body = v_flex()
            .when(!exe_located, |col| {
                col.child(
                    div()
                        .id("hooks-exe-note")
                        .px(px(14.))
                        .py(px(8.))
                        .text_size(px(12.))
                        .text_color(muted)
                        .child("未在本机定位到 forge 可执行文件，片段以占位路径展示"),
                )
            })
            .children(
                block
                    .preview
                    .clone()
                    .map(|preview| widgets::mono_text_lines(cx, &preview).into_any_element()),
            );
        section_block(cx, "JSON 配置片段预览", tools, body).into_any_element()
    }

    fn render_detail(&mut self, root: &Path, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let entry_ix = self.state.active_entry();
        let blocks = Self::render_agent_blocks(entry_ix, root, cx);
        let preview = self.render_preview(entry_ix, root, cx);
        div()
            .id("hooks-detail")
            .test_support()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_y_scroll()
            .p(px(16.))
            .child(v_flex().gap_3().children(blocks).child(preview))
    }
}

impl Render for HooksPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let root = catalog::user_root();
        let count = format!("{} 项入口", self.state.entries.len());
        let list = self.render_entry_list(cx);
        let detail = self.render_detail(&root, cx);
        let panel =
            (!self.hook_note_fields(&root).is_empty()).then(|| self.panel_down_listener(cx));
        let header = widgets::page_header(cx, "Hooks", &count, div().into_any_element());
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(theme.background)
            .child(header)
            .child(
                div().relative().flex_1().min_h_0().child(
                    h_resizable("hooks-split")
                        .child(
                            resizable_panel()
                                .size(px(240.))
                                .flex_none()
                                .self_stretch()
                                .child(list),
                        )
                        .child(
                            resizable_panel()
                                .size(px(860.))
                                .size_range(px(500.)..px(f32::MAX))
                                .self_stretch()
                                .child(detail),
                        ),
                ),
            )
            .children(panel)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn card(event_name: &'static str) -> HookEntryCard {
        HookEntryCard {
            event_name,
            matcher: None,
            installed: vec![Ok(false)],
        }
    }

    #[test]
    fn initial_has_no_selected_entry_and_docked_panel() {
        let state = HooksState::initial(vec![card("PreToolUse")]);
        assert_eq!(state.selected_entry, None);
        assert_eq!(state.preview_agent_ix, 0);
        assert_eq!(state.entries.len(), 1);
        assert_eq!(state.panel, widgets::FloatingPanelState::docked());
    }

    #[test]
    fn select_entry_records_index() {
        let state = HooksState::initial(vec![card("a"), card("b")]);
        let state = state.apply(HooksEvent::SelectEntry(1));
        assert_eq!(state.selected_entry, Some(1));
        let state = state.apply(HooksEvent::SelectEntry(0));
        assert_eq!(state.selected_entry, Some(0));
    }

    #[test]
    fn active_entry_falls_back_to_first_entry() {
        let state = HooksState::initial(vec![card("a"), card("b")]);
        assert_eq!(state.active_entry(), 0);
        let state = state.apply(HooksEvent::SelectEntry(1));
        assert_eq!(state.active_entry(), 1);
    }

    #[test]
    fn set_preview_agent_records_index() {
        let state = HooksState::initial(vec![]).apply(HooksEvent::SetPreviewAgent(2));
        assert_eq!(state.preview_agent_ix, 2);
    }

    #[test]
    fn set_preview_agent_beyond_agents_falls_back_to_zero() {
        let state = HooksState::initial(vec![]).apply(HooksEvent::SetPreviewAgent(AGENTS.len()));
        assert_eq!(state.preview_agent_ix, 0);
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
    fn mini_badge_maps_three_install_states() {
        assert_eq!(mini_badge_state(&Ok(true)), MiniBadgeState::Synced);
        assert_eq!(mini_badge_state(&Ok(false)), MiniBadgeState::Default);
        assert_eq!(
            mini_badge_state(&Err("读盘失败".to_string())),
            MiniBadgeState::Warn
        );
    }

    #[test]
    fn matcher_text_placeholders_missing_matcher() {
        assert_eq!(matcher_text(Some("Bash")), "Bash");
        assert_eq!(matcher_text(None), "—");
    }

    fn hook_view(entries: Vec<forge_agents::HookEntryView>) -> forge_agents::HookView {
        forge_agents::HookView {
            hooks_file: PathBuf::from("hooks.json"),
            entries,
            status: forge_agents::ViewStatus::Ready,
        }
    }

    fn hook_entry(event_name: &'static str) -> forge_agents::HookEntryView {
        forge_agents::HookEntryView {
            entry: forge_agents::HookEntry::PreToolUse,
            event_name,
            matcher: None,
            command: String::new(),
            preview: String::new(),
            installed: Ok(false),
            purpose: "",
            fields: Vec::new(),
        }
    }

    #[test]
    fn entry_cards_fallback_takes_first_non_empty_event_name() {
        let views = vec![
            hook_view(vec![hook_entry("")]),
            hook_view(vec![hook_entry("SessionStart")]),
        ];
        let cards = entry_cards_from(&views);
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].event_name, "SessionStart");
        assert_eq!(
            cards[0].installed,
            vec![Ok(false), Ok(false)],
            "每个 Agent 各一条安装状态"
        );
    }

    #[test]
    fn entry_cards_fall_back_to_placeholder_when_every_event_name_is_empty() {
        let views = vec![hook_view(vec![hook_entry("")]), hook_view(vec![])];
        let cards = entry_cards_from(&views);
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].event_name, "—");
        assert_eq!(
            cards[0].installed[1],
            Err("该 Agent 未定义此入口".to_string())
        );
    }

    fn entry_view(
        purpose: &'static str,
        fields: Vec<forge_agents::HookFieldDoc>,
    ) -> forge_agents::HookEntryView {
        forge_agents::HookEntryView {
            entry: forge_agents::HookEntry::PreToolUse,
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
        let entry = entry_view(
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
        assert_eq!(hook_note_fields(&entry_view("", vec![])).len(), 0);
        let with_field = entry_view(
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
        let purpose_only = hook_note_fields(&entry_view("有作用", vec![]));
        assert_eq!(purpose_only.len(), 1);
        assert_eq!(purpose_only[0].name, "作用");
    }
}
