//! 技能页走查：列表视图、搜索、详情面板折叠拖拽与技能树。

use super::support::{
    select_skill, 
    STUDIO_SIZE, 
    skills_state, 
    skills_panel_visible, 
    skill_catalog_source, 
    expect_mermaid_block_rendered, 
    scroll_content, 
    scroll_list, 
    expect_list_bounded, 
    scenario, 
    scenarios_on,
    click, 
    select_agent,
};


use forge_ui::catalog;
use forge_ui::pages::PageId;
use forge_ui::skills_page::{SkillView, SkillsPage};
use forge_ui::{Studio, common::widgets};
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{
    App, ElementId, Pixels, Point, Size, Window, point, px,
};

use crate::harness::{
    Anchor, HEADER_BACKGROUND, Rgb, Scenario, Step, VIEW_HEADER_PROBE, expect_pixel,
    id, segment,
};
const STATUS_TAG_CORNER_BACKGROUND: Rgb = (0xf6, 0xf7, 0xf9);

const STATUS_TAG_CORNER_PROBE: Point<Pixels> = point(px(180.), px(136.));
const ENTRY_SELECTED_BACKGROUND: Rgb = (0xea, 0xed, 0xf2);
const ENTRY_HOVER_BACKGROUND: Rgb = (0xee, 0xf0, 0xf4);

fn probe_entry_row(element: &'static str, describe: &'static str, expected: Rgb) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, window, cx| {
            let bounds = window.find(ElementId::from(element)).bounds();
            expect_pixel(
                window,
                cx,
                point(bounds.left() + px(6.), bounds.top() + px(5.)),
                expected,
            );
        }),
    }
}

fn panel_header(window_size: Size<Pixels>) -> Point<Pixels> {
    point(window_size.width - px(462.), window_size.height - px(96.))
}

fn expect_skills_source(studio: &Studio, _window: &Window, cx: &App) {
    let state = skills_state(studio, cx);
    assert_eq!(state.view, SkillView::Source);
    assert_eq!(
        state.selected.as_deref(),
        Some(catalog::skills()[0].name.as_str())
    );
    assert_eq!(state.query, "");
}

fn expect_skills_agent_render_with_agent(studio: &Studio, _window: &Window, cx: &App) {
    let state = skills_state(studio, cx);
    assert_eq!(state.view, SkillView::AgentRender);
    assert!(!state.panel.collapsed);
    assert_eq!(state.panel, widgets::FloatingPanelState::docked());
    assert!(
        skills_panel_visible(studio, cx),
        "有落盘差异的目标 Agent 应显示说明面板"
    );
}

fn expect_skills_no_diff_hides_panel(studio: &Studio, _window: &Window, cx: &App) {
    let state = skills_state(studio, cx);
    assert_eq!(state.view, SkillView::AgentRender);
    assert!(
        !skills_panel_visible(studio, cx),
        "无落盘差异的目标 Agent 应隐藏整个面板（含标题条）"
    );
}

fn expect_skills_search_filtered(studio: &Studio, _window: &Window, cx: &App) {
    assert_eq!(skills_state(studio, cx).query, "渲染");
}

fn expect_skills_search_cleared(studio: &Studio, _window: &Window, cx: &App) {
    assert_eq!(skills_state(studio, cx).query, "");
}

fn expect_skills_panel_collapsed(studio: &Studio, _window: &Window, cx: &App) {
    assert!(skills_state(studio, cx).panel.collapsed);
}

fn expect_skills_panel_dragged(studio: &Studio, _window: &Window, cx: &App) {
    let state = skills_state(studio, cx);
    assert_eq!(state.view, SkillView::AgentRender);
    assert!(!state.panel.collapsed);
    assert_eq!(state.panel.dx, 116.0);
    assert_eq!(state.panel.dy, 56.0);
}

fn expect_skills_markdown_preview(studio: &Studio, _window: &Window, cx: &App) {
    let state = skills_state(studio, cx);
    assert_eq!(state.view, SkillView::MarkdownPreview);
    assert_eq!(
        state.selected.as_deref(),
        Some(catalog::skills()[0].name.as_str())
    );
}

fn select_first_skill(describe: &'static str) -> Step {
    Step::Act {
        describe,
        action: Box::new(|studio, _, cx| {
            let view = studio
                .read(cx)
                .page_view(PageId::Skills)
                .expect("技能页视图缺失");
            let page = view.downcast::<SkillsPage>().expect("技能页视图类型不符");
            page.update(cx, |page, cx| {
                page.select(catalog::skills()[0].name.as_str(), cx);
            });
        }),
    }
}

fn expect_first_skill_selected() -> Step {
    Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
        assert_eq!(
            skills_state(studio, cx).selected.as_deref(),
            Some(catalog::skills()[0].name.as_str()),
            "探针前选中态必须落在首个技能上"
        );
    }))
}

fn selected_hover_probe_steps() -> Vec<Step> {
    vec![
        Step::Scroll {
            control: "左侧条目列表",
            at: Anchor::By(ElementId::from("skill-list")),
            delta: point(px(0.), px(-2000.)),
        },
        select_first_skill("选择首个技能（搜索清空后选择态被重置）"),
        expect_first_skill_selected(),
        probe_entry_row("entry-card-0", "选中行像素探针", ENTRY_SELECTED_BACKGROUND),
        Step::Hover {
            control: "条目卡",
            at: id("entry-card-1"),
        },
        Step::Snapshot("entry-selected-hover"),
        probe_entry_row("entry-card-1", "悬停行像素探针", ENTRY_HOVER_BACKGROUND),
    ]
}

fn skills_view_scenarios() -> Vec<Scenario> {
    let default_source = scenario("skills-default-source", {
        let mut steps = vec![
            Step::Snapshot("default-source"),
            Step::ExpectState(Box::new(expect_skills_source)),
            Step::ProbePixel {
                at: VIEW_HEADER_PROBE,
                expected: HEADER_BACKGROUND,
            },
            scroll_content(),
            Step::Snapshot("default-scrolled"),
            scroll_list("skill-list"),
            scroll_list("skill-list"),
            Step::Snapshot("list-scrolled"),
            expect_list_bounded("skill-list", STUDIO_SIZE.height),
            // 搜索框点击锚 input-state 注册缝元素中心：原像素坐标点不触发聚焦；
            // tests/AGENTS.md 亦要求锚元素、不写像素坐标。
            Step::Act {
                describe: "点击技能搜索框（input-state 元素锚）",
                action: Box::new(|_, window, cx| {
                    let at = Anchor::At(
                        window
                            .find(ElementId::from("input-state"))
                            .bounds()
                            .center(),
                    );
                    crate::harness::click(window, &at, cx);
                }),
            },
            // 键入按 harness 语义逐字符派发：多字词整体不是合法 keystroke，
            // 输入框只收单字符 key_char，写成 "渲 染" 两拍。
            Step::Keystrokes { text: "渲 染" },
            Step::ExpectState(Box::new(expect_skills_search_filtered)),
            Step::Keystrokes { text: "ctrl-a" },
            Step::Keystrokes { text: "backspace" },
            Step::ExpectState(Box::new(expect_skills_search_cleared)),
            Step::Snapshot("default-search-cleared"),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                assert!(
                    window.try_find(ElementId::from("entry-card-0")).is_some(),
                    "条目卡预设（ListItem）应在元素树中在场"
                );
            })),
            Step::ProbePixel {
                at: STATUS_TAG_CORNER_PROBE,
                expected: STATUS_TAG_CORNER_BACKGROUND,
            },
        ];
        steps.extend(selected_hover_probe_steps());
        steps
    });
    let markdown_preview = scenario(
        "skills-markdown-preview",
        vec![
            click(
                "技能视图分段切换 → Markdown 预览",
                segment("skills-view-seg", 1),
            ),
            Step::ExpectState(Box::new(expect_skills_markdown_preview)),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                assert!(
                    window
                        .try_find(ElementId::from("frontmatter-table"))
                        .is_some(),
                    "frontmatter 表预设（DescriptionList）应在元素树中在场"
                );
            })),
            Step::Snapshot("markdown-preview-frontmatter-table"),
            scroll_content(),
            Step::Snapshot("markdown-preview-scrolled"),
        ],
    );
    let markdown_mermaid = scenario(
        "skills-markdown-mermaid",
        vec![
            select_skill("to-design"),
            click(
                "技能视图分段切换 → Markdown 预览",
                segment("skills-view-seg", 1),
            ),
            Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
                let state = skills_state(studio, cx);
                assert_eq!(state.view, SkillView::MarkdownPreview);
                assert_eq!(state.selected.as_deref(), Some("to-design"));
            })),
            expect_mermaid_block_rendered(skill_catalog_source("to-design")),
            Step::Snapshot("markdown-preview-mermaid-flowchart"),
        ],
    );
    vec![default_source, markdown_preview, markdown_mermaid]
}

fn skills_panel_scenarios(codex_ix: usize) -> Vec<Scenario> {
    let to_codex = |rest: Vec<Step>| {
        let mut steps = vec![click(
            "技能视图分段切换 → Agent 渲染",
            segment("skills-view-seg", 2),
        )];
        steps.extend(select_agent("skills-agent-select", codex_ix));
        steps.extend(rest);
        steps
    };
    let agent_render = scenario(
        "skills-agent-render-panel-expanded",
        to_codex(vec![
            Step::ExpectState(Box::new(expect_skills_agent_render_with_agent)),
            Step::Snapshot("agent-render-panel-expanded"),
        ]),
    );
    let panel_collapsed = scenario(
        "skills-panel-collapsed",
        to_codex(vec![
            click(
                "落盘差异说明面板标题条",
                Anchor::At(panel_header(STUDIO_SIZE)),
            ),
            Step::ExpectState(Box::new(expect_skills_panel_collapsed)),
            Step::Snapshot("panel-collapsed"),
        ]),
    );
    let panel_dragged = scenario(
        "skills-panel-dragged",
        to_codex(vec![
            Step::Drag {
                control: "落盘差异说明面板标题条",
                from: Anchor::At(panel_header(STUDIO_SIZE)),
                to: point(STUDIO_SIZE.width - px(562.), STUDIO_SIZE.height - px(136.)),
            },
            Step::ExpectState(Box::new(expect_skills_panel_dragged)),
            Step::Snapshot("panel-dragged"),
        ]),
    );
    let no_diff = scenario(
        "skills-agent-render-no-diff-hides-panel",
        vec![
            click(
                "技能视图分段切换 → Agent 渲染",
                segment("skills-view-seg", 2),
            ),
            Step::ExpectState(Box::new(expect_skills_no_diff_hides_panel)),
            Step::Snapshot("no-diff-panel-hidden"),
        ],
    );
    vec![agent_render, panel_collapsed, panel_dragged, no_diff]
}

fn skills_tree_scenario() -> Scenario {
    scenario(
        "skills-tree-resize",
        vec![
            Step::ExpectWidth {
                element: "skill-tree",
                min: px(188.),
                max: px(192.),
            },
            Step::Snapshot("tree-default"),
            Step::DragBy {
                control: "文件树列拖动条",
                at: Anchor::LeftEdge(ElementId::from("skill-content")),
                dx: px(120.),
                dy: px(0.),
            },
            Step::ExpectWidth {
                element: "skill-tree",
                min: px(305.),
                max: px(315.),
            },
            Step::Snapshot("tree-widened"),
        ],
    )
}

pub(super) fn scenarios() -> Vec<Scenario> {
    let codex_ix = catalog::agent_display_names()
        .iter()
        .position(|name| *name == "Codex")
        .expect("Agent 列表应含 Codex");
    let mut scenarios = skills_view_scenarios();
    scenarios.extend(skills_panel_scenarios(codex_ix));
    scenarios.push(skills_tree_scenario());
    scenarios_on(PageId::Skills, scenarios)
}
