//! 连线画布走查：四态取色、悬浮高亮、列窗口展开更多、
//! scale 首帧窗口取证。画布经 WireCanvasState 直挂走查窗口，不进 Studio 页面。

#[path = "../fixtures.rs"]
pub(crate) mod fixtures;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use fixtures::tasks_of;
use forge_task::list::TaskCard;
use forge_ui::common::highlight::EdgeStatus;
use forge_ui::common::widgets::PillVariant;
use forge_ui::common::wire::{NODE_BATCH, WireCanvasState, WireEdge, WireModel, WireNode};
use gpui_kit::component::Root;
use gpui_kit::test::TestQueryExt as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, AsyncApp, Context, ElementId, Entity, InputEvent as _, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Render,
    SharedString, Size, Styled as _, Window, div, point, px, rgb,
};

use crate::harness::{
    Rgb, Step, expect_pixel, frame, output_dir, settle_when, snapshot, track_bg_task,
};

const WIRE_SIZE: Size<Pixels> = Size {
    width: px(1600.),
    height: px(1000.),
};

const CARD_SURFACE: Rgb = (0xff, 0xff, 0xff);
const CARD_BORDER: Rgb = (0xd4, 0xd8, 0xdf);
const HL_BG: Rgb = (0xf8, 0xfb, 0xff);
const HL_BORDER: Rgb = (0x93, 0xc5, 0xfd);
const HL_PASS_BG: Rgb = (0xf6, 0xfe, 0xf9);
const HL_PASS_BORDER: Rgb = (0x86, 0xef, 0xac);
const HL_WAIT_BG: Rgb = (0xff, 0xfd, 0xf5);
const HL_WAIT_BORDER: Rgb = (0xfc, 0xd3, 0x4d);
const HL_BLOCK_BG: Rgb = (0xff, 0xf8, 0xf8);
const HL_BLOCK_BORDER: Rgb = (0xfc, 0xa5, 0xa5);
const DIM_BLEND_BG: Rgb = (0xf8, 0xf9, 0xfa);

pub(super) struct WireHost {
    canvas: Entity<WireCanvasState>,
}

impl Render for WireHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0xf6_f7_f9))
            .p(px(24.))
            .child(self.canvas.clone())
    }
}

fn node(id: u64, label: &str, sub: Option<&str>) -> WireNode {
    WireNode::dag(id, label, label, sub.map(str::to_owned))
}

fn edge(from: u64, to: u64, status: EdgeStatus) -> WireEdge {
    WireEdge {
        from,
        to,
        from_status: status,
    }
}

/// 四态演示图：链 1→2→3→4→5（completed / other / blocked / other）+ 无关对 6→7。
fn showcase_model() -> WireModel {
    WireModel {
        nodes: vec![
            node(1, "链头 · 已完成", Some("fixture:complete")),
            node(2, "链中 · 进行中", Some("fixture:other")),
            node(3, "链上 · 受阻", Some("fixture:blocked")),
            node(4, "悬浮锚点", Some("fixture:anchor")),
            node(5, "链尾 · 下游", Some("fixture:down")),
            node(6, "无关源", None),
            node(7, "无关目标", None),
        ],
        edges: vec![
            edge(1, 2, EdgeStatus::Completed),
            edge(2, 3, EdgeStatus::Other),
            edge(3, 4, EdgeStatus::Blocked),
            edge(4, 5, EdgeStatus::Other),
            edge(6, 7, EdgeStatus::Other),
        ],
    }
}

fn anchor_model(upstream: Option<EdgeStatus>, downstream: bool) -> WireModel {
    let mut nodes = vec![node(1, "悬浮锚点", Some("anchor"))];
    let mut edges = Vec::new();
    if let Some(status) = upstream {
        nodes.insert(0, node(2, "上游节点", Some("upstream")));
        edges.push(edge(2, 1, status));
    }
    if downstream {
        nodes.push(node(3, "下游节点", Some("down")));
        edges.push(edge(1, 3, EdgeStatus::Other));
    }
    nodes.push(node(6, "无关源", None));
    nodes.push(node(7, "无关目标", None));
    edges.push(edge(6, 7, EdgeStatus::Other));
    WireModel { nodes, edges }
}

fn window_model(total: u64) -> WireModel {
    WireModel {
        nodes: (1..=total)
            .map(|id| node(id, &format!("列节点 {id}"), None))
            .collect(),
        edges: Vec::new(),
    }
}

fn card_id(id: u64) -> ElementId {
    ElementId::from(SharedString::from(format!("node-{id}")))
}

type CanvasSlot = Rc<RefCell<Option<Entity<WireCanvasState>>>>;

// managed tooltip 500ms 显示延迟且不注册可查询元素：悬停后 ≥700ms 且整帧变化才采样。
thread_local! {
    static TOOLTIP_HOVER_AT: std::cell::Cell<Option<Instant>> =
        const { std::cell::Cell::new(None) };
    static TOOLTIP_FRAME_BASELINE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn frame_checksum(window: &mut Window) -> Result<u64, String> {
    let image = window
        .render_to_image()
        .map_err(|error| format!("取证渲染失败：{error}"))?;
    let mut checksum = 0u64;
    let mut y = 0u32;
    while y < image.height() {
        let mut x = 0u32;
        while x < image.width() {
            checksum = checksum
                .wrapping_mul(31)
                .wrapping_add(u64::from(u32::from_ne_bytes(image.get_pixel(x, y).0)));
            x += 7;
        }
        y += 7;
    }
    Ok(checksum)
}

fn tooltip_window_reached(window: &mut Window) -> Result<bool, String> {
    let Some(hover_at) = TOOLTIP_HOVER_AT.with(std::cell::Cell::get) else {
        return Ok(false);
    };
    if hover_at.elapsed() < std::time::Duration::from_millis(700) {
        return Ok(false);
    }
    Ok(TOOLTIP_FRAME_BASELINE.with(std::cell::Cell::get) != frame_checksum(window)?)
}

pub(super) struct WireWindow {
    handle: gpui_kit::AnyWindowHandle,
}

pub(super) async fn open_wire_window(
    model: WireModel,
    cx: &mut AsyncApp,
) -> Result<WireWindow, String> {
    let slot: CanvasSlot = Rc::new(RefCell::new(None));
    let captured = Rc::clone(&slot);
    let opening = cx.update(|cx| {
        gpui_kit::open_window(
            forge_ui::studio_window_options(WIRE_SIZE),
            cx,
            move |window, cx| {
                let canvas = cx.new(|cx| WireCanvasState::new(model, cx));
                *captured.borrow_mut() = Some(canvas.clone());
                let host = cx.new(|_| WireHost { canvas });
                cx.new(|cx| Root::new(host, window, cx))
            },
        )
    });
    let (handle, _) = opening
        .await
        .map_err(|error| format!("连线画布走查窗口未打开：{error}"))?;
    handle
        .update(cx, |_, window, cx| frame(window, cx))
        .map_err(|error| format!("连线画布首帧失败：{error}"))?;
    Ok(WireWindow { handle })
}

impl WireWindow {
    /// 指针停靠到窗口角：跨场景复用同一物理光标，上一场景遗留的悬浮位置
    /// 会让新窗口的卡片直接进入高亮态，取证前先移出画布。
    pub(super) fn park_pointer(&self, cx: &mut AsyncApp) -> Result<(), String> {
        self.handle
            .update(cx, |_, window, cx| {
                window.dispatch_event(
                    MouseMoveEvent {
                        position: point(px(2.), px(2.)),
                        modifiers: gpui_kit::Modifiers::default(),
                        pressed_button: None,
                    }
                    .to_platform_input(),
                    cx,
                );
                frame(window, cx);
            })
            .map_err(|error| format!("停靠指针失败：{error}"))
    }

    pub(super) fn hover_card(&self, id: u64, cx: &mut AsyncApp) -> Result<(), String> {
        self.handle
            .update(cx, |_, window, cx| {
                let position = window
                    .try_find(card_id(id))
                    .ok_or_else(|| format!("悬浮目标节点 node-{id} 不在元素树中"))?
                    .bounds()
                    .center();
                window.dispatch_event(
                    MouseMoveEvent {
                        position,
                        modifiers: gpui_kit::Modifiers::default(),
                        pressed_button: None,
                    }
                    .to_platform_input(),
                    cx,
                );
                frame(window, cx);
                Ok(())
            })
            .map_err(|error| format!("悬浮节点卡失败：{error}"))?
    }

    pub(super) fn render_count(&self, cx: &mut AsyncApp) -> Result<usize, String> {
        self.handle
            .update(cx, |_, window, _| {
                window
                    .elements()
                    .into_iter()
                    // 只数节点卡本身：卡内 -lid / -title / -meta 子行共享 node- 前缀，
                    // 前缀过滤会把窗口内 20 张卡数成 60（测试口径缺陷，非窗口失效）。
                    .filter(|element| {
                        let Some(id) = element.path().last() else {
                            return false;
                        };
                        let name = id.to_string();
                        name.strip_prefix("node-")
                            .is_some_and(|rest| !rest.is_empty() && rest.parse::<u64>().is_ok())
                    })
                    .count()
            })
            .map_err(|error| format!("统计渲染节点数失败：{error}"))
    }

    pub(super) fn probe(
        &self,
        cx: &mut AsyncApp,
        id: u64,
        dx: Pixels,
        dy: Pixels,
        expected: Rgb,
    ) -> Result<(), String> {
        self.handle
            .update(cx, |_, window, cx| {
                let bounds = window
                    .try_find(card_id(id))
                    .ok_or_else(|| format!("取色探针元素 node-{id} 不在元素树中"))?
                    .bounds();
                expect_pixel(
                    window,
                    cx,
                    point(bounds.left() + dx, bounds.top() + dy),
                    expected,
                );
                Ok(())
            })
            .map_err(|error| format!("取色探针失败：{error}"))?
    }

    pub(super) fn snap(
        &self,
        cx: &mut AsyncApp,
        scenario: &'static str,
        name: &'static str,
    ) -> Result<(), String> {
        self.handle
            .update(cx, |_, window, cx| {
                snapshot(window, cx, &output_dir(), scenario, name);
            })
            .map_err(|error| format!("连线画布截图失败：{error}"))
    }

    pub(super) fn click_more(&self, cx: &mut AsyncApp) -> Result<(), String> {
        self.handle
            .update(cx, |_, window, cx| {
                let position = window
                    .try_find(ElementId::from("wire-more"))
                    .ok_or_else(|| "展开更多按钮不在元素树中".to_owned())?
                    .bounds()
                    .center();
                window.dispatch_event(
                    MouseMoveEvent {
                        position,
                        modifiers: gpui_kit::Modifiers::default(),
                        pressed_button: None,
                    }
                    .to_platform_input(),
                    cx,
                );
                window.dispatch_event(
                    MouseDownEvent {
                        button: MouseButton::Left,
                        position,
                        modifiers: gpui_kit::Modifiers::default(),
                        click_count: 1,
                        first_mouse: false,
                    }
                    .to_platform_input(),
                    cx,
                );
                window.dispatch_event(
                    MouseUpEvent {
                        button: MouseButton::Left,
                        position,
                        modifiers: gpui_kit::Modifiers::default(),
                        click_count: 1,
                    }
                    .to_platform_input(),
                    cx,
                );
                frame(window, cx);
                Ok(())
            })
            .map_err(|error| format!("点击展开更多失败：{error}"))?
    }

    pub(super) fn render_elapsed(&self, cx: &mut AsyncApp) -> Result<std::time::Duration, String> {
        self.handle
            .update(cx, |_, window, _| {
                let started = Instant::now();
                let _ = window
                    .render_to_image()
                    .map_err(|error| format!("连线画布渲染帧失败：{error}"))?;
                Ok::<_, String>(started.elapsed())
            })
            .map_err(|error| format!("测量连线画布帧耗时失败：{error}"))?
    }

    pub(super) fn close(self, cx: &mut AsyncApp) -> Result<(), String> {
        self.handle
            .update(cx, |_, window, _| window.remove_window())
            .map_err(|error| format!("关闭连线画布走查窗口失败：{error}"))
    }
}

async fn run_wire_canvas(cx: &mut AsyncApp) -> Result<(), String> {
    let default_window = open_wire_window(showcase_model(), cx).await?;
    default_window.park_pointer(cx)?;
    default_window.probe(cx, 4, px(6.), px(6.), CARD_SURFACE)?;
    default_window.probe(cx, 4, px(0.), px(29.), CARD_BORDER)?;
    default_window.snap(cx, "wire-canvas", "wire-canvas-default")?;
    default_window.close(cx)?;

    let hl_window = open_wire_window(anchor_model(None, true), cx).await?;
    hl_window.hover_card(1, cx)?;
    hl_window.probe(cx, 3, px(6.), px(6.), HL_BG)?;
    hl_window.probe(cx, 3, px(0.), px(29.), HL_BORDER)?;
    hl_window.probe(cx, 6, px(6.), px(6.), DIM_BLEND_BG)?;
    hl_window.snap(cx, "wire-canvas", "wire-canvas-hl")?;
    hl_window.close(cx)?;

    for (name, status, bg, border) in [
        (
            "wire-canvas-hl-pass",
            EdgeStatus::Completed,
            HL_PASS_BG,
            HL_PASS_BORDER,
        ),
        (
            "wire-canvas-hl-wait",
            EdgeStatus::Other,
            HL_WAIT_BG,
            HL_WAIT_BORDER,
        ),
        (
            "wire-canvas-hl-block",
            EdgeStatus::Blocked,
            HL_BLOCK_BG,
            HL_BLOCK_BORDER,
        ),
    ] {
        let window = open_wire_window(anchor_model(Some(status), false), cx).await?;
        window.hover_card(1, cx)?;
        window.probe(cx, 2, px(6.), px(6.), bg)?;
        window.probe(cx, 2, px(0.), px(29.), border)?;
        window.snap(cx, "wire-canvas", name)?;
        window.close(cx)?;
    }

    let hover_window = open_wire_window(showcase_model(), cx).await?;
    hover_window.hover_card(4, cx)?;
    hover_window.probe(cx, 4, px(6.), px(6.), HL_BG)?;
    hover_window.probe(cx, 1, px(6.), px(6.), HL_PASS_BG)?;
    hover_window.probe(cx, 2, px(6.), px(6.), HL_WAIT_BG)?;
    hover_window.probe(cx, 3, px(6.), px(6.), HL_BLOCK_BG)?;
    hover_window.probe(cx, 6, px(6.), px(6.), DIM_BLEND_BG)?;
    hover_window.snap(cx, "wire-canvas", "wire-canvas-hover")?;
    hover_window.close(cx)?;

    let expand_window = open_wire_window(window_model(45), cx).await?;
    let first_frame = expand_window.render_count(cx)?;
    crate::harness::probe_eq!(
        first_frame,
        NODE_BATCH,
        "首帧渲染节点数应为列窗口上限 20，实际 {first_frame}"
    );
    expand_window.snap(cx, "wire-canvas", "wire-canvas-window")?;
    expand_window.click_more(cx)?;
    crate::harness::probe_eq!(expand_window.render_count(cx)?, 40, "展开更多第一批放量 20");
    expand_window.click_more(cx)?;
    let expanded = expand_window.render_count(cx)?;
    crate::harness::probe_eq!(expanded, 45, "第二批放量后渲染全量 45 个节点");
    expand_window.snap(cx, "wire-canvas", "wire-canvas-window-expanded")?;
    expand_window.close(cx)
}

fn wire_canvas_scenario() -> crate::harness::Scenario {
    let result: Rc<RefCell<Option<Result<(), String>>>> = Rc::default();
    let run_shots = {
        let result = Rc::clone(&result);
        Step::Act {
            describe: "连线画布四态开窗：悬浮驱动 + 取色探针 + 截图",
            action: Box::new(move |_, _, cx| {
                let result = Rc::clone(&result);
                let task = cx.spawn(async move |cx| {
                    let outcome = run_wire_canvas(cx).await;
                    *result.borrow_mut() = Some(outcome);
                });
                track_bg_task(task);
            }),
        }
    };
    let wait_done = settle_when("连线画布全部取证收敛", {
        let result = Rc::clone(&result);
        move |_, _, _| result.borrow().is_some()
    });
    let verify = Step::ExpectState(Box::new(move |_, _, _| match result.borrow_mut().take() {
        Some(Ok(())) => {}
        Some(Err(message)) => panic!("{message}"),
        None => panic!("wire-canvas 后台任务未回传结果"),
    }));
    crate::harness::Scenario {
        name: "wire-canvas",
        size: WIRE_SIZE,
        steps: vec![run_shots, wait_done, verify],
        ignored: false,
    }
}

pub(super) fn scale_wire_model(cards: &[TaskCard]) -> WireModel {
    let status_of: HashMap<(&str, &str), &str> = cards
        .iter()
        .map(|card| {
            (
                (card.slug.as_str(), card.local_id.as_str()),
                card.task_status.as_str(),
            )
        })
        .collect();
    let mut key_to_id: HashMap<(&str, &str), u64> = HashMap::new();
    let mut nodes = Vec::with_capacity(cards.len());
    for (index, card) in cards.iter().enumerate() {
        let id = (index + 1) as u64;
        key_to_id.insert((card.slug.as_str(), card.local_id.as_str()), id);
        nodes.push(WireNode::dag(
            id,
            card.local_id.clone(),
            card.title.clone(),
            None,
        ));
    }
    let edge_status = |task_status: &str| match task_status {
        "completed" => EdgeStatus::Completed,
        "blocked" => EdgeStatus::Blocked,
        _ => EdgeStatus::Other,
    };
    let mut edges = Vec::new();
    for card in cards {
        for prerequisite in &card.prerequisites {
            let Some(from) =
                key_to_id.get(&(prerequisite.slug.as_str(), prerequisite.local_id.as_str()))
            else {
                continue;
            };
            let to = key_to_id[&(card.slug.as_str(), card.local_id.as_str())];
            edges.push(WireEdge {
                from: *from,
                to,
                from_status: edge_status(
                    status_of
                        .get(&(prerequisite.slug.as_str(), prerequisite.local_id.as_str()))
                        .copied()
                        .unwrap_or("other"),
                ),
            });
        }
    }
    WireModel { nodes, edges }
}

fn wire_scale_scenario() -> crate::harness::Scenario {
    let result: Rc<RefCell<Option<Result<(), String>>>> = Rc::default();
    let run_scale = {
        let result = Rc::clone(&result);
        Step::Act {
            describe: "规模造数器出规模画布：首帧节点数 ≤ 20 与首帧时长取证",
            action: Box::new(move |_, _, cx| {
                let result = Rc::clone(&result);
                let task = cx.spawn(async move |cx| {
                    let outcome: Result<(), String> = async {
                        let started = Instant::now();
                        let env = fixtures::FixtureEnv::create();
                        let build = fixtures::scale::fx_scale_real(&env);
                        let cards = tasks_of(&env, "scale-tasks-0");
                        if cards.len() <= NODE_BATCH {
                            return Err(format!(
                                "scale 容器任务数应超出列窗口上限：{} ≤ {NODE_BATCH}",
                                cards.len()
                            ));
                        }
                        let fixture_elapsed = started.elapsed();

                        let model = scale_wire_model(&cards);
                        let frame_started = Instant::now();
                        let window = open_wire_window(model, cx).await?;
                        let first_frame = window.render_count(cx)?;
                        let first_frame_elapsed = frame_started.elapsed();
                        if first_frame > NODE_BATCH {
                            let _ = window.close(cx);
                            return Err(format!(
                                "首帧渲染节点数应 ≤ 列窗口上限：{first_frame} > {NODE_BATCH}"
                            ));
                        }
                        window.snap(cx, "wire-scale", "wire-scale-first-frame")?;
                        let mut clicks = 0;
                        while window.render_count(cx)? < cards.len() && clicks < 5 {
                            window.click_more(cx)?;
                            clicks += 1;
                        }
                        let total = window.render_count(cx)?;
                        if total != cards.len() {
                            let _ = window.close(cx);
                            return Err(format!(
                                "逐批展开后渲染节点数 = 容器任务数：{total} != {}（{clicks} 次展开）",
                                cards.len()
                            ));
                        }
                        window.close(cx)?;

                        println!(
                            "wire-scale 取证：造数 {:?}（specs {:?} / tasks {:?} / bugs {:?}）；\
                             首帧 {first_frame} 节点（上限 {NODE_BATCH}）首帧时长 {:?}；容器任务 {total}",
                            build.elapsed,
                            build.specs_elapsed,
                            build.tasks_elapsed,
                            build.bugs_elapsed,
                            first_frame_elapsed,
                        );
                        let _ = fixture_elapsed;
                        Ok(())
                    }
                    .await;
                    *result.borrow_mut() = Some(outcome);
                });
                track_bg_task(task);
            }),
        }
    };
    let wait_done = settle_when("wire-scale 取证收敛", {
        let result = Rc::clone(&result);
        move |_, _, _| result.borrow().is_some()
    });
    let verify = Step::ExpectState(Box::new(move |_, _, _| match result.borrow_mut().take() {
        Some(Ok(())) => {}
        Some(Err(message)) => panic!("{message}"),
        None => panic!("wire-scale 后台任务未回传结果"),
    }));
    crate::harness::Scenario {
        name: "wire-scale",
        size: WIRE_SIZE,
        steps: vec![run_scale, wait_done, verify],
        ignored: true,
    }
}

/// 任务卡 / DAG 卡 / AC 卡版式演示图：各 kind 一张卡；任务卡带状态胶囊与
/// 元信息；AC 卡带超长判据文本（两行省略验证）。
fn card_layout_model() -> WireModel {
    WireModel {
        nodes: vec![
            WireNode::task(
                1,
                "4.1",
                Some((PillVariant::Green, "已完成".to_owned())),
                "AC 连线任务卡标题",
                Some("专家 · ab12cd34".to_owned()),
            ),
            WireNode::dag(2, "7.2", "DAG 任务卡标题", Some("专家 · 档位".to_owned())),
            WireNode::ac(
                3,
                "AC-1.1",
                None,
                "AC 卡正文判据文本超长溢出验证——判据文本重复以测两行省略行为 \
                 判据文本重复以测两行省略行为判据文本重复以测两行省略行为 \
                 判据文本重复以测两行省略行为判据文本重复以测两行省略行为 \
                 判据文本重复以测两行省略行为判据文本重复以测两行省略行为",
            ),
        ],
        edges: vec![edge(1, 3, EdgeStatus::Other)],
    }
}

fn same_row(
    a: gpui_kit::Bounds<Pixels>,
    b: gpui_kit::Bounds<Pixels>,
    what: &str,
) -> Result<(), String> {
    let dy = (a.center().y - b.center().y).abs();
    if dy > px(4.) {
        return Err(format!("{what} 应在同一行（中心 Y 差 {dy:?}）"));
    }
    Ok(())
}

fn check_wire_card_two_row_layout(window: &mut Window) -> Result<(), String> {
    let eid = |key: &str| ElementId::from(SharedString::from(key.to_owned()));
    let find_bounds = |key: &str| {
        window
            .try_find(eid(key))
            .map(|element| element.bounds())
            .ok_or_else(|| format!("{key} 不在元素树中"))
    };
    let title = find_bounds("node-task-1-title")?;
    let pill = find_bounds("tag-已完成")?;
    same_row(title, pill, "任务卡标题与状态胶囊")?;
    if pill.origin.x < title.origin.x {
        return Err("状态胶囊应在标题右方".to_owned());
    }
    let lid = find_bounds("node-task-1-lid")?;
    let meta = find_bounds("node-task-1-meta")?;
    same_row(lid, meta, "任务卡 local_id 与元信息")?;
    if lid.origin.y < title.origin.y + title.size.height {
        return Err("次行应在标题行之下".to_owned());
    }
    let dag_title = find_bounds("node-2-title")?;
    let dag_lid = find_bounds("node-2-lid")?;
    if dag_lid.origin.y < dag_title.origin.y + dag_title.size.height {
        return Err("DAG 卡次行应在标题行之下".to_owned());
    }
    if window.try_find(eid("node-ac-3-ev")).is_some() {
        return Err("AC 卡不应再渲染证据行（无「暂无证据」）".to_owned());
    }
    let text = find_bounds("node-ac-3-text")?;
    if text.size.height > px(40.) {
        return Err(format!(
            "AC 卡正文应两行省略（高度 ≤ 两行），实测 {:?}",
            text.size
        ));
    }
    Ok(())
}

fn wire_card_layout_scenario() -> crate::harness::Scenario {
    let result: Rc<RefCell<Option<Result<(), String>>>> = Rc::default();
    let run_layout = {
        let result = Rc::clone(&result);
        Step::Act {
            describe: "节点卡版式：任务卡首行标题…胶囊、次行可读信息；AC 卡两行省略无证据行",
            action: Box::new(move |_, _, cx| {
                let result = Rc::clone(&result);
                let task = cx.spawn(async move |cx| {
                    let outcome: Result<(), String> = async {
                        let window = open_wire_window(card_layout_model(), cx).await?;
                        let check_result = window
                            .park_pointer(cx)
                            .and_then(|()| {
                                window
                                    .handle
                                    .update(cx, |_, window, _| {
                                        check_wire_card_two_row_layout(window)
                                    })
                                    .map_err(|error| format!("节点卡版式更新失败：{error}"))?
                            })
                            .and_then(|()| {
                                window.snap(cx, "wire-card-layout", "wire-card-layout-two-row")
                            });
                        if let Err(error) = check_result {
                            let _ = window.close(cx);
                            return Err(error);
                        }
                        // AC 卡正文两行省略，悬停出 tooltip 全文。
                        let hover_result = window
                            .handle
                            .update(cx, |_, window, cx| {
                                TOOLTIP_FRAME_BASELINE
                                    .with(|cell| cell.set(frame_checksum(window).unwrap_or(0)));
                                let position = window
                                    .try_find(ElementId::from("node-ac-3-text"))
                                    .ok_or_else(|| "node-ac-3-text 不在元素树中".to_owned())?
                                    .bounds()
                                    .center();
                                TOOLTIP_HOVER_AT.with(|cell| cell.set(Some(Instant::now())));
                                window.dispatch_event(
                                    MouseMoveEvent {
                                        position,
                                        modifiers: gpui_kit::Modifiers::default(),
                                        pressed_button: None,
                                    }
                                    .to_platform_input(),
                                    cx,
                                );
                                frame(window, cx);
                                Ok(())
                            })
                            .map_err(|error| format!("悬浮 AC 卡正文失败：{error}"))?;
                        if let Err(error) = hover_result {
                            let _ = window.close(cx);
                            return Err(error);
                        }
                        loop {
                            let reached = window
                                .handle
                                .update(cx, |_, window, cx| {
                                    frame(window, cx);
                                    tooltip_window_reached(window)
                                })
                                .map_err(|error| format!("tooltip 采样更新失败：{error}"))??;
                            if reached {
                                break;
                            }
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(50))
                                .await;
                        }
                        window.snap(cx, "wire-card-layout", "wire-card-layout-ac-tooltip")?;
                        window.close(cx)
                    }
                    .await;
                    *result.borrow_mut() = Some(outcome);
                });
                track_bg_task(task);
            }),
        }
    };
    let wait_done = settle_when("节点卡版式取证收敛", {
        let result = Rc::clone(&result);
        move |_, _, _| result.borrow().is_some()
    });
    let verify = Step::ExpectState(Box::new(move |_, _, _| match result.borrow_mut().take() {
        Some(Ok(())) => {}
        Some(Err(message)) => panic!("{message}"),
        None => panic!("wire-card-layout 后台任务未回传结果"),
    }));
    crate::harness::Scenario {
        name: "wire-card-layout",
        size: WIRE_SIZE,
        steps: vec![run_layout, wait_done, verify],
        ignored: false,
    }
}

pub(super) fn scenarios() -> Vec<crate::harness::Scenario> {
    vec![
        wire_canvas_scenario(),
        wire_card_layout_scenario(),
        wire_scale_scenario(),
    ]
}
