//! Markdown 中 mermaid 图块渲染走查。

use std::cell::RefCell;

use forge_ui::diagrams::render::{render_svg, svg_size};
use forge_ui::diagrams::sizing::{
    DEFAULT_FONT_SIZE_PX, MAX_DISPLAY_WIDTH, MIN_EFFECTIVE_FONT_PX, display_bounds, min_font_size,
};
use forge_ui::diagrams::theme::DiagramTheme;
use forge_ui::experts_page::ExpertView;
use forge_ui::pages::PageId;
use forge_ui::skills_page::SkillView;
use forge_ui::Studio;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    App, ElementId, InputEvent, Modifiers, MouseMoveEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, Size, Window, point, px,
};

use crate::harness::{Scenario, Step, segment, settle_when};

use super::support::{
    click, expert_catalog_source, expect_mermaid_block_rendered, markdown_body, scenario,
    scenarios_on, select_skill, skill_catalog_source, skills_state, experts_state,
};

/// 元素 bounds 为浮点布局值，与像素级断言之间留亚像素容差。
const BOUNDS_TOLERANCE_PX: f32 = 1.5;

/// run-tasks 正文有两个 mermaid 块，`diagram` 各出现两次；
/// `find_all` 按 bounds 原点排序，首个即目标——正本第一块「调度流程」图。
fn first_diagram(window: &Window) -> Option<gpui_kit::base::test_support::ElementSnapshot> {
    window.find_all(ElementId::from("diagram")).into_iter().next()
}

fn mermaid_fence_body(source: &'static str) -> String {
    let body = markdown_body(source);
    let start = body.find("```mermaid").expect("正本缺 mermaid 块");
    let after_fence = body[start + "```mermaid".len()..]
        .strip_prefix('\n')
        .expect("mermaid 围栏后应换行");
    let end = after_fence.find("\n```").expect("mermaid 围栏未闭合");
    after_fence[..end].to_string()
}

fn settle_diagram_stable(describe: &'static str) -> Step {
    let last = RefCell::new(None);
    settle_when(describe, move |_, window, _| {
        let Some(bounds) = first_diagram(window).map(|snapshot| snapshot.bounds()) else {
            return false;
        };
        let mut seen = last.borrow_mut();
        let stable = *seen == Some(bounds);
        *seen = Some(bounds);
        stable
    })
}

/// 三档窗口宽共用的尺寸契约断言：从元素树读出容器宽与图 bounds，对照渲染器固有尺寸逐项钳制。
fn expect_run_tasks_sizing(tier: &'static str, fence: &'static str) -> Step {
    Step::Act {
        describe: "run-tasks 图尺寸契约断言",
        action: Box::new(move |_, window, cx| {
            let svg =
                render_svg(fence, &DiagramTheme::from_app(cx)).expect("run-tasks mermaid 渲染失败");
            let inherent = svg_size(&svg).expect("run-tasks svg 缺尺寸属性");
            let min_font = min_font_size(&svg, DEFAULT_FONT_SIZE_PX);
            let aspect = inherent.1 / inherent.0;
            let floor_w = inherent.0 * MIN_EFFECTIVE_FONT_PX / min_font;
            let container_w = window
                .find(ElementId::from("skill-content"))
                .bounds()
                .size
                .width
                .as_f32();
            let diagram = first_diagram(window)
                .expect("调度流程图未渲染")
                .bounds();
            // Scrollable 包装会把调用方设置的 `diagram-scroll` id 重写为调用点组合 id，
            // 元素树查不到滚动容器本身；溢出改用直接父容器 `markdown-body` 宽对照，
            // 可滚动性由横滚行为取证（派发滚动事件后图原点位移）兜底。
            let body_w = window
                .find(ElementId::from("markdown-body"))
                .bounds()
                .size
                .width
                .as_f32();
            let cap_h = window.viewport_size().height.as_f32() * 0.8;
            let display_w = diagram.size.width.as_f32();
            let display_h = diagram.size.height.as_f32();
            let eff_font = min_font * display_w / inherent.0;

            // 接线复刻：产品层用 min_w/max_w + w_full 表达契约，布局宽应为
            // clamp(容器宽, min_w, max_w)。min_w/max_w 取自同一纯函数（display_bounds），
            // 这里只验证「显示与计算一致」，不重复验算式本身。
            let bounds = display_bounds(
                &svg,
                inherent,
                window.viewport_size().height.as_f32(),
                DEFAULT_FONT_SIZE_PX,
            );
            let expected_w = bounds
                .max_w
                .min(bounds.min_w.max(container_w));
            assert!(
                (display_w - expected_w).abs() <= BOUNDS_TOLERANCE_PX,
                "[{tier}] 显示宽 {display_w} 偏离契约 clamp(容器宽 {container_w}, min_w {}, max_w {}) = {expected_w}",
                bounds.min_w,
                bounds.max_w
            );
            // 不放大：字号下限未钳制时显示宽不超过 min(固有宽, MAX_DISPLAY_WIDTH)。
            // run-tasks 图固有 2508px、最小字号 13px → 下限等效宽 ≈2122px > 900，
            // 契约取字号下限胜过宽度上限（spec 钳制式与 sizing 单测已钉此语义）。
            let floor_engaged = (display_w - floor_w).abs() <= BOUNDS_TOLERANCE_PX;
            assert!(
                floor_engaged
                    || display_w <= inherent.0.min(MAX_DISPLAY_WIDTH) + BOUNDS_TOLERANCE_PX,
                "[{tier}] 不放大失守：显示宽 {display_w} 超过 min(固有宽 {}, MAX_DISPLAY_WIDTH {MAX_DISPLAY_WIDTH}) 且未处于字号下限 {floor_w}",
                inherent.0
            );
            assert!(
                eff_font >= MIN_EFFECTIVE_FONT_PX - 0.05,
                "[{tier}] 显示字号 {eff_font} 低于下限 {MIN_EFFECTIVE_FONT_PX}"
            );
            let expected_h = display_w * aspect;
            assert!(
                (display_h - expected_h).abs() <= BOUNDS_TOLERANCE_PX,
                "[{tier}] 图高 {display_h} 未按固有高宽比随显示宽缩放（期望 {expected_h}）"
            );
            assert!(
                floor_engaged || display_h <= cap_h + BOUNDS_TOLERANCE_PX,
                "[{tier}] 图高 {display_h} 超过封顶 viewport×0.8={cap_h}"
            );
            if display_w > container_w + BOUNDS_TOLERANCE_PX {
                assert!(
                    body_w < display_w - BOUNDS_TOLERANCE_PX,
                    "[{tier}] 显示宽超过容器宽时应横向溢出正文容器：容器 {body_w} < 图宽 {display_w}"
                );
            } else {
                assert!(
                    display_w <= container_w + BOUNDS_TOLERANCE_PX,
                    "[{tier}] 显示宽 {display_w} 超过容器宽 {container_w}"
                );
            }
        }),
    }
}

/// 窄档横向滚动行为取证：把图滚入视口后在可见区派发横向滚轮事件，断言图随滚动位移。
fn expect_horizontal_scroll_shifts_diagram(tier: &'static str) -> Step {
    Step::Act {
        describe: "横向滚动行为取证：派发横滚事件并断言图位移",
        action: Box::new(move |_, window, cx| {
            // 与 harness 的滚动步骤一致：先移动指针建立 hover 命中，再派发滚轮事件。
            let move_pointer = |window: &mut Window, cx: &mut App, position: Point<Pixels>| {
                window
                    .dispatch_event(
                        MouseMoveEvent {
                            position,
                            modifiers: Modifiers::default(),
                            pressed_button: None,
                        }
                        .to_platform_input(),
                        cx,
                    );
                window.render_frame(cx);
            };
            let dispatch_scroll = |window: &mut Window, cx: &mut App, position, delta| {
                move_pointer(window, cx, position);
                window
                    .dispatch_event(
                        ScrollEvent {
                            position,
                            delta: ScrollDelta::Pixels(delta),
                            modifiers: Modifiers::default(),
                            ..Default::default()
                        }
                        .to_platform_input(),
                        cx,
                    );
                window.render_frame(cx);
            };
            // 窄档下图在视口外（正文未滚到图处）且图宽超出视口；
            // 命中点取 markdown-body 可见区内一点（正文滚动容器），先纵滚把图带入视口。
            let body_hit = |window: &Window| {
                let body = window
                    .find(ElementId::from("markdown-body"))
                    .bounds();
                let viewport = window.viewport_size();
                let y = body
                    .origin
                    .y
                    .as_f32()
                    .max(70.)
                    .min(viewport.height.as_f32() - 40.);
                point(px(body.origin.x.as_f32() + 40.), px(y))
            };
            for _ in 0..12 {
                let Some(bounds) = first_diagram(window).map(|snapshot| snapshot.bounds()) else {
                    panic!("[{tier}] 调度流程图未渲染");
                };
                let viewport = window.viewport_size();
                let visible = bounds.origin.y.as_f32() < viewport.height.as_f32() - 60.
                    && bounds.origin.y.as_f32() + bounds.size.height.as_f32() > 70.;
                if visible {
                    break;
                }
                let hit = body_hit(window);
                dispatch_scroll(window, cx, hit, point(px(0.), px(-600.)));
            }
            let diagram = first_diagram(window)
                .unwrap_or_else(|| panic!("[{tier}] 调度流程图未渲染"))
                .bounds();
            assert!(
                diagram.origin.y.as_f32() < window.viewport_size().height.as_f32(),
                "[{tier}] 12 次纵滚后图仍未进入视口：图 origin.y={}",
                diagram.origin.y.as_f32()
            );
            let before = diagram.origin.x.as_f32();
            // 横滚命中点取图可见区左缘（图右半可能已溢出视口）。
            let viewport = window.viewport_size();
            let hit = point(
                px(before.max(60.).min(viewport.width.as_f32() - 30.)),
                px(diagram.origin.y.as_f32().max(70.) + 40.),
            );
            // offset=0 时正向 x delta 是「向左滚」会被钳制；负 delta 向右滚出被裁的右半。
            dispatch_scroll(window, cx, hit, point(px(-240.), px(0.)));
            let after = first_diagram(window)
                .expect("调度流程图未渲染")
                .bounds()
                .origin
                .x
                .as_f32();
            assert!(
                after < before - 10.,
                "[{tier}] 横向滚动 -240px 后图原点未左移：{before} → {after}（滚动容器不可横滚）；hit {hit:?}；图 bounds {diagram:?}"
            );
        }),
    }
}

pub(super) fn scenarios() -> Vec<Scenario> {
    let expect_skills_mermaid_state = |studio: &Studio, _: &Window, cx: &App| {
        let state = skills_state(studio, cx);
        assert_eq!(state.view, SkillView::MarkdownPreview);
        assert_eq!(state.selected.as_deref(), Some("to-design"));
    };
    let expect_experts_mermaid_state = |studio: &Studio, _: &Window, cx: &App| {
        let state = experts_state(studio, cx);
        assert_eq!(studio.current_page(), PageId::Experts);
        assert_eq!(state.view, ExpertView::MarkdownPreview);
        assert_eq!(state.selected.as_deref(), Some("architect"));
    };
    let expect_run_tasks_mermaid_state = |studio: &Studio, _: &Window, cx: &App| {
        let state = skills_state(studio, cx);
        assert_eq!(state.view, SkillView::MarkdownPreview);
        assert_eq!(state.selected.as_deref(), Some("run-tasks"));
    };
    let run_tasks_fence: &'static str = Box::leak(
        mermaid_fence_body(skill_catalog_source("run-tasks")).into_boxed_str(),
    );
    let tier = |width: f32| Size {
        width: px(width),
        height: px(820.),
    };
    let skills = vec![
        scenario(
            "diagrams-skills-mermaid",
            vec![
                select_skill("to-design"),
                click(
                    "技能视图分段切换 → Markdown 预览",
                    segment("skills-view-seg", 1),
                ),
                Step::ExpectState(Box::new(expect_skills_mermaid_state)),
                expect_mermaid_block_rendered(skill_catalog_source("to-design")),
                Step::Snapshot("mermaid-flowchart"),
            ],
        ),
        scenario(
            "diagrams-skills-run-tasks",
            vec![
                select_skill("run-tasks"),
                click(
                    "技能视图分段切换 → Markdown 预览",
                    segment("skills-view-seg", 1),
                ),
                Step::ExpectState(Box::new(expect_run_tasks_mermaid_state)),
                expect_mermaid_block_rendered(skill_catalog_source("run-tasks")),
                settle_diagram_stable("首档（1180）布局收敛"),
                expect_run_tasks_sizing("w1180", run_tasks_fence),
                Step::Snapshot("mermaid-flowchart-run-tasks-w1180"),
                Step::Resize { size: tier(600.) },
                settle_diagram_stable("窄档（600）布局收敛"),
                expect_run_tasks_sizing("w600", run_tasks_fence),
                expect_horizontal_scroll_shifts_diagram("w600"),
                Step::Snapshot("mermaid-flowchart-run-tasks-w600-scrolled"),
                Step::Resize {
                    size: tier(1600.),
                },
                settle_diagram_stable("宽档（1600）布局收敛"),
                expect_run_tasks_sizing("w1600", run_tasks_fence),
                Step::Snapshot("mermaid-flowchart-run-tasks-w1600"),
            ],
        ),
    ];
    let experts = scenario(
        "diagrams-experts-mermaid",
        vec![
            Step::ExpectState(Box::new(expect_experts_mermaid_state)),
            expect_mermaid_block_rendered(expert_catalog_source("architect")),
            Step::Snapshot("mermaid-flowchart"),
        ],
    );
    let mut all = scenarios_on(PageId::Skills, skills);
    all.extend(scenarios_on(PageId::Experts, vec![experts]));
    all
}
