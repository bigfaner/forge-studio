//! Markdown 中 mermaid 图块渲染走查。

use std::cell::RefCell;
use std::path::PathBuf;

use forge_ui::Studio;
use forge_ui::common::dialogs::{DocFile, DocSequenceState, doc_sequence_dialog};
use forge_ui::diagrams::render::{render_svg, svg_size};
use forge_ui::diagrams::sizing::{
    DEFAULT_FONT_SIZE_PX, MAX_DISPLAY_WIDTH, MIN_EFFECTIVE_FONT_PX, display_bounds, min_font_size,
};
use forge_ui::diagrams::theme::DiagramTheme;
use forge_ui::experts_page::ExpertView;
use forge_ui::pages::PageId;
use forge_ui::skills_page::SkillView;

use gpui_kit::component::theme::Theme;
use gpui_kit::component::{ActiveTheme as _, ThemeMode, WindowExt as _};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    App, ElementId, InputEvent, Modifiers, MouseMoveEvent, Pixels, Point, ScrollDelta, ScrollEvent,
    SharedString, Size, Window, point, px,
};

use crate::harness::{
    MIN_NON_CANVAS_RATIO, Scenario, Step, element_pixel_rect, hex_rgb, non_canvas_ratio,
    sample_when, segment, settle_when,
};

use super::support::{
    click, expect_mermaid_block_rendered, expert_catalog_source, experts_state, markdown_body,
    scenario, scenario_at, scenarios_on, select_skill, skill_catalog_source, skills_state,
};

const SCHEDULE_MANAGE_SPEC_DOC: &str =
    include_str!("../../../../../.forge/specs/studio-schedule-manage/spec.md");

const DIAGRAM_WALKTHROUGH_SIZE: Size<Pixels> = Size {
    width: px(1600.),
    height: px(820.),
};

const SCHEDULE_QUOTED_EDGES: &[&str] = &[
    "无活跃队列（紧凑单行空态）",
    "有 1..N 条并行活跃队列",
    "新建队列",
    "点击规格项",
    "复制单条队列信息",
    "加入队列",
    "拖拽或上移/下移未完成规格",
    "移出规格（非末项）",
    "停止队列",
    "claim_task（hook 自动注入 cwd）",
    "展开折叠区",
];

/// 元素 bounds 为浮点布局值，与像素级断言之间留亚像素容差。
const BOUNDS_TOLERANCE_PX: f32 = 1.5;

/// `find_all` 按 bounds 原点排序，首个即正本第一块「调度流程」图。
fn first_diagram(window: &Window) -> Option<gpui_kit::base::test_support::ElementSnapshot> {
    window
        .find_all(ElementId::from("diagram"))
        .into_iter()
        .next()
}

fn mermaid_fence_body_raw(markdown: &str) -> String {
    let start = markdown.find("```mermaid").expect("文档缺 mermaid 块");
    let after_fence = markdown[start + "```mermaid".len()..]
        .strip_prefix('\n')
        .or_else(|| markdown[start + "```mermaid".len()..].strip_prefix("\r\n"))
        .expect("mermaid 围栏后应换行");
    let end = after_fence
        .find("\n```")
        .or_else(|| after_fence.find("\r\n```"))
        .expect("mermaid 围栏未闭合");
    after_fence[..end].to_string()
}

fn mermaid_fence_body(source: &'static str) -> String {
    mermaid_fence_body_raw(markdown_body(source))
}

fn switch_to_dark_theme() -> Vec<Step> {
    vec![
        Step::Act {
            describe: "切换暗色主题",
            action: Box::new(|_, _, cx| Theme::change(ThemeMode::Dark, None, cx)),
        },
        settle_when("暗色主题生效", |_, _, cx| cx.theme().mode.is_dark()),
    ]
}

fn restore_light_theme() -> Vec<Step> {
    vec![
        Step::Act {
            describe: "恢复亮色主题",
            action: Box::new(|_, _, cx| {
                Theme::change(ThemeMode::Light, None, cx);
                forge_ui::apply_studio_theme(cx);
            }),
        },
        settle_when("亮色主题恢复", |_, _, cx| !cx.theme().mode.is_dark()),
    ]
}

fn settle_diagram_rendered_for_theme(describe: &'static str, expected_dark: bool) -> Step {
    sample_when(describe, move |window, cx| {
        if cx.theme().mode.is_dark() != expected_dark {
            return false;
        }
        let Some(diagram) = first_diagram(window) else {
            return false;
        };
        let bounds = diagram.bounds();
        let canvas = hex_rgb(&DiagramTheme::from_app(cx).to_lib_theme().background);
        let image = window
            .render_to_image()
            .expect("网格采样 render_to_image 失败");
        let Some(rect) = element_pixel_rect(&image, window.viewport_size(), bounds) else {
            let viewport = window.viewport_size();
            let hit = point(
                px(bounds
                    .origin
                    .x
                    .as_f32()
                    .max(60.)
                    .min(viewport.width.as_f32() - 40.)),
                px(viewport.height.as_f32() * 0.6),
            );
            window.dispatch_event(
                MouseMoveEvent {
                    position: hit,
                    modifiers: Modifiers::default(),
                    pressed_button: None,
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let dy = if bounds.origin.y.as_f32() > viewport.height.as_f32() {
                px(-400.)
            } else {
                px(400.)
            };
            window.dispatch_event(
                ScrollEvent {
                    position: hit,
                    delta: ScrollDelta::Pixels(point(px(0.), dy)),
                    modifiers: Modifiers::default(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            return false;
        };
        let corner_x = (rect.0 + 2).min(image.width().saturating_sub(1));
        let corner_y = (rect.1 + 2).min(image.height().saturating_sub(1));
        let corner = image.get_pixel(corner_x, corner_y).0;
        let max_channel_diff = corner[0]
            .abs_diff(canvas.0)
            .max(corner[1].abs_diff(canvas.1))
            .max(corner[2].abs_diff(canvas.2));
        if max_channel_diff > 24 {
            return false;
        }
        non_canvas_ratio(&image, rect, canvas) >= MIN_NON_CANVAS_RATIO
    })
}

fn normalize_label(label: &str) -> String {
    label
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect()
}

fn strip_xml_tags(tagged: &str) -> String {
    let mut text = String::new();
    let mut rest = tagged;
    while let Some(open) = rest.find('<') {
        text.push_str(&rest[..open]);
        let after = &rest[open..];
        let Some(close) = after.find('>') else {
            break;
        };
        rest = &after[close + 1..];
    }
    text.push_str(rest);
    normalize_label(&text)
}

fn svg_text_contents(svg: &str) -> Vec<String> {
    let mut texts = Vec::new();
    let mut rest = svg;
    while let Some(open) = rest.find("<text") {
        let after_tag = &rest[open..];
        let Some(tag_end) = after_tag.find('>') else {
            break;
        };
        let body = &after_tag[tag_end + 1..];
        let Some(close) = body.find("</text>") else {
            break;
        };
        let content = strip_xml_tags(&body[..close]);
        if !content.is_empty() {
            texts.push(content);
        }
        rest = &body[close + "</text>".len()..];
    }
    texts
}

fn scroll_first_diagram_top_into_view(describe: &'static str, extra_down_px: f32) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, window, cx| {
            let scroll_once = |window: &mut Window, cx: &mut App, delta_y: f32| {
                let body = window.find(ElementId::from("markdown-body")).bounds();
                let viewport = window.viewport_size();
                let hit = point(
                    px(body.origin.x.as_f32() + 80.),
                    px(viewport.height.as_f32() * 0.5),
                );
                window.dispatch_event(
                    MouseMoveEvent {
                        position: hit,
                        modifiers: Modifiers::default(),
                        pressed_button: None,
                    }
                    .to_platform_input(),
                    cx,
                );
                window.render_frame(cx);
                window.dispatch_event(
                    ScrollEvent {
                        position: hit,
                        delta: ScrollDelta::Pixels(point(px(0.), px(delta_y))),
                        modifiers: Modifiers::default(),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                window.render_frame(cx);
            };
            for _ in 0..8 {
                let Some(diagram) = first_diagram(window) else {
                    break;
                };
                let top_y = diagram.bounds().origin.y.as_f32();
                if top_y <= 150. {
                    break;
                }
                scroll_once(window, cx, -(top_y - 140.).min(320.));
            }
            if extra_down_px > 0. {
                scroll_once(window, cx, -extra_down_px);
            }
        }),
    }
}

fn expect_svg_edge_labels_and_canvas_mask(
    describe: &'static str,
    fence: &'static str,
    expected_edges: &'static [&'static str],
) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, _, cx| {
            let diagram_theme = DiagramTheme::from_app(cx);
            let background = diagram_theme.to_lib_theme().background.to_ascii_lowercase();
            let svg = render_svg(fence, &diagram_theme).expect("mermaid SVG 渲染失败");
            let svg_lower = svg.to_ascii_lowercase();
            assert!(
                svg_lower.contains(&background),
                "SVG 应包含当前主题画布底色 {background}"
            );
            let texts = svg_text_contents(&svg);
            assert!(
                !texts.iter().any(|text| text.contains("<br")),
                "SVG 不应残留未折行的 <br 标签"
            );
            let joined = texts.join("\n");
            for label in expected_edges {
                let expected = normalize_label(label);
                assert!(
                    texts.iter().any(|text| text == &expected) || joined.contains(&expected),
                    "SVG 缺少边标签 {label:?}"
                );
                let quoted = format!("\"{expected}\"");
                assert!(
                    !texts.iter().any(|text| text.contains(&quoted)),
                    "SVG 边标签 {label:?} 不应残留外层引号"
                );
            }
        }),
    }
}

fn open_schedule_manage_doc_dialog() -> Step {
    Step::Act {
        describe: "打开 studio-schedule-manage 规格文档 Markdown 预览弹窗",
        action: Box::new(|_, window, cx| {
            let files = vec![DocFile {
                name: SharedString::from("spec.md"),
                path: PathBuf::from(".forge/specs/studio-schedule-manage/spec.md"),
                markdown: SharedString::from(SCHEDULE_MANAGE_SPEC_DOC),
                kind: SharedString::from("Markdown"),
                updated: SharedString::from("2026-12-29 11:00"),
                size: SharedString::from("8.4 KB"),
                related: vec![SharedString::from("studio-schedule-manage")],
            }];
            let state = DocSequenceState::new(
                files,
                |_, _, _| {},
                forge_ui::studio_read::decode_image_file,
                cx,
            );
            window.open_dialog(cx, move |_, window, cx| {
                doc_sequence_dialog(&state, window, cx)
            });
        }),
    }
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
            let diagram = first_diagram(window).expect("调度流程图未渲染").bounds();
            // Scrollable 把 `diagram-scroll` id 重写为组合 id，树里查不到滚动容器；
            // 溢出改用直接父容器 `markdown-body` 宽对照，可滚动性由横滚取证兜底。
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

            // 只验证「显示与 display_bounds 计算一致」，不重复验算式本身。
            let bounds = display_bounds(
                &svg,
                inherent,
                window.viewport_size().height.as_f32(),
                DEFAULT_FONT_SIZE_PX,
            );
            let expected_w = bounds.max_w.min(bounds.min_w.max(container_w));
            assert!(
                (display_w - expected_w).abs() <= BOUNDS_TOLERANCE_PX,
                "[{tier}] 显示宽 {display_w} 偏离契约 clamp(容器宽 {container_w}, min_w {}, max_w {}) = {expected_w}",
                bounds.min_w,
                bounds.max_w
            );
            // run-tasks 图固有 2508px、最小字号 13px → 下限等效宽 ≈2122px > 900，字号下限胜过宽度上限。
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
            let move_pointer = |window: &mut Window, cx: &mut App, position: Point<Pixels>| {
                window.dispatch_event(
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
                window.dispatch_event(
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
            // 窄档下图在视口外，命中点取正文滚动容器可见区内一点，先纵滚把图带入视口。
            let body_hit = |window: &Window| {
                let body = window.find(ElementId::from("markdown-body")).bounds();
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

fn to_tasks_scenario() -> Scenario {
    let expect_to_tasks_mermaid_state = |studio: &Studio, _: &Window, cx: &App| {
        let state = skills_state(studio, cx);
        assert_eq!(state.view, SkillView::MarkdownPreview);
        assert_eq!(state.selected.as_deref(), Some("to-tasks"));
    };
    let mut steps = vec![
        Step::Resize {
            size: DIAGRAM_WALKTHROUGH_SIZE,
        },
        select_skill("to-tasks"),
        click(
            "技能视图分段切换 → Markdown 预览",
            segment("skills-view-seg", 1),
        ),
        Step::ExpectState(Box::new(expect_to_tasks_mermaid_state)),
        settle_diagram_rendered_for_theme("to-tasks 亮主题 mermaid 渲染收敛", false),
        settle_diagram_stable("to-tasks 亮主题布局收敛"),
        scroll_first_diagram_top_into_view("滚动使 to-tasks 流程图主体入视口", 0.),
        Step::Snapshot("to-tasks-light"),
    ];
    steps.extend(switch_to_dark_theme());
    steps.extend([
        settle_diagram_rendered_for_theme("to-tasks 暗主题 mermaid 渲染收敛", true),
        settle_diagram_stable("to-tasks 暗主题布局收敛"),
        Step::Snapshot("to-tasks-dark"),
    ]);
    steps.extend(restore_light_theme());
    scenario("diagrams-skills-to-tasks", steps)
}

fn schedule_manage_scenario() -> Scenario {
    let schedule_manage_fence: &'static str =
        Box::leak(mermaid_fence_body_raw(SCHEDULE_MANAGE_SPEC_DOC).into_boxed_str());
    let mut steps = vec![
        open_schedule_manage_doc_dialog(),
        settle_when("文档弹窗入场就绪", |_, window, _| {
            window.try_find(ElementId::from("doc-body")).is_some()
        }),
        settle_diagram_rendered_for_theme("studio-schedule-manage 亮主题 mermaid 渲染收敛", false),
        settle_diagram_stable("studio-schedule-manage 亮主题布局收敛"),
        expect_svg_edge_labels_and_canvas_mask(
            "亮主题边标签引号剥离与画布底色遮线断言",
            schedule_manage_fence,
            SCHEDULE_QUOTED_EDGES,
        ),
        Step::Snapshot("studio-schedule-manage-light"),
    ];
    steps.extend(switch_to_dark_theme());
    steps.extend([
        settle_diagram_rendered_for_theme("studio-schedule-manage 暗主题 mermaid 渲染收敛", true),
        settle_diagram_stable("studio-schedule-manage 暗主题布局收敛"),
        expect_svg_edge_labels_and_canvas_mask(
            "暗主题边标签引号剥离与画布底色遮线断言",
            schedule_manage_fence,
            SCHEDULE_QUOTED_EDGES,
        ),
        Step::Snapshot("studio-schedule-manage-dark"),
    ]);
    steps.extend(restore_light_theme());
    scenario_at(DIAGRAM_WALKTHROUGH_SIZE, "diagrams-schedule-manage", steps)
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
    let run_tasks_fence: &'static str =
        Box::leak(mermaid_fence_body(skill_catalog_source("run-tasks")).into_boxed_str());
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
        to_tasks_scenario(),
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
                Step::Resize { size: tier(1600.) },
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
    all.push(schedule_manage_scenario());
    all
}
