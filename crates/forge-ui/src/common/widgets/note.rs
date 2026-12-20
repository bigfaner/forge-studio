use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::gpui::Div;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Bounds, Font, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point,
    SharedString, Styled as _, Window, div, px,
};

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

fn note_panel_width(cx: &App, title: &str, hint: &str, fields: &[NoteField]) -> Pixels {
    let theme = cx.theme();
    let text_system = gpui_kit::WindowTextSystem::new(std::sync::Arc::clone(cx.text_system()));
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
    let header_w = super::text::text_width(title, &ui_semibold, px(12.5), &text_system)
        + px(8.)
        + super::text::text_width(hint, &mono_regular, px(11.), &text_system);
    let field_w = fields
        .iter()
        .map(|field| {
            super::text::text_width(&field.name, &mono_semibold, px(12.), &text_system)
                + px(6.)
                + super::text::text_width(&field.text, &ui_regular, px(12.), &text_system)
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
