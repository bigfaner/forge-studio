use crate::catalog;
use gpui_kit::base::text::markdown;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::gpui::Div;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, ClipboardItem, ElementId, Entity, Font, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, Pixels, Point, SharedString, StatefulInteractiveElement as _,
    Styled as _, TextRun, Window, WindowTextSystem, black, div, px,
};

#[must_use]
pub fn page_header(cx: &App, title: &str, count: &str, trailing: AnyElement) -> impl IntoElement {
    let theme = cx.theme();
    let title = title.to_string();
    let count = count.to_string();
    let muted = theme.muted_foreground;
    let border = theme.border;
    let title_bar = theme.title_bar;
    h_flex()
        .h(px(38.))
        .flex_shrink_0()
        .px(px(16.))
        .items_center()
        .justify_between()
        .bg(title_bar)
        .border_b_1()
        .border_color(border)
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .when(!count.is_empty(), |row| {
                    row.child(div().text_size(px(12.)).text_color(muted).child(count))
                }),
        )
        .child(trailing)
}

#[must_use]
pub fn search_input(state: &Entity<InputState>, width: f32) -> impl IntoElement {
    Input::new(state).w(px(width))
}

pub type AgentSelectState = SelectState<Vec<&'static str>>;

#[must_use]
pub fn agent_select(
    cx: &App,
    state: &Entity<AgentSelectState>,
    id: &'static str,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let font = Font {
        family: theme.font_family.clone(),
        ..Font::default()
    };
    let text_system = WindowTextSystem::new(std::sync::Arc::clone(cx.text_system()));
    let longest = catalog::agent_display_names()
        .iter()
        .map(|name| text_width(name, &font, px(13.), &text_system).as_f32())
        .fold(0.0_f32, f32::max);
    let width = px(longest + 56.);
    div()
        .w(width)
        .child(Select::new(state).id(id).small().w_full().menu_width(width))
        .into_any_element()
}

#[must_use]
pub fn dialog_footer_buttons(
    cancel_id: impl Into<ElementId>,
    primary_id: impl Into<ElementId>,
    primary_label: impl Into<SharedString>,
    primary: impl FnOnce(Button) -> Button,
    on_primary: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> DialogFooter {
    DialogFooter::new()
        .gap_2()
        .child(
            Button::new(cancel_id)
                .small()
                .label("取消")
                .on_click(|_, window, cx| window.close_dialog(cx)),
        )
        .child(
            primary(Button::new(primary_id).small().label(primary_label)).on_click(
                move |event, window, cx| {
                    on_primary(event, window, cx);
                    window.close_dialog(cx);
                },
            ),
        )
}

#[must_use]
pub fn copy_button(id: impl Into<ElementId>, text: String) -> impl IntoElement {
    Button::new(id)
        .small()
        .label("复制")
        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())))
}

#[must_use]
pub fn command_row(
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

#[must_use]
pub fn kv_row(cx: &App, key: &str, value: impl IntoElement) -> AnyElement {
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

#[must_use]
pub fn section_block(
    cx: &App,
    title: &str,
    tools: AnyElement,
    body: impl IntoElement,
) -> AnyElement {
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
                .child(tools),
        )
        .child(body)
        .into_any_element()
}

#[must_use]
pub fn segmented(
    id: &'static str,
    options: &[&'static str],
    selected: usize,
    on_click: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    TabBar::new(id)
        .segmented()
        .small()
        .children(
            options
                .iter()
                .enumerate()
                .map(|(index, label)| Tab::new().label(*label).selected(index == selected)),
        )
        .on_click(on_click)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MiniBadgeState {
    Default,
    Synced,
    Warn,
}

#[must_use]
pub fn mini_badge(
    cx: &App,
    state: MiniBadgeState,
    text: impl Into<SharedString>,
) -> impl IntoElement {
    let theme = cx.theme();
    let (bg, border, fg) = match state {
        MiniBadgeState::Default => (theme.muted, theme.border, theme.muted_foreground),
        MiniBadgeState::Synced => {
            let green = crate::soft_green();
            (green.bg, green.border, green.text)
        }
        MiniBadgeState::Warn => {
            let amber = crate::soft_amber();
            (amber.bg, amber.border, amber.text)
        }
    };
    h_flex()
        .flex_shrink_0()
        .items_center()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(4.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_size(px(10.5))
        .text_color(fg)
        .whitespace_nowrap()
        .child(text.into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillVariant {
    Default,
    Green,
    Amber,
    Red,
    Accent,
    Gray,
}

#[must_use]
pub fn pill(cx: &App, variant: PillVariant, text: impl Into<SharedString>) -> impl IntoElement {
    let theme = cx.theme();
    let (bg, border, fg) = match variant {
        PillVariant::Default => (
            theme.secondary,
            crate::border_strong(),
            theme.secondary_foreground,
        ),
        PillVariant::Green => {
            let green = crate::soft_green();
            (green.bg, green.border, green.text)
        }
        PillVariant::Amber => {
            let amber = crate::soft_amber();
            (amber.bg, amber.border, amber.text)
        }
        PillVariant::Red => {
            let red = crate::soft_red();
            (red.bg, red.border, red.text)
        }
        PillVariant::Accent => {
            let accent = crate::soft_accent();
            (accent.bg, accent.border, accent.text)
        }
        PillVariant::Gray => (theme.muted, crate::border_strong(), theme.muted_foreground),
    };
    h_flex()
        .flex_shrink_0()
        .h(px(20.))
        .items_center()
        .px(px(8.))
        .rounded_full()
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_size(px(11.5))
        .text_color(fg)
        .whitespace_nowrap()
        .child(text.into())
}

#[derive(Clone, Copy, Debug)]
pub struct InstallBadge {
    pub agent: &'static str,
    pub installed: bool,
}

#[must_use]
pub fn install_badges(cx: &App, badges: &[InstallBadge]) -> impl IntoElement {
    h_flex().gap_1().children(badges.iter().map(|badge| {
        let state = if badge.installed {
            MiniBadgeState::Synced
        } else {
            MiniBadgeState::Default
        };
        mini_badge(cx, state, badge.agent)
    }))
}

#[must_use]
pub fn status_word(status: forge_agents::EntryStatus) -> &'static str {
    match status {
        forge_agents::EntryStatus::Installed => "已装",
        forge_agents::EntryStatus::Missing => "未装",
        forge_agents::EntryStatus::Stale => "待更新",
        forge_agents::EntryStatus::PendingUninstall => "待卸载",
        forge_agents::EntryStatus::Foreign => "外部",
        forge_agents::EntryStatus::Unknown => "未知",
    }
}

#[must_use]
pub fn status_pill_variant(status: forge_agents::EntryStatus) -> PillVariant {
    match status {
        forge_agents::EntryStatus::Installed => PillVariant::Green,
        forge_agents::EntryStatus::Missing | forge_agents::EntryStatus::Foreign => {
            PillVariant::Default
        }
        forge_agents::EntryStatus::Stale | forge_agents::EntryStatus::PendingUninstall => {
            PillVariant::Amber
        }
        forge_agents::EntryStatus::Unknown => PillVariant::Gray,
    }
}

#[must_use]
fn status_mini_state(status: forge_agents::EntryStatus) -> MiniBadgeState {
    match status {
        forge_agents::EntryStatus::Installed => MiniBadgeState::Synced,
        forge_agents::EntryStatus::Stale | forge_agents::EntryStatus::PendingUninstall => {
            MiniBadgeState::Warn
        }
        _ => MiniBadgeState::Default,
    }
}

#[must_use]
pub fn status_badges(
    cx: &App,
    agents: &[&'static str],
    statuses: &[forge_agents::EntryStatus],
) -> AnyElement {
    h_flex()
        .gap_1()
        .children(agents.iter().zip(statuses).map(|(agent, status)| {
            let word = status_word(*status);
            let text: SharedString = match *status {
                forge_agents::EntryStatus::Installed | forge_agents::EntryStatus::Missing => {
                    (*agent).into()
                }
                _ => format!("{agent} {word}").into(),
            };
            mini_badge(cx, status_mini_state(*status), text)
        }))
        .into_any_element()
}

#[must_use]
pub fn status_pills(
    cx: &App,
    agents: &[&'static str],
    statuses: &[forge_agents::EntryStatus],
) -> AnyElement {
    h_flex()
        .gap_1()
        .children(agents.iter().zip(statuses).map(|(agent, status)| {
            let word = status_word(*status);
            let text: SharedString = match *status {
                forge_agents::EntryStatus::Installed | forge_agents::EntryStatus::Missing => {
                    (*agent).into()
                }
                _ => format!("{agent} {word}").into(),
            };
            pill(cx, status_pill_variant(*status), text)
        }))
        .into_any_element()
}

pub struct EntryCard<'a> {
    pub index: usize,
    pub active: bool,
    pub name: &'a str,
    pub description: &'a str,
    pub builtin: bool,
    pub badges: AnyElement,
    pub toggle: Option<AnyElement>,
}

impl std::fmt::Debug for EntryCard<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EntryCard")
            .field("index", &self.index)
            .field("active", &self.active)
            .field("name", &self.name)
            .field("description", &self.description)
            .field("builtin", &self.builtin)
            .finish_non_exhaustive()
    }
}

#[must_use]
pub fn entry_card(
    cx: &App,
    card: EntryCard<'_>,
    on_select: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let border = theme.border;
    let active_bg = theme.secondary_active;
    let hover_bg = theme.secondary_hover;
    let index = card.index;
    let active = card.active;
    let builtin = card.builtin;
    let name = card.name.to_string();
    let description = card.description.to_string();
    let badges = card.badges;
    let toggle = card.toggle;
    v_flex()
        .id(SharedString::from(format!("entry-card-{index}")))
        .flex_shrink_0()
        .px(px(12.))
        .py(px(10.))
        .border_b_1()
        .border_color(border)
        .when(active, |card| card.bg(active_bg))
        .when(!active, |card| card.hover(|card| card.bg(hover_bg)))
        .on_click(on_select)
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .font_family(mono.clone())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(13.))
                        .text_ellipsis()
                        .child(name),
                )
                .children(toggle),
        )
        .when(!description.is_empty(), |card| {
            card.child(
                div()
                    .text_size(px(12.))
                    .text_color(muted)
                    .text_ellipsis()
                    .child(description),
            )
        })
        .child(
            h_flex()
                .gap_1()
                .mt_1()
                .when(builtin, |row| {
                    row.child(pill(cx, PillVariant::Default, "内置"))
                })
                .child(badges),
        )
}

#[must_use]
pub fn mono_text_block(cx: &App, text: &str) -> impl IntoElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let popover = theme.popover;
    let text = text.to_string();
    div()
        .px(px(14.))
        .py(px(12.))
        .bg(popover)
        .font_family(mono)
        .text_size(px(12.5))
        .text_color(theme.foreground)
        .child(text)
}

#[must_use]
pub fn mono_text_lines(cx: &App, text: &str) -> impl IntoElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let popover = theme.popover;
    let text = text.to_string();
    div()
        .px(px(14.))
        .py(px(12.))
        .bg(popover)
        .font_family(mono)
        .text_size(px(12.5))
        .text_color(theme.foreground)
        .child(text)
}

#[derive(Clone, Debug)]
pub struct NoteField {
    pub name: String,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FloatingPanelState {
    pub collapsed: bool,
    pub dx: f32,
    pub dy: f32,
}

impl FloatingPanelState {
    #[must_use]
    pub fn docked() -> Self {
        Self {
            collapsed: false,
            dx: 16.0,
            dy: 16.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct FloatingPanelCtl {
    header_bounds: std::rc::Rc<std::cell::RefCell<Option<Bounds<Pixels>>>>,
}

pub type MouseHandler<E> = Box<dyn Fn(&E, &mut Window, &mut App)>;

pub struct FloatingPanelHandlers {
    pub on_down: MouseHandler<MouseDownEvent>,
    pub on_move: MouseHandler<MouseMoveEvent>,
    pub on_up: MouseHandler<MouseUpEvent>,
}

impl std::fmt::Debug for FloatingPanelHandlers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FloatingPanelHandlers")
            .finish_non_exhaustive()
    }
}

impl FloatingPanelCtl {
    fn contains_header(&self, position: Point<Pixels>) -> bool {
        self.header_bounds
            .borrow()
            .is_some_and(|bounds| bounds.contains(&position))
    }
}

fn text_width(text: &str, font: &Font, size: Pixels, text_system: &WindowTextSystem) -> Pixels {
    if text.is_empty() {
        return px(0.);
    }
    text_system
        .layout_line(
            text,
            size,
            &[TextRun {
                len: text.len(),
                font: font.clone(),
                color: black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        )
        .width
}

fn note_panel_width(cx: &App, title: &str, hint: &str, fields: &[NoteField]) -> Pixels {
    let theme = cx.theme();
    let text_system = WindowTextSystem::new(std::sync::Arc::clone(cx.text_system()));
    let ui_semibold = Font {
        family: theme.font_family.clone(),
        weight: FontWeight::SEMIBOLD,
        ..Font::default()
    };
    let ui_regular = Font {
        family: theme.font_family.clone(),
        ..Font::default()
    };
    let mono_semibold = Font {
        family: theme.mono_font_family.clone(),
        weight: FontWeight::SEMIBOLD,
        ..Font::default()
    };
    let mono_regular = Font {
        family: theme.mono_font_family.clone(),
        ..Font::default()
    };
    let header_w = text_width(title, &ui_semibold, px(12.5), &text_system)
        + px(8.)
        + text_width(hint, &mono_regular, px(11.), &text_system);
    let field_w = fields
        .iter()
        .map(|field| {
            text_width(&field.name, &mono_semibold, px(12.), &text_system)
                + px(6.)
                + text_width(&field.text, &ui_regular, px(12.), &text_system)
        })
        .fold(0.0_f32, |acc, w| acc.max(w.as_f32()));
    px(header_w.as_f32().max(field_w) + 28.)
}

const NOTE_PANEL_EDGE_MARGIN: f32 = 16.0;

fn clamped_panel_width(measured: Pixels, viewport: Pixels) -> Pixels {
    let cap = (viewport.as_f32() - 2.0 * NOTE_PANEL_EDGE_MARGIN).max(0.0);
    px(measured.as_f32().min(cap))
}

fn note_field_rows(
    rows: Vec<NoteField>,
    mono: SharedString,
    muted: Hsla,
) -> impl Iterator<Item = Div> + use<> {
    rows.into_iter().map(move |field| {
        h_flex()
            .px(px(14.))
            .py(px(6.))
            .gap_1p5()
            .child(
                div()
                    .flex_shrink_0()
                    .font_family(mono.clone())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(12.))
                    .child(field.name.clone()),
            )
            .child(
                div()
                    .min_w_0()
                    .whitespace_nowrap()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(field.text.clone()),
            )
    })
}

#[must_use]
pub fn floating_note_panel(
    cx: &App,
    viewport_w: Pixels,
    title: &str,
    fields: &[NoteField],
    state: FloatingPanelState,
    ctl: &FloatingPanelCtl,
    handlers: FloatingPanelHandlers,
) -> AnyElement {
    let FloatingPanelHandlers {
        on_down,
        on_move,
        on_up,
    } = handlers;
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let border = theme.border;
    let popover = theme.popover;
    let radius = theme.radius;
    let title = title.to_string();
    let hint = if state.collapsed { "展开" } else { "收起" };
    let rows = fields.to_vec();
    let header_capture = {
        let bounds = std::rc::Rc::clone(&ctl.header_bounds);
        move |child_bounds: Vec<Bounds<Pixels>>, _: &mut Window, _: &mut App| {
            *bounds.borrow_mut() = child_bounds.first().copied();
        }
    };
    let header_down = {
        let ctl = ctl.clone();
        move |event: &MouseDownEvent, window: &mut Window, cx: &mut App| {
            if ctl.contains_header(event.position) {
                on_down(event, window, cx);
            }
        }
    };
    let panel_w = clamped_panel_width(note_panel_width(cx, &title, hint, fields), viewport_w);
    let header = div().on_children_prepainted(header_capture).child(
        h_flex()
            .px(px(14.))
            .py(px(7.))
            .gap_2()
            .whitespace_nowrap()
            .when(!state.collapsed, |bar| {
                bar.justify_between().border_b_1().border_color(border)
            })
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.clone()),
            )
            .child(
                div()
                    .font_family(mono.clone())
                    .text_size(px(11.))
                    .text_color(muted)
                    .child(hint),
            ),
    );
    let panel = if state.collapsed {
        v_flex().flex_shrink_0().child(header)
    } else {
        v_flex().w(panel_w).child(header).children(note_field_rows(
            rows.clone(),
            mono.clone(),
            muted,
        ))
    };
    panel
        .absolute()
        .bottom(px(state.dy.max(0.0)))
        .right(px(state.dx.max(0.0)))
        .on_mouse_down(MouseButton::Left, header_down)
        .on_mouse_move(on_move)
        .on_mouse_up(MouseButton::Left, on_up)
        .bg(popover)
        .border_1()
        .border_color(border)
        .rounded(radius)
        .shadow_md()
        .into_any_element()
}

#[derive(Clone, Debug)]
pub struct FileNode {
    pub rel: String,
    pub name: String,
    pub depth: usize,
}

#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "树节点缩进深度为个位数，转 f32 无精度风险"
)]
pub fn file_list(
    cx: &App,
    title: &str,
    entries: &[FileNode],
    active: Option<&str>,
    on_select: impl Fn(&str, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let muted = theme.muted_foreground;
    let active_bg = theme.secondary_active;
    let hover_bg = theme.secondary_hover;
    let title = title.to_string();
    let active = active.map(str::to_string);
    v_flex()
        .flex_shrink_0()
        .when(!title.is_empty(), |list| {
            list.child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(title),
            )
        })
        .children(entries.iter().enumerate().map(|(ix, node)| {
            let node_id = SharedString::from(format!("file-{ix}-{}", node.name));
            let is_active = active.as_deref() == Some(node.name.as_str());
            let rel = node.rel.clone();
            div()
                .id(node_id)
                .h(px(26.))
                .flex_shrink_0()
                .pl(px(node.depth as f32 * 14. + 6.))
                .pr(px(6.))
                .flex()
                .items_center()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .font_family(mono.clone())
                .text_size(px(12.))
                .when(is_active, |row| row.bg(active_bg))
                .when(!is_active, |row| row.hover(|row| row.bg(hover_bg)))
                .on_click({
                    let on_select = on_select.clone();
                    move |_, window, cx| on_select(rel.as_str(), window, cx)
                })
                .child(node.name.clone())
        }))
}

#[derive(Debug)]
pub struct FrontmatterEntry {
    pub key: String,
    pub value: String,
}

#[must_use]
pub fn split_frontmatter(source: &str) -> Option<(Vec<FrontmatterEntry>, &str)> {
    let body_start = source.strip_prefix("---\n")?;
    let closing = body_start.find("\n---")?;
    let rest = body_start[closing + 1..].strip_prefix("---")?;
    if !rest.is_empty() && !rest.starts_with('\n') {
        return None;
    }
    let body = rest.strip_prefix('\n').unwrap_or(rest);
    let body = body.trim_start_matches('\n');
    let entries = frontmatter_entries(&body_start[..closing])?;
    (!entries.is_empty()).then_some((entries, body))
}

#[derive(Clone, Copy, Debug)]
enum FrontmatterBlock {
    Literal,
    Folded,
    List,
}

fn frontmatter_indent(line: &str) -> usize {
    line.bytes().take_while(|byte| *byte == b' ').count()
}

fn take_block_continuation(
    style: Option<FrontmatterBlock>,
    lines: &mut Vec<String>,
    line: &str,
    scalar_indent: &mut usize,
    folded_blank: &mut bool,
) -> bool {
    let indented = line.is_empty() || line.starts_with([' ', '\t']);
    match style {
        Some(FrontmatterBlock::Literal) if indented && !line.is_empty() => {
            if *scalar_indent == 0 {
                *scalar_indent = frontmatter_indent(line);
            }
            lines.push(line[(*scalar_indent).min(line.len())..].to_string());
            true
        }
        Some(FrontmatterBlock::Folded) if indented => {
            if line.is_empty() {
                if !lines.is_empty() && !*folded_blank {
                    lines.push(String::new());
                }
                *folded_blank = true;
                return true;
            }
            *scalar_indent = (*scalar_indent).max(frontmatter_indent(line));
            let content = &line.trim_end()[(*scalar_indent).min(line.trim_end().len())..];
            match lines.last_mut() {
                Some(last) if !last.is_empty() => {
                    last.push(' ');
                    last.push_str(content);
                }
                Some(last) => *last = content.to_string(),
                None => lines.push(content.to_string()),
            }
            *folded_blank = false;
            true
        }
        Some(FrontmatterBlock::List) if line.trim_start().starts_with("- ") => {
            lines.push(line.trim_start()["- ".len()..].trim().to_string());
            true
        }
        _ => false,
    }
}

fn frontmatter_entries(front: &str) -> Option<Vec<FrontmatterEntry>> {
    let mut entries: Vec<FrontmatterEntry> = Vec::new();
    let mut pending: Option<(String, Option<FrontmatterBlock>, Vec<String>)> = None;
    let mut folded_blank = false;
    let mut scalar_indent = 0usize;

    for line in front.lines() {
        let line = line.trim_end_matches('\r');

        if let Some((_, style, lines)) = &mut pending
            && take_block_continuation(*style, lines, line, &mut scalar_indent, &mut folded_blank)
        {
            continue;
        }
        if let Some((key, _, lines)) = pending.take() {
            entries.push(FrontmatterEntry {
                key,
                value: lines.join("\n"),
            });
        }

        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if line.starts_with([' ', '\t']) {
            return None;
        }

        let (key, value) = line.split_once(':')?;
        let key = key.trim();
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            return None;
        }

        let style = match value.trim() {
            "|-" | "|" => Some(FrontmatterBlock::Literal),
            ">-" | ">" => Some(FrontmatterBlock::Folded),
            "" => Some(FrontmatterBlock::List),
            _ => None,
        };
        pending = Some((
            key.to_string(),
            style,
            style.map_or_else(|| vec![value.trim().to_string()], |_| Vec::new()),
        ));
    }

    if let Some((key, _, lines)) = pending.take() {
        entries.push(FrontmatterEntry {
            key,
            value: lines.join("\n"),
        });
    }
    Some(entries)
}

#[must_use]
pub fn frontmatter_table(cx: &App, entries: &[FrontmatterEntry]) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let border = theme.border;
    let key_bg = theme.secondary;
    let muted = theme.muted_foreground;
    v_flex()
        .flex_shrink_0()
        .rounded(theme.radius)
        .border_1()
        .border_color(border)
        .overflow_hidden()
        .children(entries.iter().enumerate().map(|(ix, entry)| {
            let is_last = ix + 1 == entries.len();
            h_flex()
                .when(!is_last, |row| row.border_b_1().border_color(border))
                .child(
                    div()
                        .w(px(150.))
                        .flex_shrink_0()
                        .self_stretch()
                        .font_family(mono.clone())
                        .text_size(px(12.))
                        .text_color(muted)
                        .bg(key_bg)
                        .px(px(10.))
                        .py(px(6.))
                        .child(entry.key.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.5))
                        .px(px(10.))
                        .py(px(6.))
                        .children(
                            entry
                                .value
                                .lines()
                                .map(|line| div().child(line.to_string())),
                        ),
                )
        }))
        .into_any_element()
}

#[must_use]
pub fn markdown_block(cx: &App, source: &str) -> AnyElement {
    let (entries, body) = split_frontmatter(source).map_or((Vec::new(), source), |(e, b)| (e, b));
    v_flex()
        .p_4()
        .gap_3()
        .when(!entries.is_empty(), |col| {
            col.child(frontmatter_table(cx, &entries))
        })
        .child(
            markdown(body.trim_start_matches('\n'))
                .markdown_extensions(crate::diagrams::markdown::extensions()),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_plain_frontmatter() {
        let (entries, body) =
            split_frontmatter("---\nname: demo\ndescription: 说明\n---\n\n# 正文\n")
                .expect("frontmatter");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].key, "name");
        assert_eq!(entries[0].value, "demo");
        assert_eq!(entries[1].value, "说明");
        assert_eq!(body, "# 正文\n");
    }

    #[test]
    fn splits_list_and_block_scalars() {
        let (entries, _) = split_frontmatter(
            "---\ntools:\n  - read\n  - write\nnotes: |-\n  第一行\n  第二行\nsummary: >-\n  折叠一段\n  折叠二段\n\n  新段落\n---\n正文",
        )
        .expect("frontmatter");
        assert_eq!(entries[0].value, "read\nwrite");
        assert_eq!(entries[1].value, "第一行\n第二行");
        assert_eq!(entries[2].value, "折叠一段 折叠二段\n新段落");
    }

    #[test]
    fn panel_width_uses_measured_when_below_viewport_cap() {
        assert_eq!(clamped_panel_width(px(500.), px(1600.)), px(500.));
    }

    #[test]
    fn panel_width_clamps_to_viewport_minus_edge_margins() {
        assert_eq!(
            clamped_panel_width(px(5000.), px(800.)),
            px(800. - 2.0 * NOTE_PANEL_EDGE_MARGIN)
        );
    }

    #[test]
    fn no_frontmatter_or_unclosed_yields_none() {
        assert!(split_frontmatter("# 正文\n没有 frontmatter").is_none());
        assert!(split_frontmatter("---\nname: demo\n正文").is_none());
        assert!(split_frontmatter("---\nname: demo\n----\n正文").is_none());
        assert!(split_frontmatter("---\nconfig:\n  theme: dark\n---\n正文").is_none());
    }
}
