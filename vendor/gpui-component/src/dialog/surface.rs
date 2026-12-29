use std::collections::BTreeMap;

use gpui::{App, Context, Global, IntoElement, Pixels, Point, Render, Window, div, px};

use crate::resizable::HandleEdge;

pub(crate) const MIN_HEIGHT: Pixels = px(180.);

/// Per-dialog surface geometry, in dialog-layer coordinates.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct SurfaceEntry {
    /// Current surface offset from its anchored position.
    pub(crate) offset: Point<Pixels>,
    /// Width override; `None` keeps the builder's width.
    pub(crate) width: Option<Pixels>,
    pub(crate) height: Option<Pixels>,
    pub(crate) measured_height: Option<Pixels>,
    /// Absolute pointer position where the active drag started. GPUI hands the
    /// drag-start callback a cursor offset (pointer relative to the element),
    /// so the absolute origin is captured from the first move event instead.
    pub(crate) origin: Option<Point<Pixels>>,
    /// Offset/width captured when the active drag started.
    pub(crate) start_offset: Point<Pixels>,
    pub(crate) start_width: Option<Pixels>,
    pub(crate) start_height: Option<Pixels>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VerticalEdge {
    Top,
    Bottom,
}

/// Which gesture is in flight. A surface's drag-move listeners fire for any
/// same-payload drag, so each handler checks that its own gesture is active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DragKind {
    Move,
    Resize(HandleEdge),
    ResizeHeight(VerticalEdge),
}

#[derive(Default)]
pub(crate) struct DialogSurfaces {
    pub(crate) enabled: bool,
    pub(crate) min_width: Pixels,
    pub(crate) entries: BTreeMap<usize, SurfaceEntry>,
    pub(crate) active: Option<(usize, DragKind)>,
}

impl Global for DialogSurfaces {}

/// Turn on title-bar dragging and edge resizing for every dialog in this app,
/// keeping each surface at least `min_width` wide.
///
/// Off by default: without this call dialogs behave exactly as upstream.
/// Idempotent: re-enabling keeps in-flight gesture state and only refreshes
/// the minimum width.
pub fn enable_dialog_surfaces(cx: &mut App, min_width: Pixels) {
    if cx.has_global::<DialogSurfaces>() {
        cx.global_mut::<DialogSurfaces>().min_width = min_width;
        return;
    }
    cx.set_global(DialogSurfaces {
        enabled: true,
        min_width,
        entries: BTreeMap::new(),
        active: None,
    });
}

pub(crate) fn surfaces(cx: &App) -> Option<&DialogSurfaces> {
    cx.try_global::<DialogSurfaces>()
}

pub(crate) fn is_enabled(cx: &App) -> bool {
    surfaces(cx).is_some_and(|state| state.enabled)
}

pub(crate) fn entry_of(cx: &App, dialog: usize) -> Option<SurfaceEntry> {
    surfaces(cx)
        .filter(|state| state.enabled)
        .and_then(|state| state.entries.get(&dialog))
        .copied()
}

pub(crate) fn min_width(cx: &App) -> Pixels {
    surfaces(cx).map_or(px(0.), |state| state.min_width)
}

pub(crate) fn forget_dialog(cx: &mut App, dialog: usize) {
    if cx.has_global::<DialogSurfaces>() {
        cx.global_mut::<DialogSurfaces>().entries.remove(&dialog);
    }
}

/// Payload of the title-bar drag: moves the whole surface.
#[derive(Clone, Copy)]
pub(crate) struct DialogSurfaceDrag {
    pub(crate) dialog: usize,
}

/// Payload of an edge handle drag: resizes the surface, keeping the opposite
/// edge fixed. `current_width` is the surface width at payload-build time and
/// seeds the first drag's baseline (the entry has none before the first drag).
#[derive(Clone, Copy)]
pub(crate) struct DialogEdgeDrag {
    pub(crate) dialog: usize,
    pub(crate) edge: HandleEdge,
    pub(crate) current_width: Pixels,
}

#[derive(Clone, Copy)]
pub(crate) struct DialogVerticalEdgeDrag {
    pub(crate) dialog: usize,
    pub(crate) edge: VerticalEdge,
    pub(crate) current_height: Pixels,
}

pub(crate) fn record_measured_height(cx: &mut App, dialog: usize, height: Pixels) {
    if !cx.has_global::<DialogSurfaces>() || height <= px(0.) {
        return;
    }
    let state = cx.global_mut::<DialogSurfaces>();
    if !state.enabled {
        return;
    }
    let entry = state.entries.entry(dialog).or_default();
    entry.measured_height = Some(height);
}

pub(crate) struct DialogSurfaceGhost;

impl Render for DialogSurfaceGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Seed the gesture baseline for a drag of `dialog`.
///
/// The per-frame element rebuild means the payload value is recreated while a
/// drag is in flight; the entry, not the payload, carries the baseline across
/// frames. The absolute down position arrives from the mouse-down listener;
/// the drag-start callback (which only gets a cursor offset) passes `None`
/// and keeps it. Without any recorded origin the first move event defines it.
fn begin_drag(
    cx: &mut App,
    dialog: usize,
    kind: DragKind,
    origin: Option<Point<Pixels>>,
    resize: bool,
) {
    if !cx.has_global::<DialogSurfaces>() {
        return;
    }
    let state = cx.global_mut::<DialogSurfaces>();
    state.active = Some((dialog, kind));
    let entry = state.entries.entry(dialog).or_default();
    if let Some(origin) = origin {
        entry.origin = Some(origin);
    }
    entry.start_offset = entry.offset;
    if resize {
        entry.start_width = entry.width;
    }
}

pub(crate) fn begin_surface_drag(cx: &mut App, dialog: usize, origin: Option<Point<Pixels>>) {
    begin_drag(cx, dialog, DragKind::Move, origin, false);
}

pub(crate) fn begin_edge_drag(
    cx: &mut App,
    dialog: usize,
    edge: HandleEdge,
    current_width: Pixels,
    origin: Option<Point<Pixels>>,
) {
    begin_drag(cx, dialog, DragKind::Resize(edge), origin, true);
    if !cx.has_global::<DialogSurfaces>() {
        return;
    }
    let state = cx.global_mut::<DialogSurfaces>();
    let Some(entry) = state.entries.get_mut(&dialog) else {
        return;
    };
    if entry.start_width.is_none() {
        entry.start_width = Some(current_width);
    }
}

pub(crate) fn begin_vertical_edge_drag(
    cx: &mut App,
    dialog: usize,
    edge: VerticalEdge,
    current_height: Pixels,
    origin: Option<Point<Pixels>>,
) {
    begin_drag(cx, dialog, DragKind::ResizeHeight(edge), origin, false);
    if !cx.has_global::<DialogSurfaces>() {
        return;
    }
    let state = cx.global_mut::<DialogSurfaces>();
    let Some(entry) = state.entries.get_mut(&dialog) else {
        return;
    };
    entry.start_height = entry.height.or(entry.measured_height).or(Some(current_height));
}

pub(crate) fn move_vertical_edge(
    cx: &mut App,
    dialog: usize,
    position: Point<Pixels>,
    max_height: Pixels,
    centered: bool,
) -> Option<(Pixels, Point<Pixels>)> {
    let DragKind::ResizeHeight(edge) = state_edge(cx, dialog)? else {
        return None;
    };
    if !cx.has_global::<DialogSurfaces>() {
        return None;
    }
    let state = cx.global_mut::<DialogSurfaces>();
    let entry = state.entries.get_mut(&dialog)?;
    let origin = gesture_origin(entry, position);
    let dy = position.y - origin.y;
    let start_height = entry.start_height.unwrap_or(MIN_HEIGHT);
    let mut height = start_height;
    let mut offset = entry.start_offset;
    match edge {
        VerticalEdge::Bottom => height += dy,
        VerticalEdge::Top => height -= dy,
    }
    height = height.clamp(MIN_HEIGHT, max_height.max(MIN_HEIGHT));
    let actual_dh = height - start_height;
    if centered {
        match edge {
            VerticalEdge::Bottom => offset.y += actual_dh / 2.,
            VerticalEdge::Top => offset.y -= actual_dh / 2.,
        }
    } else if edge == VerticalEdge::Top {
        offset.y -= actual_dh;
    }
    entry.height = Some(height);
    entry.offset = offset;
    Some((height, offset))
}

/// Resolve (and record) the absolute origin of the in-flight gesture: the
/// first move event after the drag starts defines the baseline.
fn gesture_origin(entry: &mut SurfaceEntry, position: Point<Pixels>) -> Point<Pixels> {
    *entry.origin.get_or_insert(position)
}

/// Apply a surface-drag move: offset follows the pointer delta.
pub(crate) fn move_surface(
    cx: &mut App,
    dialog: usize,
    position: Point<Pixels>,
) -> Option<Point<Pixels>> {
    if !cx.has_global::<DialogSurfaces>() {
        return None;
    }
    let state = cx.global_mut::<DialogSurfaces>();
    if state.active != Some((dialog, DragKind::Move)) {
        return None;
    }
    let entry = state.entries.get_mut(&dialog)?;
    let origin = gesture_origin(entry, position);
    entry.offset = entry.start_offset + (position - origin);
    Some(entry.offset)
}

/// Apply an edge-drag move: width follows the horizontal delta; a leading edge
/// keeps the trailing edge fixed, so the offset shifts with the drag. The edge
/// under drag comes from the active gesture.
pub(crate) fn move_edge(
    cx: &mut App,
    dialog: usize,
    position: Point<Pixels>,
    min_width: Pixels,
    max_width: Pixels,
) -> Option<(Pixels, Point<Pixels>)> {
    let DragKind::Resize(edge) = state_edge(cx, dialog)? else {
        return None;
    };
    if !cx.has_global::<DialogSurfaces>() {
        return None;
    }
    let state = cx.global_mut::<DialogSurfaces>();
    let entry = state.entries.get_mut(&dialog)?;
    let origin = gesture_origin(entry, position);
    let dx = position.x - origin.x;
    let start_width = entry.start_width.unwrap_or_default();
    let mut width = start_width;
    let mut offset = entry.start_offset;
    match edge {
        HandleEdge::Trailing => width += dx,
        HandleEdge::Leading => width -= dx,
    }
    width = width.clamp(min_width, max_width.max(min_width));
    let actual_dw = width - start_width;
    match edge {
        HandleEdge::Trailing => offset.x += actual_dw / 2.,
        HandleEdge::Leading => offset.x -= actual_dw / 2.,
    }
    entry.width = Some(width);
    entry.offset = offset;
    Some((width, offset))
}

fn state_edge(cx: &App, dialog: usize) -> Option<DragKind> {
    match surfaces(cx).and_then(|state| state.active) {
        Some((active_dialog, kind)) if active_dialog == dialog => Some(kind),
        _ => None,
    }
}
