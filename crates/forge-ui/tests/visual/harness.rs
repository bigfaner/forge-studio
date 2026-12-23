//! 进程内视觉走查：真实 Application + 真窗口驱动场景，render_to_image 出 PNG。
//! 运行：cargo test -p forge-ui --test visual_walkthrough -- --run
#![cfg(test)]

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    App, AppContext as _, AsyncApp, Bounds, ElementId, InputEvent, Keystroke, Modifiers,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, Size, Window, point, px,
};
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

fn color_near(actual: image::Rgba<u8>, expected: Rgb) -> bool {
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

fn dispatch<E: InputEvent>(window: &mut Window, event: E, cx: &mut App) {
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

fn scroll(window: &mut Window, at: &Anchor, delta: Point<Pixels>, cx: &mut App) {
    frame(window, cx);
    let position = resolve(window, at);
    move_pointer(window, position, false, cx);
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

fn keystrokes(window: &mut Window, text: &str, cx: &mut App) {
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

fn bounds_document(window: &Window) -> serde_json::Value {
    let viewport = window.viewport_size();
    let mut elements = serde_json::Map::new();
    for element in window.elements() {
        if !element.visible() {
            continue;
        }
        let Some(id) = element.path().last() else {
            continue;
        };
        let bounds = element.bounds();
        let rect = serde_json::json!([
            bounds.origin.x.as_f32(),
            bounds.origin.y.as_f32(),
            bounds.size.width.as_f32(),
            bounds.size.height.as_f32(),
        ]);
        elements
            .entry(id.to_string())
            .or_insert_with(|| serde_json::Value::Array(Vec::new()))
            .as_array_mut()
            .expect("bounds 旁表按数组累积")
            .push(rect);
    }
    serde_json::json!({
        "viewport": [viewport.width.as_f32(), viewport.height.as_f32()],
        "elements": elements,
    })
}

pub(crate) fn snapshot(
    window: &mut Window,
    cx: &mut App,
    out: &Path,
    scenario: &str,
    name: &str,
) -> PathBuf {
    frame(window, cx);
    let image = window
        .render_to_image()
        .expect("真实窗口 render_to_image 失败");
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
            snapshot(window, cx, out, scenario, name);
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
    let opening = cx.update(|cx| {
        gpui_kit::open_window(studio_window_options(size), cx, |window, cx| {
            cx.new(|cx| Studio::new(window, cx))
        })
    });
    let (handle, studio) = opening.await.expect("走查窗口未打开");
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
    eprintln!("walkthrough scenario: {}", scenario.name);
    take_recorded_failures();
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
        Err(failures.join("；"))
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

pub(crate) const VIEW_HEADER_PROBE: Point<Pixels> = point(px(700.), px(59.));

pub(crate) const HEADER_BACKGROUND: Rgb = (0xff, 0xff, 0xff);
