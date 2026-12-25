//! 进程内视觉走查：真实 Application + 真窗口驱动场景，render_to_image 出 PNG。
//! 运行：cargo test -p forge-ui --test visual_walkthrough -- --run
#![cfg(test)]

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    App, AppContext as _, AsyncApp, Bounds, ElementId, InputEvent, Keystroke, Modifiers,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, Size, Window, point, px,
};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use forge_ui::{Studio, studio_window_options};

const DEFAULT_OUT: &str = ".forge/tmp/walkthrough/visual";

pub(crate) type Rgb = (u8, u8, u8);

pub(crate) type Expect = Box<dyn Fn(&Studio, &Window, &App)>;

pub(crate) type Act = Box<dyn Fn(&gpui_kit::Entity<Studio>, &mut Window, &mut App)>;

pub(crate) type Wait = Box<dyn Fn(&Studio, &Window, &App) -> bool>;

pub(crate) type Sample = Box<dyn Fn(&mut Window, &mut App) -> bool>;

pub(crate) enum Anchor {
    At(Point<Pixels>),
    By(ElementId),
    LeftEdge(ElementId),
    Segment { bar: &'static str, index: usize },
}

pub(crate) enum Step {
    Click {
        control: &'static str,
        at: Anchor,
    },
    ClickUntil {
        control: &'static str,
        at: Point<Pixels>,
        dy: Pixels,
        max_steps: usize,
        until: Wait,
    },
    Drag {
        control: &'static str,
        from: Anchor,
        to: Point<Pixels>,
    },
    DragBy {
        control: &'static str,
        at: Anchor,
        dx: Pixels,
        dy: Pixels,
    },
    DragMid {
        control: &'static str,
        from: Point<Pixels>,
        to: Point<Pixels>,
        name: &'static str,
    },
    Resize {
        size: Size<Pixels>,
    },
    Scroll {
        control: &'static str,
        at: Anchor,
        delta: Point<Pixels>,
    },
    Keystrokes {
        text: &'static str,
    },
    Settle {
        describe: &'static str,
        until: Wait,
    },
    ExpectState(Expect),
    Act {
        describe: &'static str,
        action: Act,
    },
    Hover {
        control: &'static str,
        at: Anchor,
    },
    TitleBarPress {
        control: &'static str,
        at: Point<Pixels>,
    },
    Snapshot(&'static str),
    ExpectWidth {
        element: &'static str,
        min: Pixels,
        max: Pixels,
    },
    ProbePixel {
        at: Point<Pixels>,
        expected: Rgb,
    },
    /// 与 Settle 同型的收敛等待，但闭包拿可变窗口与应用：像素级采样与滚动入视口需要。
    SampleUntil {
        describe: &'static str,
        until: Sample,
    },
}

pub(crate) struct Scenario {
    pub name: &'static str,
    pub size: Size<Pixels>,
    pub steps: Vec<Step>,
    /// #[ignore] 档位：仅 FORGE_VISUAL_ONLY 点名时执行（如 scale 取证）。
    pub ignored: bool,
}

pub(crate) fn settle_when(
    describe: &'static str,
    until: impl Fn(&Studio, &Window, &App) -> bool + 'static,
) -> Step {
    Step::Settle {
        describe,
        until: Box::new(until),
    }
}

pub(crate) fn sample_when(
    describe: &'static str,
    until: impl Fn(&mut Window, &mut App) -> bool + 'static,
) -> Step {
    Step::SampleUntil {
        describe,
        until: Box::new(until),
    }
}

pub(crate) fn settle_stable(describe: &'static str, element: &'static str) -> Step {
    let last = std::cell::RefCell::new(None);
    settle_when(describe, move |_, window, _| {
        let bounds = window.find(element).bounds();
        let mut seen = last.borrow_mut();
        let stable = *seen == Some(bounds);
        *seen = Some(bounds);
        stable
    })
}

pub(crate) fn id(name: &'static str) -> Anchor {
    Anchor::By(ElementId::from(name))
}

pub(crate) fn segment(bar: &'static str, index: usize) -> Anchor {
    Anchor::Segment { bar, index }
}

#[must_use]
pub(crate) fn output_dir() -> PathBuf {
    std::env::var("FORGE_VISUAL_OUT").map_or_else(
        |_| {
            let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            manifest.join("..").join("..").join(DEFAULT_OUT)
        },
        PathBuf::from,
    )
}

#[test]
fn output_dir_resolves_under_workspace_root_forge_tmp() {
    let dir = output_dir();
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crate 上两级即工作区根");
    assert!(
        dir.starts_with(workspace_root),
        "走查产物应落工作区根而非源码树内：{dir:?}"
    );
    assert!(
        dir.ends_with(Path::new(".forge/tmp/walkthrough/visual")),
        "默认落点应为工作区根 .forge/tmp/walkthrough/visual：{dir:?}"
    );
}

#[expect(clippy::cast_precision_loss, reason = "像素坐标转整型截断即可")]
#[expect(clippy::cast_possible_truncation, reason = "像素坐标转整型截断即可")]
#[expect(clippy::cast_sign_loss, reason = "像素坐标恒为正")]
pub(crate) fn probe_point(
    image: &image::RgbaImage,
    viewport: Size<Pixels>,
    at: Point<Pixels>,
) -> (u32, u32) {
    let scale = image.width() as f32 / viewport.width.as_f32();
    let x = at.x.as_f32() * scale;
    let y = at.y.as_f32() * scale;
    (x as u32, y as u32)
}

pub(crate) fn color_near(actual: image::Rgba<u8>, expected: Rgb) -> bool {
    let [r, g, b, _] = actual.0;
    [r, g, b]
        .iter()
        .zip([expected.0, expected.1, expected.2])
        .all(|(&got, want)| i32::from(got).abs_diff(i32::from(want)) <= 12)
}

pub(crate) const GRID_MIN_SAMPLES_PER_AXIS: usize = 5;

const GRID_STRIDE_PX: u32 = 8;

// 画布底色是 SVG rect 的精确 hex 光栅化（实测无通道漂移）；容差必须小于
// 节点填充 #ffffff 与画布 #f7f8fa 的通道差 5，否则整幅图的节点留白被当成画布，只剩文字算墨迹。
const INK_TOLERANCE: u32 = 4;

pub(crate) const MIN_NON_CANVAS_RATIO: f32 = 0.02;

#[must_use]
pub(crate) fn hex_rgb(hex: &str) -> Rgb {
    let body = hex.strip_prefix('#').expect("画布底色应为 #rrggbb");
    let byte = |range: std::ops::Range<usize>| {
        u8::from_str_radix(&body[range], 16).expect("画布底色应为合法十六进制")
    };
    (byte(0..2), byte(2..4), byte(4..6))
}

#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "像素坐标转整型截断即可，与 probe_point 同口径"
)]
#[must_use]
pub(crate) fn element_pixel_rect(
    image: &image::RgbaImage,
    viewport: Size<Pixels>,
    bounds: Bounds<Pixels>,
) -> Option<(u32, u32, u32, u32)> {
    let scale = image.width() as f32 / viewport.width.as_f32();
    let left = bounds.origin.x.as_f32() * scale;
    let top = bounds.origin.y.as_f32() * scale;
    let right = left + bounds.size.width.as_f32() * scale;
    let bottom = top + bounds.size.height.as_f32() * scale;
    let clamp = |value: f32, limit: u32| value.max(0.).min(limit as f32);
    let left = clamp(left, image.width());
    let right = clamp(right, image.width());
    let top = clamp(top, image.height());
    let bottom = clamp(bottom, image.height());
    if right - left < 1. || bottom - top < 1. {
        return None;
    }
    Some((left as u32, top as u32, right as u32, bottom as u32))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "采样轴数由 8px 步进取整且至少 5，usize 转下标 u32 不截断"
)]
fn grid_positions(origin: u32, end_exclusive: u32) -> Vec<u32> {
    let span = end_exclusive - origin;
    let count = (((span - 1) / GRID_STRIDE_PX) + 1).max(GRID_MIN_SAMPLES_PER_AXIS as u32);
    let last = count - 1;
    (0..count)
        .map(|i| {
            origin
                + (span - 1)
                    .checked_mul(i)
                    .unwrap_or(0)
                    .checked_div(last)
                    .unwrap_or(0)
        })
        .collect()
}

#[expect(clippy::cast_precision_loss, reason = "占比转浮点，采样数千级无损")]
#[must_use]
pub(crate) fn non_canvas_ratio(
    image: &image::RgbaImage,
    rect: (u32, u32, u32, u32),
    canvas: Rgb,
) -> f32 {
    let (x0, y0, x1, y1) = rect;
    let xs = grid_positions(x0, x1);
    let ys = grid_positions(y0, y1);
    let inked = xs
        .iter()
        .flat_map(|&x| ys.iter().map(move |&y| (x, y)))
        .filter(|&(x, y)| {
            let [r, g, b, _] = image.get_pixel(x, y).0;
            [r, g, b]
                .iter()
                .zip([canvas.0, canvas.1, canvas.2])
                .any(|(&got, want)| i32::from(got).abs_diff(i32::from(want)) > INK_TOLERANCE)
        })
        .count();
    inked as f32 / (xs.len() * ys.len()) as f32
}
pub(crate) fn frame(window: &mut Window, cx: &mut App) {
    window.refresh();
    window.draw(cx).clear(cx);
}

pub(crate) fn dispatch<E: InputEvent>(window: &mut Window, event: E, cx: &mut App) {
    window.dispatch_event(event.to_platform_input(), cx);
    frame(window, cx);
}

fn move_pointer(window: &mut Window, position: Point<Pixels>, pressed: bool, cx: &mut App) {
    let event = MouseMoveEvent {
        position,
        modifiers: Modifiers::default(),
        pressed_button: pressed.then_some(MouseButton::Left),
    };
    dispatch(window, event, cx);
}

fn resolve(window: &mut Window, at: &Anchor) -> Point<Pixels> {
    match at {
        Anchor::At(position) => *position,
        Anchor::By(element) => window.find(element.clone()).bounds().center(),
        Anchor::LeftEdge(element) => {
            let bounds = window.find(element.clone()).bounds();
            let y = window.viewport_size().height.min(bounds.top() + px(200.));
            point(bounds.left() - px(2.), y)
        }
        Anchor::Segment { bar, index } => {
            let tab = window
                .within(ElementId::from(*bar))
                .find(ElementId::Integer(*index as u64));
            tab.bounds().center()
        }
    }
}

pub(crate) fn click(window: &mut Window, at: &Anchor, cx: &mut App) {
    frame(window, cx);
    let position = resolve(window, at);
    move_pointer(window, position, false, cx);
    dispatch(
        window,
        MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        },
        cx,
    );
    dispatch(
        window,
        MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::default(),
            click_count: 1,
        },
        cx,
    );
}

fn drag(window: &mut Window, from: Point<Pixels>, to: Point<Pixels>, cx: &mut App) {
    frame(window, cx);
    move_pointer(window, from, false, cx);
    dispatch(
        window,
        MouseDownEvent {
            button: MouseButton::Left,
            position: from,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        },
        cx,
    );
    for step in 1..=8 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "插值步序号转比例，个位数精度足够"
        )]
        let fraction = step as f32 / 8.;
        move_pointer(
            window,
            point(
                from.x + (to.x - from.x) * fraction,
                from.y + (to.y - from.y) * fraction,
            ),
            true,
            cx,
        );
    }
    dispatch(
        window,
        MouseUpEvent {
            button: MouseButton::Left,
            position: to,
            modifiers: Modifiers::default(),
            click_count: 1,
        },
        cx,
    );
}

fn drag_mid(
    window: &mut Window,
    from: Point<Pixels>,
    to: Point<Pixels>,
    out: &Path,
    scenario: &str,
    name: &str,
    cx: &mut App,
) {
    frame(window, cx);
    move_pointer(window, from, false, cx);
    dispatch(
        window,
        MouseDownEvent {
            button: MouseButton::Left,
            position: from,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        },
        cx,
    );
    for step in 1..=4 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "插值步序号转比例，个位数精度足够"
        )]
        let fraction = step as f32 / 8.;
        move_pointer(
            window,
            point(
                from.x + (to.x - from.x) * fraction,
                from.y + (to.y - from.y) * fraction,
            ),
            true,
            cx,
        );
    }
    // 拖动中途落图不经 settle_render，帧未经验证——同字节判重照常生效。
    snapshot(window, cx, out, scenario, name);
    for step in 5..=8 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "插值步序号转比例，个位数精度足够"
        )]
        let fraction = step as f32 / 8.;
        move_pointer(
            window,
            point(
                from.x + (to.x - from.x) * fraction,
                from.y + (to.y - from.y) * fraction,
            ),
            true,
            cx,
        );
    }
    dispatch(
        window,
        MouseUpEvent {
            button: MouseButton::Left,
            position: to,
            modifiers: Modifiers::default(),
            click_count: 1,
        },
        cx,
    );
}

fn hover(window: &mut Window, at: &Anchor, cx: &mut App) {
    frame(window, cx);
    let position = resolve(window, at);
    move_pointer(window, position, false, cx);
}

fn title_bar_press(window: &mut Window, at: Point<Pixels>, cx: &mut App) {
    frame(window, cx);
    move_pointer(window, at, false, cx);
    dispatch(
        window,
        MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        },
        cx,
    );
    dispatch(
        window,
        MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 1,
        },
        cx,
    );
}

pub(crate) fn scroll(window: &mut Window, at: &Anchor, delta: Point<Pixels>, cx: &mut App) {
    frame(window, cx);
    let position = resolve(window, at);
    move_pointer(window, position, false, cx);
    // 悬停须落一帧才被滚动容器登记，wheel 事件按 hover 路由——同帧分发不生效。
    frame(window, cx);
    dispatch(
        window,
        ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(delta),
            modifiers: Modifiers::default(),
            ..Default::default()
        },
        cx,
    );
}

pub(crate) fn keystrokes(window: &mut Window, text: &str, cx: &mut App) {
    frame(window, cx);
    for unit in text.split(' ') {
        let mut key = Keystroke::parse_with_os(unit, cx.platform_info().os)
            .expect("走查按键须是合法 keystroke");
        if unit.chars().count() == 1 {
            key.key_char = Some(unit.to_string());
        }
        window.dispatch_keystroke(key, cx);
        frame(window, cx);
    }
}

/// 全部可见元素按元素名归并的 bounds 旁表（BTreeMap 保证观察顺序确定）。
type ElementBounds = std::collections::BTreeMap<String, Vec<[f32; 4]>>;

fn visible_element_bounds(window: &Window) -> ElementBounds {
    let mut elements = ElementBounds::default();
    for element in window.elements() {
        if !element.visible() {
            continue;
        }
        let Some(id) = element.path().last() else {
            continue;
        };
        let bounds = element.bounds();
        elements.entry(id.to_string()).or_default().push([
            bounds.origin.x.as_f32(),
            bounds.origin.y.as_f32(),
            bounds.size.width.as_f32(),
            bounds.size.height.as_f32(),
        ]);
    }
    elements
}

fn bounds_document(window: &Window) -> serde_json::Value {
    let viewport = window.viewport_size();
    let elements: serde_json::Map<String, serde_json::Value> = visible_element_bounds(window)
        .into_iter()
        .map(|(name, rects)| {
            let rects = rects
                .into_iter()
                .map(|rect| serde_json::json!([rect[0], rect[1], rect[2], rect[3]]))
                .collect();
            (name, serde_json::Value::Array(rects))
        })
        .collect();
    serde_json::json!({
        "viewport": [viewport.width.as_f32(), viewport.height.as_f32()],
        "elements": elements,
    })
}

/// Snapshot 前渲染收敛：连续两次采样全部可见元素的 bounds 均无变化即收敛。
/// 持续位移的动画元素（如进度条）在连续变化超过豁免阈值后不再阻塞收敛——
/// 否则真有常驻动画的页面永远到不了收敛上限，Snapshot 全数误判超时。
const RENDER_SETTLE_STABLE_POLLS: usize = 2;
const RENDER_SETTLE_ANIMATION_EXEMPT_POLLS: usize = 25;

#[derive(Default)]
struct RenderSettleTracker {
    previous: ElementBounds,
    moving_streaks: std::collections::HashMap<String, usize>,
    stable_frames: std::collections::HashMap<String, usize>,
}

impl RenderSettleTracker {
    /// 一帧一观察；返回（是否收敛，本帧仍在移动且未豁免的元素名）。
    /// 收敛要求每个观察过的元素连续两帧 bounds 不变或已进入豁免——
    /// 豁免元素不再阻塞收敛但仍在 unstable 里报名字；空元素集天然收敛。
    fn observe(&mut self, current: &ElementBounds) -> (bool, Vec<String>) {
        let mut union = self
            .previous
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>();
        union.extend(current.keys().cloned());
        let mut unstable = Vec::new();
        let mut settled = true;
        for name in union {
            let unchanged = self.previous.get(&name) == current.get(&name);
            let stable = self.stable_frames.entry(name.clone()).or_default();
            if unchanged {
                *stable += 1;
                self.moving_streaks.insert(name.clone(), 0);
                settled &= *stable >= RENDER_SETTLE_STABLE_POLLS;
            } else {
                *stable = 0;
                let streak = self.moving_streaks.entry(name.clone()).or_default();
                *streak += 1;
                unstable.push(name.clone());
                settled &= *streak >= RENDER_SETTLE_ANIMATION_EXEMPT_POLLS;
            }
        }
        self.previous = current.clone();
        (settled, unstable)
    }
}

/// bounds 收敛后再观察整帧像素 hash：淡入类动画只改透明度不改 bounds，只看 bounds
/// 会在动画中途提前放行，截图仍透底。像素等待以弹窗入场动画时长（gpui-component
/// dialog ANIMATION_DURATION 250ms）留余量封顶为 400ms 软上限——spinner、光标闪烁
/// 这类常驻像素动画等不到静止，过限即落图；bounds 不收敛仍按既有 Settle 口径判 FAIL。
const RENDER_SETTLE_PIXEL_MAX: std::time::Duration = std::time::Duration::from_millis(400);

async fn settle_render(
    handle: gpui_kit::AnyWindowHandle,
    name: &str,
    cx: &mut AsyncApp,
) -> StepResult<()> {
    let deadline = std::time::Instant::now() + SETTLE_TIMEOUT;
    let mut tracker = RenderSettleTracker::default();
    let mut pixels = PixelStability::default();
    let mut pixel_deadline = None;
    loop {
        let (bounds_settled, pixels_stable, unstable) = handle
            .update(cx, |_, window, cx| {
                frame(window, cx);
                let (bounds_settled, unstable) = tracker.observe(&visible_element_bounds(window));
                let pixels_stable = bounds_settled
                    && pixels.observe(frame_pixel_hash(window).map(|image| {
                        let mut hasher = std::collections::hash_map::DefaultHasher::new();
                        image.as_raw().hash(&mut hasher);
                        hasher.finish()
                    }));
                (bounds_settled, pixels_stable, unstable)
            })
            .map_err(|e| window_lost(&format!("截图 {name} 渲染收敛"), e))?;
        let exempt_only = bounds_settled && !unstable.is_empty();
        if bounds_settled {
            let limit = *pixel_deadline
                .get_or_insert_with(|| std::time::Instant::now() + RENDER_SETTLE_PIXEL_MAX);
            if exempt_only || pixels_stable || std::time::Instant::now() >= limit {
                return Ok(());
            }
        }
        if std::time::Instant::now() >= deadline {
            return Err(format!(
                "截图 {name} 渲染收敛等待超过 {SETTLE_TIMEOUT:?} 仍未收敛：不稳定元素 {unstable:?}"
            ));
        }
        cx.background_executor().timer(SETTLE_POLL).await;
    }
}

/// 连续两帧像素 hash 相同即稳定；frames 无变化后 reset 连续计数。
#[derive(Default)]
struct PixelStability {
    previous: Option<u64>,
    stable_polls: usize,
}

impl PixelStability {
    fn observe(&mut self, hash: Option<u64>) -> bool {
        if hash.is_some_and(|current| self.previous == Some(current)) {
            self.stable_polls += 1;
        } else {
            self.stable_polls = 0;
        }
        self.previous = hash;
        self.stable_polls + 1 >= RENDER_SETTLE_STABLE_POLLS
    }
}

/// 走查收敛用的整帧像素 hash；渲染失败不算失败，返回 None 让稳定性重新计数。
fn frame_pixel_hash(window: &mut Window) -> Option<image::RgbaImage> {
    window.render_to_image().ok()
}

/// 未经验证的落图（拖动中途、场景直呼）：同字节判重照常生效。
pub(crate) fn snapshot(
    window: &mut Window,
    cx: &mut App,
    out: &Path,
    scenario: &str,
    name: &str,
) -> PathBuf {
    snapshot_with_verdict(window, cx, out, scenario, name, false)
}

/// Step::Snapshot 专用：落图前已经 settle_render 渲染收敛，登记为已验证帧。
fn snapshot_settled(
    window: &mut Window,
    cx: &mut App,
    out: &Path,
    scenario: &str,
    name: &str,
) -> PathBuf {
    snapshot_with_verdict(window, cx, out, scenario, name, true)
}

fn snapshot_with_verdict(
    window: &mut Window,
    cx: &mut App,
    out: &Path,
    scenario: &str,
    name: &str,
    settled: bool,
) -> PathBuf {
    frame(window, cx);
    let image = window
        .render_to_image()
        .expect("真实窗口 render_to_image 失败");
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    image.as_raw().hash(&mut hasher);
    record_snapshot_hash(scenario, name, hasher.finish(), settled);
    let dir = out.join(scenario);
    std::fs::create_dir_all(&dir).expect("创建截图目录");
    let path = dir.join(format!("{name}.png"));
    image.save(&path).expect("写入走查截图");
    let bounds_path = dir.join(format!("{name}.bounds.json"));
    std::fs::write(&bounds_path, bounds_document(window).to_string()).expect("写入 bounds 旁表");
    path
}

fn apply_step(
    step: &Step,
    studio: &gpui_kit::Entity<Studio>,
    out: &Path,
    scenario: &str,
    window: &mut Window,
    cx: &mut App,
) {
    match step {
        Step::Resize { .. } | Step::Settle { .. } | Step::SampleUntil { .. } => {}
        Step::Click { at, .. } => click(window, at, cx),
        Step::ClickUntil {
            control,
            at,
            dy,
            max_steps,
            until,
        } => {
            let mut position = *at;
            for _ in 0..*max_steps {
                click(window, &Anchor::At(position), cx);
                frame(window, cx);
                if until(studio.read(cx), window, cx) {
                    return;
                }
                position.y += *dy;
            }
            panic!("点击 {control} 扫描 {max_steps} 步仍未达到期望状态");
        }
        Step::Hover { at, .. } => hover(window, at, cx),
        Step::TitleBarPress { at, .. } => title_bar_press(window, *at, cx),
        Step::Drag { from, to, .. } => {
            let from = resolve(window, from);
            drag(window, from, *to, cx);
        }
        Step::DragBy { at, dx, dy, .. } => {
            let from = resolve(window, at);
            drag(window, from, point(from.x + *dx, from.y + *dy), cx);
        }
        Step::ExpectWidth { element, min, max } => {
            frame(window, cx);
            let width = window.find(ElementId::from(*element)).bounds().size.width;
            assert!(
                width >= *min && width <= *max,
                "{element} 宽度 {width:?} 不在 [{min:?}, {max:?}]"
            );
        }
        Step::DragMid { from, to, name, .. } => {
            drag_mid(window, *from, *to, out, scenario, name, cx);
        }
        Step::Scroll { at, delta, .. } => scroll(window, at, *delta, cx),
        Step::Keystrokes { text } => keystrokes(window, text, cx),
        Step::ExpectState(expect) => expect(studio.read(cx), window, cx),
        Step::Act { action, .. } => action(studio, window, cx),
        Step::Snapshot(name) => {
            snapshot_settled(window, cx, out, scenario, name);
        }
        Step::ProbePixel { at, expected } => expect_pixel(window, cx, *at, *expected),
    }
}

fn describe(step: &Step) -> String {
    match step {
        Step::Click { control, .. } => format!("点击 {control}"),
        Step::ClickUntil { control, .. } => format!("点击 {control} 直至状态收敛"),
        Step::Hover { control, .. } => format!("悬停 {control}"),
        Step::TitleBarPress { control, .. } => format!("标题栏按下并抬起 {control}"),
        Step::Drag { control, .. } => format!("拖动 {control}"),
        Step::DragBy { control, dx, .. } => {
            format!("按位移拖动 {control} dx={}", dx.as_f32())
        }
        Step::DragMid { control, name, .. } => format!("拖动中截图 {control} → {name}"),
        Step::Resize { size } => {
            format!("调整窗口 {}x{}", size.width.as_f32(), size.height.as_f32())
        }
        Step::Scroll { control, .. } => format!("滚动 {control}"),
        Step::Keystrokes { text } => format!("键入 {text}"),
        Step::Settle { describe, .. } | Step::SampleUntil { describe, .. } => {
            format!("等待 {describe}")
        }
        Step::ExpectState(_) => "状态断言".to_string(),
        Step::Act { describe, .. } => format!("状态注入 {describe}"),
        Step::Snapshot(name) => format!("截图 {name}"),
        Step::ExpectWidth { element, .. } => format!("断言 {element} 宽度"),
        Step::ProbePixel { expected, .. } => format!("像素探针 {expected:?}"),
    }
}

pub(crate) fn write_index(out: &Path, scenarios: &[Scenario]) {
    use std::fmt::Write as _;

    let mut index = String::from("# 视觉走查场景\n\n");
    for scenario in scenarios {
        let _ = writeln!(
            index,
            "## {}（窗口 {}x{}）",
            scenario.name,
            scenario.size.width.as_f32(),
            scenario.size.height.as_f32()
        );
        for (ix, step) in scenario.steps.iter().enumerate() {
            let _ = writeln!(index, "- {}. {}", ix + 1, describe(step));
        }
        index.push('\n');
    }
    let _ = std::fs::create_dir_all(out);
    let _ = std::fs::write(out.join("index.md"), index);
}

async fn open_studio(
    size: Size<Pixels>,
    cx: &mut AsyncApp,
) -> (gpui_kit::AnyWindowHandle, gpui_kit::Entity<Studio>) {
    let studio_slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let opening = cx.update({
        let studio_slot = std::rc::Rc::clone(&studio_slot);
        move |cx| {
            gpui_kit::open_window(studio_window_options(size), cx, {
                let studio_slot = std::rc::Rc::clone(&studio_slot);
                move |window, cx| {
                    let studio = cx.new(|cx| Studio::new(window, cx));
                    *studio_slot.borrow_mut() = Some(studio.clone());
                    cx.new(|cx| gpui_kit::component::Root::new(studio, window, cx))
                }
            })
        }
    });
    let (handle, _) = opening.await.expect("走查窗口未打开");
    let studio = studio_slot
        .borrow_mut()
        .take()
        .expect("壳实体应在开窗时构造");
    (handle, studio)
}

/// 单步失败：断言 panic 被就地接住后的文案，带步骤上下文。
pub(crate) type StepResult<T> = Result<T, String>;

/// 断言 panic 不得穿出 GPUI 帧（不可展开栈，穿出即整套 abort）：在闭包内接住转成 Err。
fn caught<T>(step: &str, f: impl FnOnce() -> T) -> StepResult<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(value) => Ok(value),
        Err(payload) => {
            let detail = payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                .unwrap_or_else(|| "非字符串 panic".to_owned());
            Err(format!("{step}：{detail}"))
        }
    }
}

fn window_lost(step: &str, error: impl std::fmt::Display) -> String {
    format!("{step}：窗口失效（{error}）")
}

async fn apply_resize(
    handle: gpui_kit::AnyWindowHandle,
    size: Size<Pixels>,
    cx: &mut AsyncApp,
) -> StepResult<()> {
    const STEP: &str = "窗口 resize";
    handle
        .update(cx, |_, window, _| window.resize(size))
        .map_err(|e| window_lost(STEP, e))?;
    for _ in 0..50 {
        cx.background_executor()
            .timer(std::time::Duration::from_millis(20))
            .await;
        let settled = handle
            .update(cx, |_, window, cx| {
                window.bounds_changed(cx);
                window.viewport_size() == size
            })
            .map_err(|e| window_lost(STEP, e))?;
        if settled {
            handle
                .update(cx, |_, window, cx| caught(STEP, || frame(window, cx)))
                .map_err(|e| window_lost(STEP, e))??;
            return Ok(());
        }
    }
    Err(format!(
        "{STEP}：未在期限内生效，请求 {size:?}，实际 viewport {:?}",
        handle
            .update(cx, |_, window, _| window.viewport_size())
            .unwrap_or_default()
    ))
}

const SETTLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// 场景级放宽收敛等待：原生系统对话框取证（ignored 场景）由外部驱动器注入路径，
/// 端到端时延超默认 2s；FORGE_VISUAL_SETTLE_SECS 点名放宽，仅取证轮设置。
fn settle_timeout() -> std::time::Duration {
    std::env::var("FORGE_VISUAL_SETTLE_SECS")
        .ok()
        .and_then(|secs| secs.parse().ok())
        .map_or(SETTLE_TIMEOUT, std::time::Duration::from_secs)
}
const SETTLE_POLL: std::time::Duration = std::time::Duration::from_millis(20);

async fn settle(
    handle: gpui_kit::AnyWindowHandle,
    studio: &gpui_kit::Entity<Studio>,
    describe: &str,
    until: &Wait,
    cx: &mut AsyncApp,
) -> StepResult<()> {
    let deadline = std::time::Instant::now() + settle_timeout();
    loop {
        let settled = handle
            .update(cx, |_, window, cx| {
                caught(&format!("等待「{describe}」"), || {
                    frame(window, cx);
                    until(studio.read(cx), window, cx)
                })
            })
            .map_err(|e| window_lost(&format!("等待「{describe}」"), e))??;
        if settled {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            let timeout = settle_timeout();
            return Err(format!("等待「{describe}」超过 {timeout:?} 仍未收敛"));
        }
        cx.background_executor().timer(SETTLE_POLL).await;
    }
}

async fn sample(
    handle: gpui_kit::AnyWindowHandle,
    describe: &str,
    until: &Sample,
    cx: &mut AsyncApp,
) -> StepResult<()> {
    let deadline = std::time::Instant::now() + settle_timeout();
    loop {
        let settled = handle
            .update(cx, |_, window, cx| {
                caught(&format!("采样「{describe}」"), || {
                    frame(window, cx);
                    until(window, cx)
                })
            })
            .map_err(|e| window_lost(&format!("采样「{describe}」"), e))??;
        if settled {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            let timeout = settle_timeout();
            return Err(format!("采样「{describe}」超过 {timeout:?} 仍未收敛"));
        }
        cx.background_executor().timer(SETTLE_POLL).await;
    }
}

/// 一个场景从头跑到尾；任一步失败即关窗返回 Err，不影响后续场景。
pub(crate) async fn run(scenario: &Scenario, out: &Path, cx: &mut AsyncApp) -> StepResult<()> {
    let run_no = next_run_count(out, scenario.name);
    eprintln!(
        "walkthrough scenario: {}（本目录第 {run_no} 次运行）",
        scenario.name
    );
    take_recorded_failures();
    reset_snapshot_hashes();
    let (handle, studio) = open_studio(scenario.size, cx).await;
    handle
        .update(cx, |_, window, cx| frame(window, cx))
        .map_err(|e| window_lost("首帧绘制", e))?;
    let outcome = run_steps(scenario, &handle, &studio, out, cx).await;
    let _ = handle.update(cx, |_, window, _| window.remove_window());
    let mut failures = take_recorded_failures();
    if let Err(message) = outcome {
        failures.insert(0, message);
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failure_message(&failures.join("；"), run_no))
    }
}

async fn run_steps(
    scenario: &Scenario,
    handle: &gpui_kit::AnyWindowHandle,
    studio: &gpui_kit::Entity<Studio>,
    out: &Path,
    cx: &mut AsyncApp,
) -> StepResult<()> {
    for (index, step) in scenario.steps.iter().enumerate() {
        let what = format!("{} 第 {} 步", scenario.name, index + 1);
        let outcome = match step {
            Step::Resize { size } => apply_resize(*handle, *size, cx).await,
            Step::Settle { describe, until } => settle(*handle, studio, describe, until, cx).await,
            Step::SampleUntil { describe, until } => sample(*handle, describe, until, cx).await,
            Step::Snapshot(name) => {
                settle_render(*handle, name, cx)
                    .await
                    .map_err(|message| format!("{what}：{message}"))?;
                handle
                    .update(cx, |_, window, cx| {
                        caught(&what, || {
                            apply_step(step, studio, out, scenario.name, window, cx);
                        })
                    })
                    .map_err(|e| window_lost(&what, e))
                    .and_then(|inner| inner)
            }
            _ => handle
                .update(cx, |_, window, cx| {
                    caught(&what, || {
                        apply_step(step, studio, out, scenario.name, window, cx);
                    })
                })
                .map_err(|e| window_lost(&what, e))
                .and_then(|inner| inner),
        };
        outcome.map_err(|message| format!("{what}：{message}"))?;
    }
    Ok(())
}

/// 失败清单落盘，全量走查结束后据此判红；没有失败时不写文件。
const RERUN_HINT: &str = "连续 3 次同场景失败，停止改一处跑一次——切最小复现（单独场景、最少夹具）或先打印状态 / bounds.json。";

fn run_count_file(out: &Path, scenario: &str) -> PathBuf {
    out.join("run-counts").join(format!("{scenario}.count"))
}

/// 落盘计数即运行台账：读旧值加一写回，目录重建即归零。
/// 写盘失败只告警不中断（计数是诊断辅助，不是走查断言）。
fn next_run_count(out: &Path, scenario: &str) -> u32 {
    let path = run_count_file(out, scenario);
    let previous = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0);
    let next = previous + 1;
    match std::fs::create_dir_all(path.parent().expect("计数文件必有父目录"))
        .and_then(|()| std::fs::write(&path, next.to_string()))
    {
        Ok(()) => next,
        Err(error) => {
            eprintln!("walkthrough run-count WARN {scenario}: {error}");
            next
        }
    }
}

fn failure_message(message: &str, run_no: u32) -> String {
    let mut rendered = format!("{message}；本场景在本目录第 {run_no} 次运行");
    if run_no >= 3 {
        rendered.push_str("\n  提示：");
        rendered.push_str(RERUN_HINT);
    }
    rendered
}

pub(crate) fn write_failures(out: &Path, failures: &[(String, String)]) {
    if failures.is_empty() {
        return;
    }
    let mut body = String::from("# 失败场景\n\n");
    {
        use std::fmt::Write as _;
        for (scenario, message) in failures {
            writeln!(body, "- {scenario}：{message}").expect("String 写入不会失败");
        }
    }
    std::fs::write(out.join("failures.md"), body).expect("写入走查失败清单失败");
}

fn scenario_source_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("visual")
        .join("scenarios")
}

fn scenario_list_source() -> PathBuf {
    scenario_source_dir().join("mod.rs")
}

/// 场景清单宏里登记的模块名（scenario_modules!(…) 的实参列表）。
pub(crate) fn scenario_modules_from_list(source: &str) -> Vec<&str> {
    let Some(start) = source.find("scenario_modules!(") else {
        return Vec::new();
    };
    let rest = &source[start..];
    let Some(end) = rest.find(");") else {
        return Vec::new();
    };
    rest[..end]
        .split([',', '\n', '\r'])
        .map(str::trim)
        .filter(|token| !token.is_empty() && !token.contains("scenario_modules!"))
        .collect()
}

fn count_scenario_source_files(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .filter(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                name.ends_with(".rs") && name != "mod.rs" && name != "support.rs"
            })
            .count()
    })
}

/// 断言不可静态探测（probe! 闭包藏在 Act / Settle 里），机械兜底只抓最坏形态：
/// 整个场景只有截图步骤——截图是证据不是断言。
fn has_snapshot_only_steps(steps: &[Step]) -> bool {
    !steps.is_empty() && steps.iter().all(|step| matches!(step, Step::Snapshot(_)))
}

pub(crate) fn list_count_violation(modules: usize, files: usize) -> Option<String> {
    (modules != files).then(|| {
        format!(
            "场景清单不符：scenario_modules! 登记 {modules} 个模块，scenarios 目录有 {files} 个场景源文件——新走查面没进清单或有文件未登记"
        )
    })
}

fn stale_png_violations(
    out: &Path,
    scenario_names: &[&str],
    run_started: std::time::SystemTime,
) -> Vec<String> {
    // NTFS 的 mtime 更新有 ~10ms 粗粒度，可能落后捕获时钟几毫秒，留 5s 容差。
    let slack = std::time::Duration::from_secs(5);
    scenario_names
        .iter()
        .filter_map(|name| {
            let fresh = std::fs::read_dir(out.join(*name)).is_ok_and(|entries| {
                entries.flatten().any(|entry| {
                    let is_png = entry
                        .path()
                        .extension()
                        .is_some_and(|extension| extension == "png");
                    is_png
                        && entry
                            .metadata()
                            .and_then(|metadata| metadata.modified())
                            .is_ok_and(|modified| modified + slack >= run_started)
                })
            });
            (!fresh).then(|| format!("场景 {name} 输出目录没有本轮新时间戳 PNG"))
        })
        .collect()
}

/// 走查健康度核对：清单模块数 = 场景源文件数、运行时场景名唯一且非空、
/// 无纯截图场景、执行成功场景目录有本轮新 PNG。违反项即返回，调用方并入失败清单判红。
/// `failed` 里的场景中止在本轮中途（本就没有完整截图），PNG 核对跳过它们。
/// `run_started` 为 None 时（启动期 fail-fast）跳过 PNG 核对。
pub(crate) fn health_check(
    out: &Path,
    all: &[Scenario],
    executed: &[&str],
    failed: &[String],
    run_started: Option<std::time::SystemTime>,
) -> Vec<String> {
    let mut violations = Vec::new();
    let list_source = std::fs::read_to_string(scenario_list_source()).unwrap_or_default();
    let modules = scenario_modules_from_list(&list_source);
    let files = count_scenario_source_files(&scenario_source_dir());
    if let Some(violation) = list_count_violation(modules.len(), files) {
        violations.push(violation);
    }
    let mut seen = std::collections::HashSet::new();
    for scenario in all {
        if scenario.name.is_empty() {
            violations.push("存在空名场景".to_owned());
        }
        if !seen.insert(scenario.name) {
            violations.push(format!("场景名重复：{}", scenario.name));
        }
        if has_snapshot_only_steps(&scenario.steps) {
            violations.push(format!("场景 {} 只有截图步骤，没有任何断言", scenario.name));
        }
    }
    if let Some(run_started) = run_started {
        let succeeded: Vec<&str> = all
            .iter()
            .map(|scenario| scenario.name)
            .filter(|name| executed.contains(name) && !failed.iter().any(|f| f == *name))
            .collect();
        violations.extend(stale_png_violations(out, &succeeded, run_started));
    }
    for line in &violations {
        eprintln!("walkthrough health FAIL {line}");
    }
    violations
}

thread_local! {
    /// 本场景的探针失败槽。探针可能跑在场景自起的后台任务里，panic 会穿过窗口过程
    /// （不可展开栈）让整套 abort，所以只记失败，由 `run` 在场景末尾取出判红。
    static RECORDED_FAILURES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn record_failure(message: String) {
    eprintln!("walkthrough probe FAIL {message}");
    RECORDED_FAILURES.with(|slot| slot.borrow_mut().push(message));
}

fn take_recorded_failures() -> Vec<String> {
    RECORDED_FAILURES.with(|slot| std::mem::take(&mut *slot.borrow_mut()))
}

/// 同场景字节相同截图的检出台账：未经渲染收敛的两次落图画面零变化即说明截图落在
/// 动画中间帧或画面根本没动，这样的截图不能作证据。经过 settle_render 收敛的落图
/// 已验证每帧都稳定且新鲜，两次收敛落图全等是合法稳态（同一页面状态两次取证），
/// 不判红。按场景分槽，`run` 开头清空。
#[derive(Default)]
struct SnapshotHashLedger {
    seen: std::collections::HashMap<String, std::collections::HashMap<u64, (String, bool)>>,
}

impl SnapshotHashLedger {
    fn record(&mut self, scenario: &str, name: &str, hash: u64, settled: bool) -> Option<String> {
        let slot = self.seen.entry(scenario.to_owned()).or_default();
        if let Some(&(ref first, first_settled)) = slot.get(&hash) {
            if !(first_settled && settled) {
                return Some(format!(
                    "截图 {name} 与 {first} 字节相同：两次落图画面无变化，疑似动画中间帧或陈旧帧"
                ));
            }
        } else {
            slot.insert(hash, (name.to_owned(), settled));
        }
        None
    }
}

thread_local! {
    static SNAPSHOT_HASHES: std::cell::RefCell<SnapshotHashLedger> =
        std::cell::RefCell::new(SnapshotHashLedger::default());
}

fn record_snapshot_hash(scenario: &str, name: &str, hash: u64, settled: bool) {
    let duplicate =
        SNAPSHOT_HASHES.with(|ledger| ledger.borrow_mut().record(scenario, name, hash, settled));
    if let Some(message) = duplicate {
        record_failure(message);
    }
}

fn reset_snapshot_hashes() {
    SNAPSHOT_HASHES.with(|ledger| *ledger.borrow_mut() = SnapshotHashLedger::default());
}

/// 场景自起的后台任务里用的断言：不 panic，记入本场景失败槽后继续。
/// 后台任务里的 panic 会穿过窗口过程（不可展开栈）让整套走查 abort。
macro_rules! probe {
    ($cond:expr $(, $arg:expr)* $(,)?) => {
        if !($cond) {
            $crate::harness::record_failure(format!($($arg),*));
        }
    };
}

/// 同 `probe!`，保留 `assert_eq!` 的左右值与文案。
macro_rules! probe_eq {
    ($left:expr, $right:expr $(, $arg:expr)* $(,)?) => {
        match (&$left, &$right) {
            (left, right) if left == right => {}
            (left, right) => $crate::harness::record_failure(format!(
                "assertion `left == right` failed: {} (left: {left:?}, right: {right:?})",
                format!($($arg),*)
            )),
        }
    };
}

pub(crate) use {probe, probe_eq};

pub(crate) fn expect_pixel(window: &mut Window, cx: &mut App, at: Point<Pixels>, expected: Rgb) {
    frame(window, cx);
    let image = match window.render_to_image() {
        Ok(image) => image,
        Err(error) => {
            return record_failure(format!("像素探针 {at:?} render_to_image 失败：{error}"));
        }
    };
    let (x, y) = probe_point(&image, window.viewport_size(), at);
    let pixel = image.get_pixel(x, y);
    if !color_near(*pixel, expected) {
        record_failure(format!(
            "像素探针 {at:?} 期望 {expected:?} 实测 {:?}",
            pixel.0
        ));
    }
}

/// 邻域像素探针：候选点任一命中即通过。连线描边存在亚像素混合
///（1.3/2.0 逻辑宽 × 缩放），单点采样可能落在 AA 混合像素上；
/// 候选点取同一 x 上下各一逻辑像素，命中容差仍走 color_near。
pub(crate) fn expect_pixel_any(
    window: &mut Window,
    cx: &mut App,
    candidates: &[Point<Pixels>],
    expected: Rgb,
) {
    frame(window, cx);
    let image = match window.render_to_image() {
        Ok(image) => image,
        Err(error) => {
            return record_failure(format!("像素探针 render_to_image 失败：{error}"));
        }
    };
    let hit = candidates.iter().any(|at| {
        let (x, y) = probe_point(&image, window.viewport_size(), *at);
        color_near(*image.get_pixel(x, y), expected)
    });
    if !hit {
        let (x, y) = probe_point(&image, window.viewport_size(), candidates[0]);
        record_failure(format!(
            "像素探针（邻域 {} 点均未命中）期望 {expected:?} 基准点实测 {:?}",
            candidates.len(),
            image.get_pixel(x, y).0
        ));
    }
}

pub(crate) const VIEW_HEADER_PROBE: Point<Pixels> = point(px(700.), px(59.));

pub(crate) const HEADER_BACKGROUND: Rgb = (0xff, 0xff, 0xff);

#[test]
fn snapshot_hash_ledger_flags_identical_unsettled_bytes_within_scenario() {
    let mut ledger = SnapshotHashLedger::default();
    assert!(ledger.record("s", "first", 7, false).is_none());
    let message = ledger
        .record("s", "second", 7, false)
        .expect("同场景同 hash 未收敛落图第二次应报警");
    assert!(
        message.contains("first") && message.contains("second"),
        "报警应指出两张同字节截图的名字：{message}"
    );
    assert!(ledger.record("s", "third", 8, false).is_none());
    // 收敛后落图与收敛前同字节：收敛帧已验证新鲜，仍应报警（前置存疑）。
    let warning = ledger
        .record("s", "settled-late", 7, true)
        .expect("收敛前同字节前置应触发报警");
    assert!(
        warning.contains("settled-late"),
        "报警应指名后落截图：{warning}"
    );
}

#[test]
fn snapshot_hash_ledger_allows_identical_settled_frames() {
    let mut ledger = SnapshotHashLedger::default();
    assert!(ledger.record("s", "first", 7, true).is_none());
    assert!(
        ledger.record("s", "second", 7, true).is_none(),
        "两次均经渲染收敛的同字节落图是合法稳态取证，不判红"
    );
}

#[test]
fn snapshot_hash_ledger_isolates_scenarios() {
    let mut ledger = SnapshotHashLedger::default();
    assert!(ledger.record("a", "shot", 7, false).is_none());
    assert!(ledger.record("b", "shot", 7, false).is_none());
}

#[test]
fn scenario_modules_from_list_parses_macro_arguments() {
    let source = "scenario_modules!(\n    titlebar,\n    shell,\n);";
    assert_eq!(
        scenario_modules_from_list(source),
        vec!["titlebar", "shell"]
    );
    assert_eq!(
        scenario_modules_from_list("fn all() {}"),
        Vec::<&str>::new()
    );
}

#[test]
fn run_count_increments_within_same_output_dir() {
    let out = std::env::temp_dir().join(format!(
        "forge-walkthrough-run-count-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&out);
    assert_eq!(next_run_count(&out, "shell"), 1);
    assert_eq!(next_run_count(&out, "shell"), 2);
    assert_eq!(next_run_count(&out, "other"), 1);
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn run_count_resets_when_output_dir_is_recreated() {
    let out = std::env::temp_dir().join(format!(
        "forge-walkthrough-run-count-reset-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&out);
    assert_eq!(next_run_count(&out, "doc-dialog"), 1);
    assert_eq!(next_run_count(&out, "doc-dialog"), 2);
    std::fs::remove_dir_all(&out).expect("重建输出目录");
    assert_eq!(next_run_count(&out, "doc-dialog"), 1);
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn failure_message_hints_rerun_only_from_third_failure() {
    let second = failure_message("步骤 2：断言失败", 2);
    assert!(second.contains("第 2 次运行"));
    assert!(
        !second.contains(RERUN_HINT),
        "第 2 次失败不应提示换手段：{second}"
    );
    let third = failure_message("步骤 2：断言失败", 3);
    assert!(third.contains("第 3 次运行"));
    assert!(
        third.contains(RERUN_HINT),
        "第 3 次失败应提示换诊断手段：{third}"
    );
}

#[test]
fn render_settle_converges_after_bounds_stable_for_two_polls() {
    // 观察表构造器收在闭包里：本测试目标（visual_walkthrough）用自定义 main 编译，
    // 顶层测试辅助会被 dead_code 判死。
    let bounds_of =
        |name: &str, rect: [f32; 4]| ElementBounds::from([(name.to_owned(), vec![rect])]);
    let mut tracker = RenderSettleTracker::default();
    let bounds = bounds_of("dialog-body", [10., 20., 300., 200.]);
    let (first, unstable) = tracker.observe(&bounds);
    assert!(!first, "首次观察无前帧可比，不应收敛");
    assert_eq!(unstable, vec!["dialog-body"]);
    let (second, unstable) = tracker.observe(&bounds);
    assert!(!second, "仅一帧不变不足以判定收敛");
    assert_eq!(unstable, Vec::<String>::new(), "稳定帧应无不稳定元素");
    let (third, unstable) = tracker.observe(&bounds);
    assert!(third, "连续两帧不变应收敛：{unstable:?}");
}

#[test]
fn render_settle_keeps_pending_while_any_bounds_change() {
    let bounds_of =
        |name: &str, rect: [f32; 4]| ElementBounds::from([(name.to_owned(), vec![rect])]);
    let mut tracker = RenderSettleTracker::default();
    for frame in 0..(RENDER_SETTLE_STABLE_POLLS * 3) {
        #[expect(clippy::cast_precision_loss, reason = "帧序号转坐标，个位数精度足够")]
        let rect = [10. + frame as f32, 20., 300., 200.];
        let (converged, unstable) = tracker.observe(&bounds_of("panel", rect));
        assert!(
            !converged,
            "bounds 持续变化期间不得收敛（超时路径由 deadline 判 FAIL）：第 {frame} 帧"
        );
        assert_eq!(unstable, vec!["panel"]);
    }
}

#[test]
fn render_settle_exempts_continuously_moving_element() {
    let bounds_of =
        |name: &str, rect: [f32; 4]| ElementBounds::from([(name.to_owned(), vec![rect])]);
    let mut tracker = RenderSettleTracker::default();
    let mut converged = false;
    for frame in 0..RENDER_SETTLE_ANIMATION_EXEMPT_POLLS {
        #[expect(clippy::cast_precision_loss, reason = "帧序号转坐标，个位数精度足够")]
        let rect = [10. + frame as f32, 20., 300., 200.];
        let (round, unstable) = tracker.observe(&bounds_of("progress-fill", rect));
        converged = round;
        assert_eq!(
            unstable,
            vec!["progress-fill"],
            "豁免前应计为不稳定：第 {frame} 帧"
        );
    }
    assert!(
        converged,
        "连续位移超过豁免阈值后不再阻塞收敛（spinner 兜底）"
    );
}

#[test]
fn render_settle_resets_streak_when_element_stabilizes() {
    let bounds_of =
        |name: &str, rect: [f32; 4]| ElementBounds::from([(name.to_owned(), vec![rect])]);
    let mut tracker = RenderSettleTracker::default();
    for frame in 0..(RENDER_SETTLE_ANIMATION_EXEMPT_POLLS - 1) {
        #[expect(clippy::cast_precision_loss, reason = "帧序号转坐标，个位数精度足够")]
        let rect = [10. + frame as f32, 20., 300., 200.];
        tracker.observe(&bounds_of("panel", rect));
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "豁免阈值常量个位数，转 f32 无损"
    )]
    let settled_x = 9. + (RENDER_SETTLE_ANIMATION_EXEMPT_POLLS - 1) as f32;
    let (_, unstable) = tracker.observe(&bounds_of("panel", [settled_x, 20., 300., 200.]));
    assert_eq!(unstable, Vec::<String>::new(), "稳定帧应清空不稳定清单");
    let (_, unstable) = tracker.observe(&bounds_of("panel", [50., 20., 300., 200.]));
    assert_eq!(
        unstable,
        vec!["panel"],
        "稳定后再动应重新计数而非沿用旧 streak 提前豁免"
    );
}

#[test]
fn pixel_stability_requires_two_identical_consecutive_frames() {
    let mut pixels = PixelStability::default();
    assert!(!pixels.observe(Some(7)), "首帧无前帧可比，不应稳定");
    assert!(pixels.observe(Some(7)), "连续两帧相同应稳定");
    assert!(!pixels.observe(Some(9)), "像素变化应重置连续计数");
    assert!(pixels.observe(Some(9)), "变化后重新连续两帧即稳定");
    assert!(!pixels.observe(None), "渲染失败不得计为稳定");
    assert!(!pixels.observe(None), "连续渲染失败同样不得计为稳定");
    assert!(!pixels.observe(Some(3)), "恢复渲染后的首帧不应稳定");
    assert!(pixels.observe(Some(3)), "恢复渲染后连续两帧应稳定");
}

#[test]
fn render_settle_ignores_removed_elements() {
    let bounds_of =
        |name: &str, rect: [f32; 4]| ElementBounds::from([(name.to_owned(), vec![rect])]);
    let mut tracker = RenderSettleTracker::default();
    tracker.observe(&bounds_of("toast", [10., 20., 200., 40.]));
    let (converged, unstable) = tracker.observe(&ElementBounds::default());
    assert!(
        !converged && unstable == vec!["toast"],
        "元素退场帧算变化，退场动画期间不得收敛：converged={converged} unstable={unstable:?}"
    );
    let (converged, _) = tracker.observe(&ElementBounds::default());
    assert!(converged, "退场完成后应收敛");
}
