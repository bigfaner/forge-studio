use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Bounds, ClickEvent, Entity, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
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

#[derive(Clone, Copy, Debug)]
pub struct EntryCard<'a> {
    pub index: usize,
    pub active: bool,
    pub name: &'a str,
    pub description: &'a str,
    pub builtin: bool,
    pub badges: &'a [InstallBadge],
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
    let badges = card.badges.to_vec();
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
            div()
                .font_family(mono.clone())
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(13.))
                .child(name),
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
                .child(install_badges(cx, &badges)),
        )
}

#[must_use]
pub fn mono_text_block(cx: &App, text: &str) -> impl IntoElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let popover = theme.popover;
    let text = text.to_string();
    div()
        .flex_1()
        .min_h_0()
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

#[must_use]
pub fn floating_note_panel(
    cx: &App,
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
                    .child(title),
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
        v_flex()
            .w(px(520.))
            .child(header)
            .children(rows.chunks(2).map(|pair| {
                h_flex()
                    .px(px(14.))
                    .py(px(6.))
                    .gap_3()
                    .children(pair.iter().map(|field| {
                        h_flex()
                            .flex_1()
                            .min_w_0()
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
                                    .text_size(px(12.))
                                    .text_color(muted)
                                    .child(field.text.clone()),
                            )
                    }))
            }))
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

#[derive(Clone, Copy, Debug)]
pub struct FileNode {
    pub name: &'static str,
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
    on_select: impl Fn(&ClickEvent, &mut Window, &mut App) + Clone + 'static,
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
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(muted)
                .child(title),
        )
        .children(entries.iter().map(|node| {
            let node_id = SharedString::from(format!("file-{}-{}", node.depth, node.name));
            let is_active = active.as_deref() == Some(node.name);
            div()
                .id(node_id)
                .h(px(26.))
                .flex_shrink_0()
                .pl(px(node.depth as f32 * 14. + 6.))
                .pr(px(6.))
                .flex()
                .items_center()
                .font_family(mono.clone())
                .text_size(px(12.))
                .when(is_active, |row| row.bg(active_bg))
                .when(!is_active, |row| row.hover(|row| row.bg(hover_bg)))
                .on_click(on_select.clone())
                .child(node.name)
        }))
}
