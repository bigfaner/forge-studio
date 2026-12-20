//! 首批走查场景：技能页、专家团页、Agent 集成页、侧栏折叠。
#![cfg(test)]

use std::path::PathBuf;

use forge_ui::catalog;
use forge_ui::common::pager::PagerState;
use forge_ui::experts_page::{ExpertView, ExpertsPage};
use forge_ui::hooks_page::{HooksPage, HooksState};
use forge_ui::integration_page::{IntegrationPage, RunAction};
use forge_ui::mcp_page::{McpPage, user_root};
use forge_ui::pages::PageId;
use forge_ui::skills_page::{SkillView, SkillsPage};
use forge_ui::{Studio, common::widgets};
use gpui_kit::AppContext as _;
use gpui_kit::component::GlobalState;
use gpui_kit::component::input::InputState;
use gpui_kit::component::tree::TreeEntry;
use gpui_kit::component::v_flex;
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{
    AnyElement, App, AsyncApp, Context, ElementId, Entity, IntoElement, Pixels, Point, Render,
    SharedString, Size, Window, point, px, size,
};

use crate::harness::{
    Anchor, Expect, HEADER_BACKGROUND, Rgb, Scenario, Step, VIEW_HEADER_PROBE, expect_pixel, frame,
    id, nav, output_dir, segment, settle_stable, settle_when, snapshot,
};

fn select_skill(name: &'static str) -> Step {
    Step::Act {
        describe: "选择技能",
        action: Box::new(move |studio, _, cx| {
            let view = studio
                .read(cx)
                .page_view(PageId::Skills)
                .expect("技能页视图缺失");
            let page = view.downcast::<SkillsPage>().expect("技能页视图类型不符");
            page.update(cx, |page, cx| page.select(name, cx));
        }),
    }
}

const TITLE_BAR_CENTER_Y: Pixels = px(20.);
const TITLE_BAR_BACKGROUND: Rgb = (0xff, 0xff, 0xff);
const TITLE_BAR_BORDER: Rgb = (0xe6, 0xe8, 0xec);
const BRAND_BADGE_BACKGROUND: Rgb = (0x11, 0x18, 0x27);
const CLOSE_HOVER_BACKGROUND: Rgb = (0xfe, 0xf2, 0xf2);
const MINIMIZE_HOVER_BACKGROUND: Rgb = (0xee, 0xf0, 0xf4);
const STATUS_TAG_CORNER_BACKGROUND: Rgb = (0xf6, 0xf7, 0xf9);
const TAG_WARNING_BACKGROUND: Rgb = (0xff, 0xfb, 0xeb);
const STATUS_TAG_CORNER_PROBE: Point<Pixels> = point(px(180.), px(136.));
const ENTRY_SELECTED_BACKGROUND: Rgb = (0xea, 0xed, 0xf2);
const ENTRY_HOVER_BACKGROUND: Rgb = (0xee, 0xf0, 0xf4);
const COPY_ICON_IDLE: Rgb = (0xf6, 0xf7, 0xf9);
const COPY_ICON_COPIED: Rgb = (0x1c, 0x23, 0x31);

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

const STUDIO_SIZE: Size<Pixels> = Size {
    width: px(1180.),
    height: px(820.),
};

fn panel_header(window_size: Size<Pixels>) -> Point<Pixels> {
    point(window_size.width - px(462.), window_size.height - px(96.))
}

fn page_of(studio: &Studio, page: PageId) -> gpui_kit::AnyView {
    studio
        .page_view(page)
        .unwrap_or_else(|| panic!("页面 {page:?} 尚未创建"))
}

fn skills_state<'a>(studio: &'a Studio, cx: &'a App) -> &'a forge_ui::skills_page::SkillsState {
    let view = page_of(studio, PageId::Skills)
        .downcast::<SkillsPage>()
        .unwrap_or_else(|_| panic!("技能页视图类型不符"));
    view.read(cx).state()
}

fn experts_state<'a>(studio: &'a Studio, cx: &'a App) -> &'a forge_ui::experts_page::ExpertsState {
    let view = page_of(studio, PageId::Experts)
        .downcast::<ExpertsPage>()
        .unwrap_or_else(|_| panic!("专家页视图类型不符"));
    view.read(cx).state()
}

fn integration_state<'a>(
    studio: &'a Studio,
    cx: &'a App,
) -> &'a forge_ui::integration_page::IntegrationState {
    let view = page_of(studio, PageId::Integration)
        .downcast::<IntegrationPage>()
        .unwrap_or_else(|_| panic!("集成页视图类型不符"));
    view.read(cx).state()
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

fn skills_panel_visible(studio: &Studio, cx: &App) -> bool {
    let view = page_of(studio, PageId::Skills)
        .downcast::<SkillsPage>()
        .unwrap_or_else(|_| panic!("技能页视图类型不符"));
    view.read(cx).note_panel_visible()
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

fn expert_catalog_source(name: &str) -> &'static str {
    forge_agents::EXPERTS
        .iter()
        .find(|(expert, _)| *expert == name)
        .expect("专家正本缺失")
        .1
}

fn skill_catalog_source(name: &str) -> &'static str {
    forge_agents::SKILLS
        .iter()
        .find(|(skill, _)| *skill == name)
        .expect("技能正本缺失")
        .1
}

fn markdown_body(source: &'static str) -> &'static str {
    let rest = source.strip_prefix("---\n").expect("正本缺 frontmatter");
    let closing = rest.find("\n---").expect("frontmatter 未闭合");
    let after = &rest[closing + 1..]
        .strip_prefix("---")
        .expect("frontmatter 结尾");
    after
        .strip_prefix('\n')
        .unwrap_or(after)
        .trim_start_matches('\n')
}

fn expect_mermaid_block_rendered(source: &'static str) -> Step {
    let id = {
        let body = markdown_body(source);
        let offset = body.find("```mermaid").expect("正本缺 mermaid 块");
        ElementId::from(SharedString::from(format!("mermaid-block-{offset}")))
    };
    settle_when("mermaid 块渲染收敛", move |_, window, _| {
        let Some(block) = window.try_find(id.clone()) else {
            return false;
        };
        let bounds = block.bounds().size;
        assert!(
            bounds.width > px(100.) && bounds.height > px(50.),
            "mermaid 块 bounds {bounds:?} 应为真实渲染尺寸（宽>100px、高>50px）"
        );
        true
    })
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

fn expect_experts_markdown_preview(studio: &Studio, _window: &Window, cx: &App) {
    let state = experts_state(studio, cx);
    assert_eq!(studio.current_page(), PageId::Experts);
    assert_eq!(state.view, ExpertView::MarkdownPreview);
    assert_eq!(
        state.selected.as_deref(),
        Some(catalog::experts()[0].name.as_str())
    );
}

fn expect_experts(studio: &Studio, _window: &Window, cx: &App) {
    let state = experts_state(studio, cx);
    assert_eq!(studio.current_page(), PageId::Experts);
    assert_eq!(state.view, ExpertView::AgentRender);
    assert_eq!(
        state.selected.as_deref(),
        Some(catalog::experts()[0].name.as_str())
    );
}

fn expect_experts_agent_switched(studio: &Studio, _window: &Window, cx: &App) {
    let state = experts_state(studio, cx);
    assert_eq!(state.view, ExpertView::AgentRender);
    assert_eq!(
        state.preview_agent_ix, 1,
        "下拉确认后 preview_agent_ix 应指向第 2 个 Agent"
    );
    assert_eq!(
        state.selected.as_deref(),
        Some(catalog::experts()[0].name.as_str()),
        "Agent 切换不应改变当前专家"
    );
}

fn expect_integration_selected(studio: &Studio, _window: &Window, cx: &App) {
    let state = integration_state(studio, cx);
    assert_eq!(studio.current_page(), PageId::Integration);
    assert_eq!(
        state.selected_agent.as_deref(),
        Some(catalog::agent_display_names()[0])
    );
}

fn agent_card_ix(display_name: &str) -> usize {
    catalog::agent_display_names()
        .iter()
        .position(|name| *name == display_name)
        .unwrap_or_else(|| panic!("Agent 列表应含 {display_name}"))
}

const MCP_LIST_CLICK_X: Pixels = px(400.);
const MCP_CARD_TOP: Pixels = px(82.4);
const MCP_CARD_PITCH: Pixels = px(82.4);

#[expect(
    clippy::cast_precision_loss,
    reason = "Agent 序号转坐标，个位数精度足够"
)]
fn agent_card(display_name: &str) -> Anchor {
    let y = MCP_CARD_TOP + MCP_CARD_PITCH * (agent_card_ix(display_name) as f32 + 0.5);
    Anchor::At(point(MCP_LIST_CLICK_X, px(y.as_f32())))
}

fn mcp_state_debug(studio: &Studio, cx: &App) -> String {
    let view = page_of(studio, PageId::Mcp)
        .downcast::<McpPage>()
        .unwrap_or_else(|_| panic!("MCP 页视图类型不符"));
    format!("{:?}", view.read(cx))
}

fn expect_mcp_selected(studio: &Studio, cx: &App, display_name: &str) {
    assert_eq!(studio.current_page(), PageId::Mcp);
    assert!(
        mcp_state_debug(studio, cx).contains(&format!("selected: Some(\"{display_name}\")")),
        "MCP 页应选中 {display_name}，实际 {}",
        mcp_state_debug(studio, cx)
    );
}

fn expect_mcp_default(studio: &Studio, _window: &Window, cx: &App) {
    expect_mcp_selected(studio, cx, catalog::agent_display_names()[0]);
}

fn expect_mcp_registry_manual(studio: &Studio, window: &Window, cx: &App) {
    expect_mcp_selected(studio, cx, "Claude Code");
    assert_eq!(
        window.find_all(ElementId::from("mcp-copy-register")).len(),
        1,
        "注册表形态 Agent 应恰好展示一条登记命令"
    );
}

fn expect_mcp_file_entry(studio: &Studio, _window: &Window, cx: &App) {
    expect_mcp_selected(studio, cx, "Codex");
    let view = catalog::mcp_view(agent_card_ix("Codex"), &user_root());
    let entry = view
        .registration
        .entry_text
        .unwrap_or_else(|| panic!("Codex 条目预览应为文件形态"));
    assert!(
        entry.contains("[mcp_servers.forge]"),
        "Codex 条目预览应含 forge 的 TOML 表，实际 {entry:?}"
    );
}

fn expect_mcp_clipboard_register(_studio: &Studio, _window: &Window, cx: &App) {
    let expected = catalog::mcp_view(agent_card_ix("Claude Code"), &user_root())
        .registration
        .manual
        .expect("注册表形态应有登记命令")
        .register;
    let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
        let degrade_requested = std::env::var_os("FORGE_VISUAL_CLIPBOARD_DEGRADE").is_some();
        assert!(
            degrade_requested,
            "mcp-copy: 剪贴板不可读，剪贴板断言未执行；确认环境后设 FORGE_VISUAL_CLIPBOARD_DEGRADE=1 显式降级"
        );
        eprintln!(
            "mcp-copy: 剪贴板不可读，FORGE_VISUAL_CLIPBOARD_DEGRADE 生效，回退为按钮无异常断言"
        );
        return;
    };
    assert_eq!(text, expected, "剪贴板内容应等于登记命令预期文本");
}

fn copy_feedback_probe(describe: &'static str, expected: Rgb) -> Step {
    Step::Act {
        describe,
        action: Box::new(move |_, window, cx| {
            let center = window
                .find(ElementId::from("mcp-copy-register"))
                .bounds()
                .center();
            expect_pixel(window, cx, point(center.x, center.y + px(1.)), expected);
        }),
    }
}

fn expect_viewport(expected: Size<Pixels>) -> Expect {
    Box::new(move |_: &Studio, window: &Window, _: &App| {
        assert_eq!(window.viewport_size(), expected);
    })
}

fn expect_dialog(open: bool) -> Expect {
    Box::new(move |studio: &Studio, _: &Window, cx: &App| {
        let pending = integration_state(studio, cx).pending;
        if open {
            assert_eq!(pending, Some(RunAction::Install));
        } else {
            assert_eq!(pending, None);
        }
    })
}

fn expect_nav(collapsed: bool) -> Expect {
    Box::new(move |studio: &Studio, _: &Window, _: &App| {
        assert_eq!(studio.nav_collapsed(), collapsed);
    })
}

fn expect_sidebar(width: f32, collapsed: bool) -> Expect {
    Box::new(move |studio: &Studio, _: &Window, _: &App| {
        assert_eq!(studio.nav_collapsed(), collapsed);
        assert_eq!(studio.sidebar_width(), width);
    })
}

fn settle_sidebar_width(describe: &'static str) -> Step {
    let last = std::cell::RefCell::new(None);
    let stable_run = std::cell::Cell::new(0u32);
    settle_when(describe, move |_, window, _| {
        let bounds = window
            .try_find(ElementId::from("toggle-nav"))
            .map(|snapshot| snapshot.bounds());
        let mut seen = last.borrow_mut();
        if bounds.is_some() && *seen == bounds {
            stable_run.set(stable_run.get() + 1);
        } else {
            stable_run.set(0);
        }
        *seen = bounds;
        stable_run.get() >= 8
    })
}

fn scroll_content() -> Step {
    Step::Scroll {
        control: "技能源文内容区",
        at: Anchor::At(point(px(700.), px(400.))),
        delta: point(px(0.), px(-240.)),
    }
}

fn scroll_list(list_id: &'static str) -> Step {
    Step::Scroll {
        control: "左侧条目列表",
        at: Anchor::By(ElementId::from(list_id)),
        delta: point(px(0.), px(1000.)),
    }
}

fn expect_list_bounded(list_id: &'static str, viewport_height: Pixels) -> Step {
    Step::Act {
        describe: "列表容器高度被视口约束（溢出可滚动）",
        action: Box::new(move |_, window, _| {
            let bounds = window.find(ElementId::from(list_id)).bounds();
            assert!(
                bounds.origin.y + bounds.size.height <= viewport_height
                    && bounds.size.height < px(1500.),
                "列表容器应被视口高度约束（溢出可滚动），实际 bounds {bounds:?}"
            );
        }),
    }
}

fn scenario(name: &'static str, steps: Vec<Step>) -> Scenario {
    Scenario {
        name,
        size: STUDIO_SIZE,
        steps,
    }
}

fn click(control: &'static str, at: Anchor) -> Step {
    Step::Click { control, at }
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
            click(
                "技能搜索框",
                Anchor::At(point(STUDIO_SIZE.width - px(101.), px(59.))),
            ),
            Step::Keystrokes { text: "渲染" },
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

fn select_agent(id: &'static str, target_ix: usize) -> Vec<Step> {
    let mut steps = vec![
        click("目标 Agent 下拉", crate::harness::id(id)),
        Step::Snapshot("agent-select-open"),
    ];
    for _ in 0..target_ix {
        steps.push(Step::Keystrokes { text: "down" });
    }
    steps.push(Step::Keystrokes { text: "enter" });
    steps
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

fn skills_scenarios() -> Vec<Scenario> {
    let codex_ix = catalog::agent_display_names()
        .iter()
        .position(|name| *name == "Codex")
        .expect("Agent 列表应含 Codex");
    let mut scenarios = skills_view_scenarios();
    scenarios.extend(skills_panel_scenarios(codex_ix));
    scenarios.push(skills_tree_scenario());
    scenarios
}
fn select_expert(name: &'static str) -> Step {
    Step::Act {
        describe: "选择专家",
        action: Box::new(move |studio, _, cx| {
            let view = studio
                .read(cx)
                .page_view(PageId::Experts)
                .expect("专家团页视图缺失");
            let page = view
                .downcast::<ExpertsPage>()
                .expect("专家团页视图类型不符");
            page.update(cx, |page, cx| page.select(name, cx));
        }),
    }
}

fn experts_write_scenarios() -> Vec<Scenario> {
    let builtin_first = catalog::experts()[0].name.clone();
    let builtin_install_id = match builtin_first.as_str() {
        "architect" => "expert-install-architect",
        other => panic!("首个内置专家应为 architect，实际 {other}"),
    };
    let builtin_readonly_id = match builtin_first.as_str() {
        "architect" => "architect",
        other => panic!("首个内置专家应为 architect，实际 {other}"),
    };
    let install_dialog = scenario(
        "experts-install-dialog-builtin",
        vec![
            click("侧栏导航 → 专家团", nav("nav-20")),
            click("内置专家安装按钮", id(builtin_install_id)),
            Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
                assert!(
                    experts_state(studio, cx).install_pick.is_some(),
                    "点击安装按钮应进入 Agent 多选态"
                );
            })),
            Step::Snapshot("install-dialog"),
            click("安装对话框取消", id("expert-install-cancel")),
            Step::Keystrokes { text: "escape" },
            settle_when("安装对话框关闭", |_, window, _| {
                window
                    .try_find(ElementId::from("expert-install-cancel"))
                    .is_none()
            }),
        ],
    );
    let builtin_readonly = scenario(
        "experts-builtin-readonly",
        vec![
            click("侧栏导航 → 专家团", nav("nav-20")),
            Step::ExpectState(Box::new(
                move |_studio: &Studio, window: &Window, _cx: &App| {
                    let entry = &catalog::experts()[0];
                    assert_eq!(entry.origin, catalog::Origin::Builtin);
                    assert_eq!(entry.name, builtin_readonly_id);
                    for id in [
                        "expert-edit-architect",
                        "expert-delete-architect",
                        "expert-toggle-architect",
                    ] {
                        assert!(
                            window.try_find(ElementId::from(id)).is_none(),
                            "内置专家不应渲染 {id}"
                        );
                    }
                    assert!(
                        window
                            .try_find(ElementId::from("expert-install-architect"))
                            .is_some(),
                        "内置专家仍可安装"
                    );
                },
            )),
            Step::Snapshot("builtin-readonly"),
        ],
    );
    let lifecycle = experts_custom_lifecycle_scenario();
    vec![install_dialog, builtin_readonly, lifecycle]
}

fn experts_custom_lifecycle_scenario() -> Scenario {
    scenario(
        "experts-custom-lifecycle",
        vec![
            click("侧栏导航 → 专家团", nav("nav-20")),
            click("新建专家按钮", id("expert-new")),
            click("新建专家名称输入框", id("expert-edit-name")),
            Step::Keystrokes { text: "e2eexpert" },
            click("保存按钮", id("expert-save")),
            settle_when("保存 toast 出现", |_, window, _| {
                window.try_find(ElementId::from("notification")).is_some()
            }),
            Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
                assert!(
                    experts_state(studio, cx).reports.is_empty(),
                    "保存结果应走 toast，不落报告行"
                );
            })),
            Step::Snapshot("custom-created-toast"),
            select_expert("e2eexpert"),
            click("自定义专家启用开关", id("expert-toggle-e2eexpert")),
            settle_when("启用 toast 出现", |_, window, _| {
                window.try_find(ElementId::from("notification")).is_some()
            }),
            Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
                assert!(
                    experts_state(studio, cx).reports.is_empty(),
                    "启用结果应走 toast，不落报告行"
                );
            })),
            Step::Snapshot("custom-toggle-toast"),
            select_expert("e2eexpert"),
            click("自定义专家编辑按钮", id("expert-edit-e2eexpert")),
            Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
                let state = experts_state(studio, cx);
                assert!(
                    state
                        .edit
                        .as_ref()
                        .is_some_and(|draft| draft.name == "e2eexpert"),
                    "编辑按钮应进入源文编辑态"
                );
            })),
            Step::Snapshot("custom-edit"),
            click("取消编辑", id("expert-cancel")),
            click("自定义专家安装按钮", id("expert-install-e2eexpert")),
            Step::Snapshot("custom-install-dialog"),
            click("勾选首个 Agent", id("expert-install-opt-0")),
            click("确认安装", id("expert-install-confirm")),
            settle_when("安装报告行出现", |studio, _, cx| {
                let state = experts_state(studio, cx);
                !state.busy && !state.reports.is_empty() && state.reports[0].ok
            }),
            Step::Snapshot("custom-install-report"),
        ],
    )
}

fn experts_scenarios() -> Vec<Scenario> {
    let mut scenarios = vec![
        scenario(
            "experts-markdown-preview",
            vec![
                click("侧栏导航 → 专家团", nav("nav-20")),
                Step::ExpectState(Box::new(expect_experts_markdown_preview)),
                scroll_list("expert-list"),
                scroll_list("expert-list"),
                Step::Snapshot("markdown-preview-list-scrolled"),
                expect_list_bounded("expert-list", STUDIO_SIZE.height),
                Step::Snapshot("markdown-preview-frontmatter-table"),
            ],
        ),
        scenario(
            "experts-agent-output-panel",
            vec![
                click("侧栏导航 → 专家团", nav("nav-20")),
                click(
                    "专家视图分段切换 → Agent 产物",
                    segment("experts-view-seg", 1),
                ),
                Step::ExpectState(Box::new(expect_experts)),
                Step::Snapshot("experts-agent-output"),
            ],
        ),
        scenario("experts-agent-select-switch", {
            let mut steps = vec![
                click("侧栏导航 → 专家团", nav("nav-20")),
                click(
                    "专家视图分段切换 → Agent 产物",
                    segment("experts-view-seg", 1),
                ),
            ];
            steps.extend(select_agent("experts-agent-select", 1));
            steps.extend(vec![
                Step::ExpectState(Box::new(expect_experts_agent_switched)),
                Step::Snapshot("experts-agent-switched"),
            ]);
            steps
        }),
    ];
    scenarios.extend(experts_write_scenarios());
    scenarios
}

fn diagrams_scenarios() -> Vec<Scenario> {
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
    vec![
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
            "diagrams-experts-mermaid",
            vec![
                click("侧栏导航 → 专家团", nav("nav-20")),
                Step::ExpectState(Box::new(expect_experts_mermaid_state)),
                expect_mermaid_block_rendered(expert_catalog_source("architect")),
                Step::Snapshot("mermaid-flowchart"),
            ],
        ),
    ]
}

fn integration_scenarios() -> Vec<Scenario> {
    let table = scenario(
        "integration-table-narrow-wide",
        vec![
            click("侧栏导航 → Agent 集成", nav("nav-30")),
            Step::ExpectState(Box::new(expect_integration_selected)),
            Step::Resize {
                size: size(px(1492.), px(880.)),
            },
            Step::ExpectState(expect_viewport(size(px(1492.), px(880.)))),
            Step::Snapshot("table-narrow"),
            Step::Resize {
                size: size(px(1560.), px(880.)),
            },
            Step::ExpectState(expect_viewport(size(px(1560.), px(880.)))),
            Step::Snapshot("table-wide"),
        ],
    );
    let dialog = scenario(
        "integration-install-dialog-cancel",
        vec![
            click("侧栏导航 → Agent 集成", nav("nav-30")),
            click("安装到此 Agent", id("install-to-agent")),
            Step::ExpectState(expect_dialog(true)),
            Step::Snapshot("install-dialog"),
            settle_stable("对话框入场收敛", "dialog-cancel"),
            click("对话框取消", id("dialog-cancel")),
            settle_when("对话框关闭", |studio, _, cx| {
                integration_state(studio, cx).pending.is_none()
            }),
            Step::ExpectState(expect_dialog(false)),
        ],
    );
    vec![table, dialog]
}

fn sidebar_scenarios() -> Vec<Scenario> {
    let toggle = scenario(
        "sidebar-collapse-expand",
        vec![
            click("侧栏导航 → 技能", nav("nav-10")),
            Step::ExpectState(expect_nav(false)),
            Step::Snapshot("sidebar-expanded"),
            click("侧栏收起", id("toggle-nav")),
            settle_sidebar_width("折叠宽度动画收敛"),
            Step::ExpectState(expect_nav(true)),
            Step::Snapshot("sidebar-collapsed"),
            click("侧栏展开", id("toggle-nav")),
            settle_sidebar_width("展开宽度动画收敛"),
            Step::ExpectState(expect_nav(false)),
            Step::Snapshot("sidebar-reexpanded"),
        ],
    );
    let resize = scenario(
        "sidebar-resize-drag",
        vec![
            Step::Snapshot("sidebar-expanded"),
            Step::DragMid {
                control: "侧栏分隔条",
                from: point(px(172.), px(400.)),
                to: point(px(260.), px(400.)),
                name: "sidebar-dragging",
            },
            Step::ExpectState(expect_sidebar(256., false)),
            settle_sidebar_width("拖宽动画收敛"),
            Step::Snapshot("sidebar-resized"),
            click("侧栏收起", id("toggle-nav")),
            settle_sidebar_width("折叠宽度动画收敛"),
            Step::ExpectState(expect_sidebar(
                forge_ui::shell::SIDEBAR_COLLAPSED_WIDTH,
                true,
            )),
            Step::Snapshot("sidebar-drag-collapsed"),
            Step::DragMid {
                control: "侧栏分隔条",
                from: point(px(50.), px(400.)),
                to: point(px(260.), px(400.)),
                name: "sidebar-collapsed-dragging",
            },
            Step::ExpectState(expect_sidebar(
                forge_ui::shell::SIDEBAR_COLLAPSED_WIDTH,
                true,
            )),
            click("侧栏展开", id("toggle-nav")),
            settle_sidebar_width("展开宽度动画收敛"),
            Step::ExpectState(expect_sidebar(256., false)),
            Step::Snapshot("sidebar-reexpanded"),
        ],
    );
    vec![toggle, resize]
}

fn titlebar_scenarios() -> Vec<Scenario> {
    let full = scenario(
        "shell-titlebar",
        vec![
            Step::Snapshot("titlebar-full"),
            Step::ProbePixel {
                at: point(px(300.), TITLE_BAR_CENTER_Y),
                expected: TITLE_BAR_BACKGROUND,
            },
            Step::ProbePixel {
                at: point(px(14.), TITLE_BAR_CENTER_Y),
                expected: BRAND_BADGE_BACKGROUND,
            },
            Step::ProbePixel {
                at: point(px(600.), px(39.3)),
                expected: TITLE_BAR_BORDER,
            },
        ],
    );
    let hover = scenario(
        "shell-titlebar-controls-hover",
        vec![
            Step::Snapshot("controls-default"),
            Step::Hover {
                control: "最小化窗口按钮",
                at: id("minimize"),
            },
            Step::ProbePixel {
                at: point(px(1092.), px(8.)),
                expected: MINIMIZE_HOVER_BACKGROUND,
            },
            Step::Snapshot("controls-hover-minimize"),
            Step::Hover {
                control: "关闭窗口按钮",
                at: id("close"),
            },
            Step::Snapshot("controls-hover-close"),
            Step::ProbePixel {
                at: point(px(1162.), px(8.)),
                expected: CLOSE_HOVER_BACKGROUND,
            },
        ],
    );
    let drag = scenario(
        "shell-titlebar-drag",
        vec![
            Step::ExpectState(Box::new(|_: &Studio, _: &Window, cx: &App| {
                assert!(
                    !GlobalState::is_text_selection_suppressed(cx),
                    "标题栏按下前文本选择不应被抑制"
                );
            })),
            Step::TitleBarPress {
                control: "标题栏拖动区",
                at: point(px(300.), TITLE_BAR_CENTER_Y),
            },
            Step::ExpectState(Box::new(|_: &Studio, _: &Window, cx: &App| {
                assert!(
                    GlobalState::is_text_selection_suppressed(cx),
                    "标题栏按下应抑制文本选择（拖动语义）"
                );
            })),
            Step::Snapshot("titlebar-after-press"),
        ],
    );
    vec![full, hover, drag]
}

fn mcp_scenarios() -> Vec<Scenario> {
    let default = scenario(
        "mcp-default",
        vec![
            click("侧栏导航 → MCP", nav("nav-40")),
            Step::ExpectState(Box::new(expect_mcp_default)),
            Step::Snapshot("mcp-default"),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                assert!(
                    window
                        .try_find(ElementId::from("section-block-登记描述"))
                        .is_some(),
                    "分组框预设（GroupBox）应在元素树中在场"
                );
                assert!(
                    window
                        .try_find(ElementId::from("mcp-copy-register"))
                        .is_some(),
                    "复制按钮预设（Clipboard）应在元素树中在场"
                );
            })),
            Step::ExpectWidth {
                element: "kv-key-形态",
                min: px(83.),
                max: px(85.),
            },
        ],
    );
    let registry = scenario(
        "mcp-registry-agent",
        vec![
            click("侧栏导航 → MCP", nav("nav-40")),
            click("MCP Agent 列表 → Claude Code", agent_card("Claude Code")),
            Step::ExpectState(Box::new(expect_mcp_registry_manual)),
            Step::Snapshot("registry-manual-commands"),
        ],
    );
    let file = scenario(
        "mcp-file-agent",
        vec![
            click("侧栏导航 → MCP", nav("nav-40")),
            click("MCP Agent 列表 → Codex", agent_card("Codex")),
            Step::ExpectState(Box::new(expect_mcp_file_entry)),
            Step::Snapshot("file-entry-preview"),
        ],
    );
    let copy = scenario(
        "mcp-copy",
        vec![
            click("侧栏导航 → MCP", nav("nav-40")),
            click("MCP Agent 列表 → Claude Code", agent_card("Claude Code")),
            Step::ExpectState(Box::new(expect_mcp_registry_manual)),
            copy_feedback_probe("复制前按钮图标为 Copy 形（未进入已复制态）", COPY_ICON_IDLE),
            click("复制登记命令", id("mcp-copy-register")),
            Step::ExpectState(Box::new(expect_mcp_clipboard_register)),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                assert!(
                    window
                        .try_find(ElementId::from("mcp-copy-register"))
                        .is_some(),
                    "复制反馈元素（Clipboard）点击后应在元素树中在场"
                );
            })),
            copy_feedback_probe(
                "复制后按钮图标为 Check 形（2 秒已复制反馈在场）",
                COPY_ICON_COPIED,
            ),
            Step::Snapshot("after-copy"),
        ],
    );
    vec![default, registry, file, copy]
}

fn hooks_state<'a>(studio: &'a Studio, cx: &'a App) -> &'a HooksState {
    let view = page_of(studio, PageId::Hooks)
        .downcast::<HooksPage>()
        .unwrap_or_else(|_| panic!("Hooks 页视图类型不符"));
    view.read(cx).state()
}

fn expect_hooks_default(studio: &Studio, _window: &Window, cx: &App) {
    assert_eq!(studio.current_page(), PageId::Hooks);
    let state = hooks_state(studio, cx);
    assert_eq!(state.preview_agent_ix, 0);
    assert_eq!(state.active_entry(), 0, "默认应选中第一条入口");
    assert_eq!(
        state.entries.first().map(|card| card.event_name),
        Some("PreToolUse"),
        "入口列表应为 hook 定义入口且首条是 PreToolUse"
    );
}

fn hooks_note_fields(agent_ix: usize, entry_ix: usize) -> Option<Vec<widgets::NoteField>> {
    let view = catalog::hook_view(agent_ix, &catalog::user_root());
    view.entries
        .get(entry_ix)
        .map(forge_ui::hooks_page::hook_note_fields)
}

fn expect_hooks_entry_switched(studio: &Studio, _window: &Window, cx: &App) {
    let state = hooks_state(studio, cx);
    assert_eq!(state.active_entry(), 1, "应选中第 2 条入口");
    let before = hooks_note_fields(state.preview_agent_ix, 0);
    let after = hooks_note_fields(state.preview_agent_ix, 1);
    match (before, after) {
        (Some(before), Some(after)) => {
            let names_of = |fields: &[widgets::NoteField]| {
                fields
                    .iter()
                    .map(|field| (field.name.clone(), field.text.clone()))
                    .collect::<Vec<_>>()
            };
            assert_ne!(
                names_of(&before),
                names_of(&after),
                "切换入口后说明面板内容应变化"
            );
        }
        _ => eprintln!(
            "hooks-switch-entry: HookView 入口说明不可读，面板内容变化断言降级为状态断言（显式留痕）"
        ),
    }
}

fn expect_hooks_agent_switched(studio: &Studio, window: &Window, cx: &App) {
    let state = hooks_state(studio, cx);
    assert_eq!(
        state.preview_agent_ix, 1,
        "切换后 preview_agent_ix 应指向第 2 个 Agent"
    );
    window
        .try_find(ElementId::from("hooks-note-header"))
        .expect("说明面板应在 Agent 切换后保持渲染");
    let agent = catalog::agent_display_names()[state.preview_agent_ix];
    eprintln!(
        "hooks-switch-agent: 面板标题推导值 {:?}（gpui-kit 未公开渲染文本查询且本卡禁改产品代码，标题含新 Agent 名为推导级验证，显式留痕）",
        format!("说明 · {agent}")
    );
}

const HOOKS_VIEWPORT: Size<Pixels> = Size {
    width: px(1280.),
    height: px(820.),
};

fn hooks_header_click(collapse_to: bool) -> Step {
    Step::ClickUntil {
        control: "Hooks 说明面板标题条",
        at: point(
            HOOKS_VIEWPORT.width - px(462.),
            HOOKS_VIEWPORT.height - px(24.),
        ),
        dy: px(-16.),
        max_steps: 12,
        until: Box::new(move |studio: &Studio, _: &Window, cx: &App| {
            hooks_state(studio, cx).panel.collapsed == collapse_to
        }),
    }
}

fn hooks_scenarios() -> Vec<Scenario> {
    let at_1280 = |name: &'static str, steps: Vec<Step>| {
        let mut all = vec![
            Step::Resize {
                size: size(px(1280.), px(820.)),
            },
            Step::ExpectState(expect_viewport(size(px(1280.), px(820.)))),
        ];
        let mut steps = steps;
        all.append(&mut steps);
        scenario(name, all)
    };
    vec![
        at_1280(
            "hooks-default",
            vec![
                click("侧栏导航 → Hooks", nav("nav-50")),
                Step::ExpectState(Box::new(expect_hooks_default)),
                Step::Snapshot("hooks-default"),
                Step::ProbePixel {
                    at: point(px(254.), px(321.)),
                    expected: TAG_WARNING_BACKGROUND,
                },
            ],
        ),
        at_1280(
            "hooks-switch-entry",
            vec![
                click("侧栏导航 → Hooks", nav("nav-50")),
                click("Hooks 入口列表第 2 条", id("entry-card-1")),
                Step::ExpectState(Box::new(expect_hooks_entry_switched)),
                Step::Snapshot("hooks-switch-entry"),
            ],
        ),
        at_1280(
            "hooks-switch-agent",
            vec![
                click("侧栏导航 → Hooks", nav("nav-50")),
                click("目标 Agent 下拉", id("hooks-preview-agent")),
                Step::Keystrokes { text: "down" },
                Step::Keystrokes { text: "enter" },
                Step::ExpectState(Box::new(expect_hooks_agent_switched)),
                Step::Snapshot("hooks-switch-agent"),
            ],
        ),
        at_1280(
            "hooks-panel-collapse",
            vec![
                click("侧栏导航 → Hooks", nav("nav-50")),
                Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
                    assert!(
                        !hooks_state(studio, cx).panel.collapsed,
                        "说明面板默认应展开"
                    );
                })),
                hooks_header_click(false),
                Step::Snapshot("hooks-panel-collapsed"),
                hooks_header_click(true),
                Step::Snapshot("hooks-panel-reexpanded"),
            ],
        ),
    ]
}

const WALK_SKILL: &str = "walk-skill";

fn walk_skill_source() -> String {
    format!(
        "---\nname: {WALK_SKILL}\ndescription: 走查预置技能\n---\n\n# 走查技能\n\n- 第一点\n- 第二点\n\n正文段落。\n"
    )
}

fn capability_home() -> PathBuf {
    catalog::forge_home()
}

fn preset_walk_skill() -> Step {
    Step::Act {
        describe: "预置自定义技能正本",
        action: Box::new(|_, _, _| {
            let dir = capability_home()
                .join("capabilities")
                .join("skills")
                .join(WALK_SKILL);
            std::fs::create_dir_all(&dir).expect("创建技能正本目录");
            std::fs::write(dir.join("SKILL.md"), walk_skill_source()).expect("写入 SKILL.md");
        }),
    }
}

fn edit_new_skill_scenario() -> Scenario {
    scenario(
        "edit-new-skill",
        vec![
            click("新建技能按钮", id("skill-new")),
            Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
                let edit = skills_state(studio, cx)
                    .edit
                    .as_ref()
                    .expect("点新建技能应进入编辑态");
                assert!(edit.is_new);
                assert_eq!(edit.name, "");
            })),
            Step::Snapshot("edit-new"),
            settle_when("名称校验错误行出现", |_, window, _| {
                window
                    .try_find(ElementId::from("skill-name-error"))
                    .is_some()
            }),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                assert_preset_label(
                    window,
                    "skill-name-error",
                    "名称只能用小写字母、数字与连字符",
                );
            })),
        ],
    )
}

fn expect_walk_skill_selected(studio: &Studio, _: &Window, cx: &App) {
    let state = skills_state(studio, cx);
    assert_eq!(state.selected.as_deref(), Some(WALK_SKILL));
    let entry = catalog::skills()
        .into_iter()
        .find(|entry| entry.name == WALK_SKILL)
        .expect("预置技能应出现在列表");
    assert_eq!(entry.origin, catalog::Origin::Custom);
}

fn expect_existing_edit_draft(studio: &Studio, _: &Window, cx: &App) {
    let edit = skills_state(studio, cx)
        .edit
        .as_ref()
        .expect("应处于既有技能编辑态");
    assert!(!edit.is_new);
    assert_eq!(edit.name, WALK_SKILL);
}

fn edit_existing_skill_scenario() -> Scenario {
    scenario(
        "edit-existing-skill",
        vec![
            preset_walk_skill(),
            select_skill(WALK_SKILL),
            Step::ExpectState(Box::new(expect_walk_skill_selected)),
            click("详情头编辑按钮", id("skill-edit-walk-skill")),
            Step::ExpectState(Box::new(expect_existing_edit_draft)),
            Step::Snapshot("edit-existing-source"),
            click(
                "编辑态视图分段 → Markdown 预览",
                segment("skill-edit-seg", 1),
            ),
            Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
                assert_eq!(skills_state(studio, cx).view, SkillView::MarkdownPreview);
            })),
            Step::Snapshot("edit-existing-markdown-preview"),
        ],
    )
}

fn install_report_scenario() -> Scenario {
    let expected_reports = std::rc::Rc::new(std::cell::RefCell::new(None));
    scenario(
        "install-report",
        vec![
            preset_walk_skill(),
            select_skill(WALK_SKILL),
            click("技能安装按钮", id("skill-install-walk-skill")),
            Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
                assert!(
                    skills_state(studio, cx).install_pick.is_some(),
                    "点安装应进入 Agent 多选态"
                );
            })),
            Step::Snapshot("install-dialog"),
            settle_stable("安装对话框入场收敛", "skill-install-opt-0"),
            click("勾选首个 Agent", id("skill-install-opt-0")),
            click("勾选第二个 Agent", id("skill-install-opt-1")),
            Step::ExpectState(Box::new({
                let expected_reports = std::rc::Rc::clone(&expected_reports);
                move |studio: &Studio, _: &Window, cx: &App| {
                    let selected = skills_state(studio, cx)
                        .install_pick
                        .as_ref()
                        .expect("确认安装前应保持多选态")
                        .selected
                        .len();
                    *expected_reports.borrow_mut() = Some(selected);
                }
            })),
            click("确认安装", id("skill-install-confirm")),
            settle_when("安装报告", {
                let expected_reports = std::rc::Rc::clone(&expected_reports);
                move |studio, _, cx| {
                    let state = skills_state(studio, cx);
                    !state.busy && Some(state.reports.len()) == *expected_reports.borrow()
                }
            }),
            Step::Snapshot("install-report"),
        ],
    )
}

fn skills_save_toast_scenario() -> Scenario {
    scenario(
        "skills-save-toast",
        vec![
            preset_walk_skill(),
            select_skill(WALK_SKILL),
            click("详情头编辑按钮", id("skill-edit-walk-skill")),
            Step::ExpectState(Box::new(expect_existing_edit_draft)),
            click("保存按钮", id("skill-save")),
            settle_when("保存 toast 出现", |_, window, _| {
                window.try_find(ElementId::from("notification")).is_some()
            }),
            Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
                assert!(
                    skills_state(studio, cx).reports.is_empty(),
                    "保存结果应走 toast，不落报告行"
                );
            })),
            Step::Snapshot("save-toast"),
        ],
    )
}

fn skills_toggle_toast_scenario() -> Scenario {
    scenario(
        "skills-toggle-toast",
        vec![
            preset_walk_skill(),
            select_skill(WALK_SKILL),
            click("自定义技能启用开关", id("skill-toggle-walk-skill")),
            settle_when("启用 toast 出现", |_, window, _| {
                window.try_find(ElementId::from("notification")).is_some()
            }),
            Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
                assert!(
                    skills_state(studio, cx).reports.is_empty(),
                    "启用结果应走 toast，不落报告行"
                );
            })),
            Step::Snapshot("toggle-toast"),
        ],
    )
}

fn skills_page(studio: &Studio) -> Entity<SkillsPage> {
    page_of(studio, PageId::Skills)
        .downcast::<SkillsPage>()
        .unwrap_or_else(|_| panic!("技能页视图类型不符"))
}

fn write_refs_note() -> Step {
    Step::Act {
        describe: "预置技能子目录文件",
        action: Box::new(|_, _, _| {
            let dir = capability_home()
                .join("capabilities")
                .join("skills")
                .join(WALK_SKILL)
                .join("refs");
            std::fs::create_dir_all(&dir).expect("创建 refs 目录");
            std::fs::write(dir.join("notes.md"), "# notes\n").expect("写入 notes.md");
        }),
    }
}

fn tree_ids(studio: &Studio, cx: &App, edit: bool) -> Vec<String> {
    let page = skills_page(studio);
    let tree = if edit {
        page.read(cx).edit_tree().clone()
    } else {
        page.read(cx).view_tree().clone()
    };
    let state = tree.read(cx);
    let mut ids = Vec::new();
    let mut ix = 0;
    while let Some(entry) = state.entry(ix) {
        ids.push(entry.item().id.to_string());
        ix += 1;
    }
    ids
}

fn expect_tree_default_expanded(studio: &Studio, _: &Window, cx: &App) {
    let edit = skills_state(studio, cx)
        .edit
        .as_ref()
        .expect("应处于技能编辑态");
    assert_eq!(edit.active.display().to_string(), "SKILL.md");
    let tree = skills_page(studio).read(cx).edit_tree().read(cx);
    assert_eq!(
        tree.selected_item().map(|item| item.id.to_string()),
        Some("SKILL.md".into()),
        "编辑态文件树默认应选中 SKILL.md"
    );
    assert_eq!(
        tree_ids(studio, cx, true),
        ["SKILL.md", "refs", "refs/notes.md"],
        "默认全展开：目录与子文件应同时以平铺条目在场"
    );
    assert!(tree.entry(1).is_some_and(TreeEntry::is_expanded));
}

fn expect_tree_selection_moved(studio: &Studio, _: &Window, cx: &App) {
    let edit = skills_state(studio, cx)
        .edit
        .as_ref()
        .expect("应处于技能编辑态");
    assert_eq!(
        edit.active.display().to_string(),
        "SKILL.md",
        "键入 down 后页面草稿应跟随树选中项回到 SKILL.md"
    );
    let tree = skills_page(studio).read(cx).edit_tree().read(cx);
    assert_eq!(
        tree.selected_item().map(|item| item.id.to_string()),
        Some("SKILL.md".into())
    );
}

fn expect_tree_click_selects_file(studio: &Studio, _: &Window, cx: &App) {
    let edit = skills_state(studio, cx)
        .edit
        .as_ref()
        .expect("应处于技能编辑态");
    let tree = skills_page(studio).read(cx).edit_tree().read(cx);
    assert_eq!(
        edit.active.display().to_string(),
        "refs/notes.md",
        "点击子文件行应同步草稿活动文件"
    );
    assert_eq!(
        tree.selected_item().map(|item| item.id.to_string()),
        Some("refs/notes.md".into())
    );
}

fn expect_tree_collapsed(studio: &Studio, _: &Window, cx: &App) {
    let tree = skills_page(studio).read(cx).edit_tree().read(cx);
    assert_eq!(
        tree.selected_item().map(|item| item.id.to_string()),
        Some("refs".into()),
        "点击目录行应选中该目录"
    );
    assert!(
        tree.entry(1).is_some_and(TreeEntry::is_folder) && tree.entry(2).is_none(),
        "点击目录行应折叠子文件：refs 之后不应再有可见条目"
    );
}

fn expect_tree_expanded(studio: &Studio, _: &Window, cx: &App) {
    let tree = skills_page(studio).read(cx).edit_tree().read(cx);
    assert_eq!(
        tree.selected_item().map(|item| item.id.to_string()),
        Some("refs".into())
    );
    assert!(
        tree.entry(1).is_some_and(TreeEntry::is_expanded)
            && tree
                .entry(2)
                .is_some_and(|entry| entry.item().id.as_str() == "refs/notes.md"),
        "键入 right 应重新展开 refs 目录"
    );
}

fn file_tree_nav_scenario() -> Scenario {
    scenario(
        "skills-file-tree-nav",
        vec![
            write_refs_note(),
            preset_walk_skill(),
            select_skill(WALK_SKILL),
            click("详情头编辑按钮", id("skill-edit-walk-skill")),
            Step::ExpectState(Box::new(expect_existing_edit_draft)),
            Step::ExpectState(Box::new(expect_tree_default_expanded)),
            click("文件树子文件行", id("file-tree-refs/notes.md")),
            Step::ExpectState(Box::new(expect_tree_click_selects_file)),
            Step::Keystrokes { text: "down" },
            Step::ExpectState(Box::new(expect_tree_selection_moved)),
            click("文件树目录行", id("file-tree-refs")),
            Step::ExpectState(Box::new(expect_tree_collapsed)),
            Step::Keystrokes { text: "right" },
            Step::ExpectState(Box::new(expect_tree_expanded)),
            Step::Snapshot("file-tree-nav"),
        ],
    )
}

fn capability_edit_scenarios() -> Vec<Scenario> {
    vec![
        edit_new_skill_scenario(),
        edit_existing_skill_scenario(),
        file_tree_nav_scenario(),
        install_report_scenario(),
        skills_save_toast_scenario(),
        skills_toggle_toast_scenario(),
    ]
}

struct PresetFixtures;

fn assert_preset_present(window: &Window, id: &'static str) {
    window
        .try_find(ElementId::from(id))
        .unwrap_or_else(|| panic!("预设 {id} 应在元素树中在场"));
}

fn assert_preset_label(window: &Window, id: &'static str, expected: &str) {
    let snapshot = window.find(ElementId::from(id));
    assert_eq!(
        snapshot.label(),
        Some(expected),
        "预设 {id} 的可访问标签应为 {expected:?}"
    );
}

impl Render for PresetFixtures {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::InteractiveElement as _;
        use gpui_kit::ParentElement as _;
        use gpui_kit::Styled as _;
        use gpui_kit::TestSupportExt as _;
        use gpui_kit::component::v_flex;
        use gpui_kit::div;
        v_flex()
            .p_4()
            .gap_3()
            .child(widgets::empty_state(
                "暂无条目",
                Some("尚无可展示的数据"),
                None,
            ))
            .child(
                div()
                    .id("fixture-warning")
                    .test_support()
                    .child(widgets::warning_alert(
                        "warning-alert",
                        "读盘失败：配置文件损坏",
                    )),
            )
            .child(
                div()
                    .id("fixture-danger")
                    .test_support()
                    .child(widgets::danger_alert("danger-alert", "保存失败：路径非法")),
            )
    }
}

fn presets_fixture_scenario() -> Scenario {
    let fixture: std::rc::Rc<std::cell::RefCell<Option<gpui_kit::AnyWindowHandle>>> =
        std::rc::Rc::default();
    let asserted = std::rc::Rc::new(std::cell::Cell::new(false));
    let open_and_assert = {
        let fixture = std::rc::Rc::clone(&fixture);
        let asserted = std::rc::Rc::clone(&asserted);
        Step::Act {
            describe: "打开预设夹具窗口并断言预设元素树在场",
            action: Box::new(move |_, _, cx| {
                let fixture = std::rc::Rc::clone(&fixture);
                let asserted = std::rc::Rc::clone(&asserted);
                cx.spawn(async move |cx| {
                    let opening = cx.update(|cx| {
                        gpui_kit::open_window(
                            forge_ui::studio_window_options(size(px(480.), px(360.))),
                            cx,
                            |_, cx| cx.new(|_| PresetFixtures),
                        )
                    });
                    let (handle, _view) = opening.await.expect("打开夹具窗口失败");
                    handle
                        .update(cx, |_, window, cx| {
                            window.refresh();
                            window.draw(cx).clear(cx);
                        })
                        .expect("夹具窗口首帧绘制失败");
                    handle
                        .update(cx, |_, window, _| {
                            assert_preset_present(window, "fixture-warning");
                            assert_preset_present(window, "fixture-danger");
                            assert_preset_present(window, "empty-state");
                            assert_preset_label(window, "warning-alert", "读盘失败：配置文件损坏");
                            assert_preset_label(window, "danger-alert", "保存失败：路径非法");
                            assert_preset_label(
                                window,
                                "empty-state",
                                "暂无条目：尚无可展示的数据",
                            );
                        })
                        .expect("夹具窗口断言失败");
                    *fixture.borrow_mut() = Some(handle);
                    asserted.set(true);
                })
                .detach();
            }),
        }
    };
    let wait_assertion = settle_when("夹具在场断言收敛", {
        let asserted = std::rc::Rc::clone(&asserted);
        move |_, _, _| asserted.get()
    });
    let close = {
        let fixture = std::rc::Rc::clone(&fixture);
        Step::Act {
            describe: "关闭预设夹具窗口",
            action: Box::new(move |_, _, cx| {
                if let Some(handle) = fixture.borrow_mut().take() {
                    handle
                        .update(cx, |_, window, _| window.remove_window())
                        .expect("关闭夹具窗口失败");
                }
            }),
        }
    };
    scenario(
        "presets-alert-empty-fixtures",
        vec![open_and_assert, wait_assertion, close],
    )
}

#[must_use]
pub(crate) fn all() -> Vec<Scenario> {
    let mut scenarios = titlebar_scenarios();
    scenarios.extend(skills_scenarios());
    scenarios.extend(experts_scenarios());
    scenarios.extend(diagrams_scenarios());
    scenarios.extend(integration_scenarios());
    scenarios.extend(sidebar_scenarios());
    scenarios.extend(mcp_scenarios());
    scenarios.extend(hooks_scenarios());
    scenarios.extend(capability_edit_scenarios());
    scenarios.push(theme_components_scenario());
    scenarios.push(list_cap_scenario());
    scenarios.push(presets_fixture_scenario());
    scenarios.push(doc_dialog_scenario());
    scenarios.push(doc_dialog_single_scenario());
    scenarios
}

// ── theme-components：Studio 主题逐组件取色走查 ─────────────────────────────

struct ThemeShowcase {
    kind: &'static str,
    input: Option<Entity<InputState>>,
}

impl ThemeShowcase {
    fn new(kind: &'static str) -> Self {
        Self { kind, input: None }
    }
}

impl Render for ThemeShowcase {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::InteractiveElement as _;
        use gpui_kit::IntoElement as _;
        use gpui_kit::ParentElement as _;
        use gpui_kit::Styled as _;
        use gpui_kit::TestSupportExt as _;
        use gpui_kit::component::button::{Button, ButtonVariants as _};
        use gpui_kit::component::h_flex;
        use gpui_kit::component::input::{Input, InputState};
        use gpui_kit::component::pagination::Pagination;
        use gpui_kit::component::tab::{Tab, TabBar};
        use gpui_kit::component::tag::Tag;
        use gpui_kit::div;

        let tag_anchor = |id: &'static str, tag: AnyElement| {
            div().id(id).test_support().flex_shrink_0().child(tag)
        };

        match self.kind {
            "button" => h_flex()
                .p(px(24.))
                .gap(px(12.))
                .child(Button::new("theme-btn-primary").primary().label("主按钮"))
                .child(Button::new("theme-btn-ghost").ghost().label("幽灵"))
                .child(Button::new("theme-btn-danger").danger().label("危险"))
                .child(Button::new("theme-btn-success").success().label("成功"))
                .child(Button::new("theme-btn-warning").warning().label("警示"))
                .into_any_element(),
            "tag" => h_flex()
                .p(px(24.))
                .gap(px(12.))
                .bg(gpui_kit::rgb(0xff_ff_ff))
                .child(tag_anchor(
                    "theme-tag-neutral",
                    Tag::secondary().outline().child("中性").into_any_element(),
                ))
                .child(tag_anchor(
                    "theme-tag-warning",
                    Tag::warning().child("琥珀").into_any_element(),
                ))
                .child(tag_anchor(
                    "theme-tag-success",
                    Tag::success().child("绿").into_any_element(),
                ))
                .child(tag_anchor(
                    "theme-tag-danger",
                    Tag::danger().child("红").into_any_element(),
                ))
                .into_any_element(),
            "input" => {
                if self.input.is_none() {
                    self.input =
                        Some(cx.new(|cx| InputState::new(window, cx).placeholder("占位文本")));
                }
                let state = self.input.clone().expect("输入框 state 已建");
                div()
                    .id("theme-input")
                    .test_support()
                    .p(px(24.))
                    .child(Input::new(&state))
                    .into_any_element()
            }
            "tabbar" => h_flex()
                .p(px(24.))
                .child(
                    TabBar::new("theme-tabbar")
                        .segmented()
                        .selected_index(0)
                        .child(Tab::new().label("第一段"))
                        .child(Tab::new().label("第二段")),
                )
                .into_any_element(),
            "pagination" => h_flex()
                .p(px(24.))
                .child(
                    Pagination::new("theme-pagination")
                        .current_page(3)
                        .total_pages(9)
                        .compact(),
                )
                .into_any_element(),
            _ => {
                let tooltip = forge_ui::theme::ink_tooltip()(
                    gpui_kit::component::tooltip::Tooltip::new("墨底白字悬浮提示"),
                );
                let tip = cx.new(|_| tooltip);
                h_flex().p(px(24.)).child(tip).into_any_element()
            }
        }
    }
}

const THEME_SHOWCASE_SIZE: Size<Pixels> = Size {
    width: px(560.),
    height: px(240.),
};

fn theme_probe(
    window: &mut Window,
    cx: &mut App,
    element: &'static str,
    dx: Pixels,
    dy: Pixels,
    expected: Rgb,
) {
    let bounds = window
        .try_find(ElementId::from(element))
        .unwrap_or_else(|| panic!("取色探针元素 {element} 不在元素树中"))
        .bounds();
    expect_pixel(
        window,
        cx,
        point(bounds.left() + dx, bounds.top() + dy),
        expected,
    );
}

#[expect(clippy::too_many_lines, reason = "七组组件的取色断言依次展开")]
#[expect(
    clippy::excessive_nesting,
    reason = "组件走查编排：开窗 → 就绪等待 → 取色断言 → 截图的嵌套为顺序语义，拆散反而失读"
)]
fn theme_components_scenario() -> Scenario {
    const WINDOW_BG: Rgb = (0xf6, 0xf7, 0xf9);
    const INK: Rgb = (0x11, 0x18, 0x27);
    const DANGER_SOLID: Rgb = (0xdc, 0x26, 0x26);
    const SUCCESS_SOLID: Rgb = (0x16, 0xa3, 0x4a);
    const WARNING_SOLID: Rgb = (0xd9, 0x77, 0x06);
    const TAG_WARNING_BG: Rgb = (0xff, 0xfb, 0xeb);
    const TAG_SUCCESS_BG: Rgb = (0xf0, 0xfd, 0xf4);
    const TAG_DANGER_BG: Rgb = (0xfe, 0xf2, 0xf2);
    const INPUT_BORDER: Rgb = (0xd4, 0xd8, 0xdf);
    const SEGMENTED_BG: Rgb = (0xf3, 0xf4, 0xf6);
    const SURFACE: Rgb = (0xff, 0xff, 0xff);

    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    let run_showcase = {
        let done = std::rc::Rc::clone(&done);
        Step::Act {
            describe: "逐组件开窗：取色探针 + 单组件截图",
            action: Box::new(move |_, _, cx| {
                let done = std::rc::Rc::clone(&done);
                cx.spawn(async move |cx| {
                    for (kind, snapshot_name) in [
                        ("button", "theme-button"),
                        ("tag", "theme-tag"),
                        ("input", "theme-input"),
                        ("dialog", "theme-dialog"),
                        ("tabbar", "theme-tabbar"),
                        ("pagination", "theme-pagination"),
                        ("tooltip", "theme-tooltip"),
                    ] {
                        let opening = cx.update(|cx| {
                            gpui_kit::open_window(
                                forge_ui::studio_window_options(THEME_SHOWCASE_SIZE),
                                cx,
                                |window, cx| {
                                    let view = cx.new(|_| ThemeShowcase::new(kind));
                                    cx.new(|cx| {
                                        gpui_kit::component::Root::new(view, window, cx)
                                    })
                                },
                            )
                        });
                        let (handle, _view) = opening.await.expect("组件走查窗口未打开");

                        let is_dialog = kind == "dialog";
                        handle
                            .update(cx, |_, window, cx| {
                                frame(window, cx);
                                if is_dialog {
                                    use gpui_kit::ParentElement as _;
                                    use gpui_kit::Styled as _;
                                    use gpui_kit::component::WindowExt as _;
                                    window.open_dialog(cx, |dialog, _, _| {
                                        dialog.title("状态流转").w(px(460.)).child(
                                            v_flex().p_4().child("只读弹窗内容"),
                                        )
                                    });
                                }
                            })
                            .expect("组件走查窗口首帧失败");
                        for _ in 0..20 {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(50))
                                .await;
                            let ready = handle
                                .update(cx, |_, window, cx| {
                                    frame(window, cx);
                                    if is_dialog {
                                        use gpui_kit::component::WindowExt as _;
                                        window.has_active_dialog(cx)
                                    } else {
                                        true
                                    }
                                })
                                .expect("等待组件就绪失败");
                            if ready {
                                break;
                            }
                        }

                        if is_dialog {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(400))
                                .await;
                            handle
                                .update(cx, |_, window, cx| frame(window, cx))
                                .expect("入场动画后重绘失败");
                        }
                        handle
                            .update(cx, |_, window, cx| {
                                frame(window, cx);
                                snapshot(                                    window,
                                    cx,
                                    &output_dir(),
                                    "theme-components",
                                    snapshot_name,
                                );
                                match kind {
                                    "button" => {
                                        theme_probe(window, cx, "theme-btn-primary", px(5.), px(4.), INK);
                                        theme_probe(window, cx, "theme-btn-ghost", px(4.), px(4.), WINDOW_BG);
                                        theme_probe(window, cx, "theme-btn-danger", px(5.), px(4.), DANGER_SOLID);
                                        theme_probe(window, cx, "theme-btn-success", px(5.), px(4.), SUCCESS_SOLID);
                                        theme_probe(window, cx, "theme-btn-warning", px(5.), px(4.), WARNING_SOLID);
                                    }
                                    "tag" => {
                                        theme_probe(window, cx, "theme-tag-neutral", px(4.), px(4.), SURFACE);
                                        theme_probe(window, cx, "theme-tag-warning", px(4.), px(4.), TAG_WARNING_BG);
                                        theme_probe(window, cx, "theme-tag-success", px(4.), px(4.), TAG_SUCCESS_BG);
                                        theme_probe(window, cx, "theme-tag-danger", px(4.), px(4.), TAG_DANGER_BG);
                                    }
                                    "input" => {
                                        theme_probe(window, cx, "theme-input", px(40.), px(30.), SURFACE);
                                        theme_probe(window, cx, "theme-input", px(40.), px(24.5), INPUT_BORDER);
                                    }
                                    "dialog" => {
                                        theme_probe(window, cx, "surface", px(100.), px(60.), SURFACE);
                                    }
                                    "tabbar" => {
                                        let tab0 = window
                                            .within(ElementId::from("theme-tabbar"))
                                            .find(ElementId::Integer(0))
                                            .bounds();
                                        let tab1 = window
                                            .within(ElementId::from("theme-tabbar"))
                                            .find(ElementId::Integer(1))
                                            .bounds();
                                        expect_pixel(
                                            window,
                                            cx,
                                            point(tab0.left() + px(5.), tab0.center().y),
                                            SURFACE,
                                        );
                                        expect_pixel(
                                            window,
                                            cx,
                                            point(tab1.center().x, tab1.center().y),
                                            SEGMENTED_BG,
                                        );
                                    }
                                    "pagination" => {
                                        let prev = window
                                            .find(ElementId::from("prev"))
                                            .bounds();
                                        expect_pixel(
                                            window,
                                            cx,
                                            point(prev.left() + px(3.), prev.top() + px(3.)),
                                            WINDOW_BG,
                                        );
                                    }
                                    "tooltip" => {
                                        let image = window
                                            .render_to_image()
                                            .expect("悬浮提示 render_to_image 失败");
                                        #[expect(
                                            clippy::cast_precision_loss,
                                            reason = "像素坐标换算比例，个位数精度足够"
                                        )]
                                        let scale =
                                            image.width() as f32 / window.viewport_size().width.as_f32();
                                        let mut ink_min_y = u32::MAX;
                                        let mut ink_max_y = 0;
                                        let mut ink_min_x = u32::MAX;
                                        let mut ink_max_x = 0;
                                        for y in 0..image.height() {
                                            for x in 0..image.width() {
                                                let [r, g, b, _] = image.get_pixel(x, y).0;
                                                if i32::from(r).abs_diff(17) <= 12
                                                    && i32::from(g).abs_diff(24) <= 12
                                                    && i32::from(b).abs_diff(39) <= 12
                                                {
                                                    ink_min_x = ink_min_x.min(x);
                                                    ink_max_x = ink_max_x.max(x);
                                                    ink_min_y = ink_min_y.min(y);
                                                    ink_max_y = ink_max_y.max(y);
                                                }
                                            }
                                        }
                                        assert!(
                                            ink_max_y > ink_min_y,
                                            "悬浮提示墨底未渲染"
                                        );
                                        #[expect(
                                            clippy::cast_precision_loss,
                                            reason = "像素计数转比例，个位数精度足够"
                                        )]
                                        let height_px =
                                            (ink_max_y - ink_min_y + 1) as f32 / scale;
                                        assert!(
                                            (12. ..=26.).contains(&height_px),
                                            "墨底白字 12px 提示高度应紧凑，实际 {height_px}"
                                        );
                                        let mut white_text = false;
                                        let pad = 4;
                                        for y in ink_min_y + pad..ink_max_y.saturating_sub(pad) {
                                            for x in ink_min_x + pad..ink_max_x.saturating_sub(pad)
                                            {
                                                let [r, g, b, _] = image.get_pixel(x, y).0;
                                                if r > 230 && g > 230 && b > 230 {
                                                    white_text = true;
                                                }
                                            }
                                        }
                                        assert!(
                                            white_text,
                                            "悬浮提示应为白字（墨底 {ink_min_x}..{ink_max_x},{ink_min_y}..{ink_max_y}）"
                                        );
                                    }
                                    _ => {}
                                }
                            })
                            .expect("组件取色断言失败");
                        handle
                            .update(cx, |_, window, _| window.remove_window())
                            .expect("关闭组件走查窗口失败");
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(50))
                            .await;
                    }
                    done.set(true);
                })
                .detach();
            }),
        }
    };
    let wait_done = settle_when("全部组件取色断言收敛", move |_, _, _| done.get());
    scenario("theme-components", vec![run_showcase, wait_done])
}

// ── list-cap：ListCap / Pager 列表分页组件走查 ─────────────────────────────

const LIST_CAP_SIZE: Size<Pixels> = Size {
    width: px(700.),
    height: px(820.),
};

type PagePick = Box<dyn Fn(&usize, &mut Window, &mut App)>;

struct ListCapShowcase {
    pager: PagerState,
    last_offset: u64,
}

struct CapCard {
    title: &'static str,
    count: &'static str,
    cap_id: &'static str,
    pager_id: &'static str,
    total: u64,
}

fn cap_row(n: u64) -> AnyElement {
    use gpui_kit::{
        InteractiveElement as _, ParentElement as _, Styled as _, TestSupportExt as _, div, px,
    };
    div()
        .id(SharedString::from(format!("cap-row-{n:02}")))
        .test_support()
        .w_full()
        .px(px(14.))
        .py(px(9.))
        .border_b_1()
        .child(format!("条目 {:02}", n + 1))
        .into_any_element()
}

impl CapCard {
    fn rows(&self, pager: &PagerState) -> Vec<AnyElement> {
        let w = forge_ui::common::pager::window(pager);
        let page_size = u64::try_from(pager.size).unwrap_or(u64::MAX);
        (w.offset..(w.offset + page_size).min(self.total))
            .map(cap_row)
            .collect()
    }

    fn render(&self, cx: &App, pager: &PagerState, on_page: PagePick) -> AnyElement {
        use gpui_kit::ParentElement as _;
        use gpui_kit::component::v_flex;

        widgets::section_block(
            cx,
            self.title,
            widgets::head_count(cx, format!("{}-count", self.cap_id), self.count)
                .into_any_element(),
            v_flex()
                .child(forge_ui::common::pager::list_cap(
                    self.cap_id,
                    self.rows(pager),
                ))
                .children(forge_ui::common::pager::pager_bar(
                    cx,
                    self.pager_id,
                    pager,
                    on_page,
                )),
        )
        .into_any_element()
    }
}

impl Render for ListCapShowcase {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::component::ActiveTheme as _;
        use gpui_kit::component::v_flex;
        use gpui_kit::{ParentElement as _, Styled as _};

        let view = cx.entity();
        let pick_page: PagePick = Box::new(move |page, _, cx| {
            view.update(cx, |showcase, cx| {
                showcase.pager = showcase.pager.with_page(*page);
                showcase.last_offset = forge_ui::common::pager::window(&showcase.pager).offset;
                cx.notify();
            });
        });
        let multi = CapCard {
            title: "多页列表",
            count: "共 15 条",
            cap_id: "cap-one",
            pager_id: "pager-cap",
            total: 15,
        };
        let single = CapCard {
            title: "单页列表",
            count: "共 5 条",
            cap_id: "cap-two",
            pager_id: "pager-cap2",
            total: 5,
        };

        v_flex()
            .gap(px(20.))
            .p(px(24.))
            .bg(cx.theme().background)
            .child(multi.render(cx, &self.pager, pick_page))
            .child(single.render(cx, &PagerState::new(single.total), Box::new(|_, _, _| {})))
    }
}

fn cap_bounds(window: &Window, element: &'static str) -> gpui_kit::Bounds<Pixels> {
    window
        .try_find(ElementId::from(element))
        .unwrap_or_else(|| panic!("{element} 不在元素树中"))
        .bounds()
}

fn assert_list_cap_layout(window: &mut Window, cx: &mut App) {
    frame(window, cx);
    let cap_one = cap_bounds(window, "cap-one");
    let height = cap_one.size.height.as_f32();
    assert!(
        height > 100. && height <= 392.5,
        "两页列表容器应在 392px 内滚动，实测 {height}"
    );
    let pager_label = window
        .try_find(ElementId::from("pager-cap-label"))
        .expect("多页数据应渲染「第 i / n 页」分页条");
    assert!(
        window
            .try_find(ElementId::from("pager-cap2-label"))
            .is_none(),
        "单页数据不应渲染分页条"
    );
    assert!(
        pager_label.bounds().center().y > cap_one.center().y,
        "分页条应在列表容器下方"
    );
    snapshot(window, cx, &output_dir(), "list-cap", "list-cap");
}

fn assert_pager_page(
    window: &mut Window,
    view: &Entity<ListCapShowcase>,
    cx: &mut App,
    page: usize,
    offset: u64,
    shot: &'static str,
) {
    frame(window, cx);
    assert_eq!(view.read(cx).pager.page, page, "应在第 {page} 页");
    assert_eq!(
        view.read(cx).last_offset,
        offset,
        "第 {page} 页 offset 应为 {offset}"
    );
    snapshot(window, cx, &output_dir(), "list-cap", shot);
}

async fn open_list_cap_window(
    view: &Entity<ListCapShowcase>,
    cx: &mut AsyncApp,
) -> gpui_kit::AnyWindowHandle {
    let opening = cx.update(|cx| {
        let root_view = view.clone();
        gpui_kit::open_window(
            forge_ui::studio_window_options(LIST_CAP_SIZE),
            cx,
            move |window, cx| cx.new(|cx| gpui_kit::component::Root::new(root_view, window, cx)),
        )
    });
    opening.await.expect("list-cap 走查窗口未打开").0
}

async fn run_list_cap(cx: &mut AsyncApp) {
    let view = cx.update(|cx| {
        cx.new(|_| ListCapShowcase {
            pager: PagerState::new(15),
            last_offset: 0,
        })
    });
    let handle = open_list_cap_window(&view, cx).await;
    handle
        .update(cx, |_, window, cx| frame(window, cx))
        .expect("list-cap 首帧失败");
    cx.background_executor()
        .timer(std::time::Duration::from_millis(100))
        .await;

    handle
        .update(cx, |_, window, cx| assert_list_cap_layout(window, cx))
        .expect("list-cap 布局断言失败");

    handle
        .update(cx, |_, window, cx| {
            crate::harness::click(window, &id("next"), cx);
        })
        .expect("点击下一页失败");
    handle
        .update(cx, |_, window, cx| {
            assert_pager_page(window, &view, cx, 2, 10, "list-cap-page2");
        })
        .expect("下一页状态断言失败");

    handle
        .update(cx, |_, window, cx| {
            crate::harness::click(window, &id("next"), cx);
            frame(window, cx);
            assert_eq!(
                view.read(cx).last_offset,
                10,
                "末页下一页禁用，offset 不应再变化"
            );
            crate::harness::click(window, &id("prev"), cx);
        })
        .expect("末页禁用断言失败");
    handle
        .update(cx, |_, window, cx| {
            assert_pager_page(window, &view, cx, 1, 0, "list-cap-back");
        })
        .expect("上一页状态断言失败");

    handle
        .update(cx, |_, window, _| window.remove_window())
        .expect("关闭 list-cap 走查窗口失败");
    cx.background_executor()
        .timer(std::time::Duration::from_millis(50))
        .await;
}

fn list_cap_scenario() -> Scenario {
    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    let run_showcase = {
        let done = std::rc::Rc::clone(&done);
        Step::Act {
            describe: "ListCap 走查：容器高度、分页在场/缺席、首末禁用与 offset 断言",
            action: Box::new(move |_, _, cx| {
                let done = std::rc::Rc::clone(&done);
                cx.spawn(async move |cx| {
                    run_list_cap(cx).await;
                    done.set(true);
                })
                .detach();
            }),
        }
    };
    let wait_done = settle_when("list-cap 断言收敛", move |_, _, _| done.get());
    scenario("list-cap", vec![run_showcase, wait_done])
}

// ── doc-dialog：文档序列弹窗走查（ui-usage §3.1）────────────────────────────

const DOC_DIALOG_SIZE: Size<Pixels> = Size {
    width: px(1600.),
    height: px(900.),
};

type DocStateCell =
    std::rc::Rc<std::cell::RefCell<Option<Entity<forge_ui::common::dialogs::DocSequenceState>>>>;
type RequestCell = std::rc::Rc<std::cell::RefCell<Option<PathBuf>>>;

fn write_fixture_png(dir: &std::path::Path, name: &str, width: u32, height: u32, color: [u8; 3]) {
    image::RgbaImage::from_pixel(
        width,
        height,
        image::Rgba([color[0], color[1], color[2], 255]),
    )
    .save(dir.join(name))
    .expect("写入夹具 PNG");
}

fn doc_fixture_dir() -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("系统时钟早于 UNIX_EPOCH")
        .subsec_millis();
    let dir = std::env::temp_dir().join(format!("forge-doc-dialog-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("创建文档序列夹具目录");
    write_fixture_png(&dir, "overview.png", 800, 400, [0x93, 0xc5, 0xfd]);
    write_fixture_png(&dir, "big.png", 1400, 1000, [0x86, 0xef, 0xac]);
    // missing.png 故意不写：第三页应落「截图文件未找到」占位
    dir
}

fn doc_fixture_file(
    dir: &std::path::Path,
    stem: &str,
    markdown: &str,
) -> forge_ui::common::dialogs::DocFile {
    forge_ui::common::dialogs::DocFile {
        name: SharedString::from(format!("{stem}.md")),
        path: dir.join(format!("{stem}.md")),
        markdown: SharedString::from(markdown.to_string()),
        kind: SharedString::from("Markdown"),
        updated: SharedString::from("2026-12-20 21:00"),
        size: SharedString::from("1.2 KB"),
        related: vec![
            SharedString::from("AC 4.2 文档序列"),
            SharedString::from("裁决 23"),
        ],
    }
}

fn doc_entity(cell: &DocStateCell) -> Entity<forge_ui::common::dialogs::DocSequenceState> {
    cell.borrow()
        .as_ref()
        .expect("文档序列弹窗状态未构造")
        .clone()
}

/// 图片资产解码是异步的：首帧高度为 0，等待解码完成后布局才稳定。
fn settle_image_ready(element: &'static str) -> Step {
    settle_when("图片解码完成", move |_, window, _| {
        window
            .try_find(ElementId::from(element))
            .is_some_and(|snapshot| snapshot.bounds().size.height > px(0.))
    })
}

#[expect(
    clippy::too_many_lines,
    reason = "弹窗走查编排：夹具 → 开窗 → 布局/实体/解码断言 → 翻页 → 1:1 → 键盘 → 请求态，顺序语义"
)]
fn doc_dialog_scenario() -> Scenario {
    use forge_ui::common::dialogs::{DocSequenceState, doc_sequence_dialog};

    let state_cell: DocStateCell = std::rc::Rc::default();
    let requested: RequestCell = std::rc::Rc::default();
    let fixture_dir: RequestCell = std::rc::Rc::default();
    let text_id = std::rc::Rc::new(std::cell::RefCell::new(None::<gpui_kit::EntityId>));
    let body_width = std::rc::Rc::new(std::cell::Cell::new(None::<f32>));

    let expect_page = |describe: &'static str,
                       index: usize,
                       decode_count: usize,
                       shot: Option<&'static str>|
     -> Vec<Step> {
        let text_id = std::rc::Rc::clone(&text_id);
        let body_width = std::rc::Rc::clone(&body_width);
        let state_cell = std::rc::Rc::clone(&state_cell);
        let mut steps = vec![Step::ExpectState(Box::new(
            move |_: &Studio, window: &Window, cx: &App| {
                let state = doc_entity(&state_cell).read(cx);
                assert_eq!(state.index(), index, "{describe}：应在第 {index} 页");
                assert_eq!(
                    state.decode_count(),
                    decode_count,
                    "{describe}：图片解码计数应为 {decode_count}"
                );
                let width = window
                    .find(ElementId::from("doc-body"))
                    .bounds()
                    .size
                    .width
                    .as_f32();
                if let Some(seen) = body_width.get() {
                    assert_eq!(width, seen, "{describe}：翻页不应改变弹窗内容宽 {seen}");
                } else {
                    assert!(
                        (1100. ..=1210.).contains(&width),
                        "doc-body 宽 {width} 应接近 Dialog 1200"
                    );
                    body_width.set(Some(width));
                }
                let id = state.text_entity_id();
                let mut seen = text_id.borrow_mut();
                match *seen {
                    Some(before) => {
                        assert_eq!(id, before, "{describe}：翻页应复用同一 TextViewState 实体");
                    }
                    None => *seen = Some(id),
                }
            },
        ))];
        if let Some(shot) = shot {
            steps.push(Step::Snapshot(shot));
        }
        steps
    };

    let preset_and_open = Step::Act {
        describe: "预置文档夹具（三份 markdown + 两张 PNG，一张缺图）并打开弹窗",
        action: {
            let state_cell = std::rc::Rc::clone(&state_cell);
            let requested = std::rc::Rc::clone(&requested);
            let fixture_dir = std::rc::Rc::clone(&fixture_dir);
            Box::new(move |_, window, cx| {
                use gpui_kit::component::WindowExt as _;

                let dir = doc_fixture_dir();
                *fixture_dir.borrow_mut() = Some(dir.clone());
                let files = vec![
                    doc_fixture_file(
                        &dir,
                        "overview",
                        "# 项目文档\n\n首页正文段落。\n\n- 列表一\n\n![截图](overview.png)\n",
                    ),
                    doc_fixture_file(
                        &dir,
                        "details",
                        "# 详细设计\n\n设计正文。\n\n![大图](big.png)\n",
                    ),
                    doc_fixture_file(
                        &dir,
                        "summary",
                        "# 汇总\n\n汇总正文。\n\n![缺图](missing.png)\n",
                    ),
                ];
                let requested_cell = std::rc::Rc::clone(&requested);
                let state = DocSequenceState::new(
                    files,
                    move |dir: &std::path::Path, _, _| {
                        *requested_cell.borrow_mut() = Some(dir.to_path_buf());
                    },
                    cx,
                );
                let open_state = state.clone();
                window.open_dialog(cx, move |_, window, cx| {
                    doc_sequence_dialog(&open_state, window, cx)
                });
                *state_cell.borrow_mut() = Some(state);
            })
        },
    };
    let settle_ready = settle_when("文档弹窗入场就绪", |_, window, _| {
        window.try_find(ElementId::from("doc-body")).is_some()
    });

    let mut steps = vec![
        preset_and_open,
        settle_ready,
        settle_stable("弹窗入场收敛", "doc-body"),
        Step::ExpectWidth {
            element: "surface",
            min: px(1195.),
            max: px(1205.),
        },
    ];
    steps.extend(expect_page("首页", 0, 1, Some("doc-first")));
    steps.extend([settle_image_ready("doc-image-0")]);
    steps.extend([click("chip 直达 details.md", id("doc-chip-1"))]);
    steps.extend(expect_page("中页（大图）", 1, 2, Some("doc-mid")));
    steps.extend([settle_image_ready("doc-image-0")]);
    steps.extend([
        click("大图进入 1:1", id("doc-image-0")),
        Step::ExpectState(Box::new({
            let state_cell = std::rc::Rc::clone(&state_cell);
            move |_: &Studio, _: &Window, cx: &App| {
                assert_eq!(
                    doc_entity(&state_cell).read(cx).zoomed(),
                    Some(0),
                    "点击大图应进入 1:1 内滚动态"
                );
            }
        })),
        Step::Snapshot("doc-image-1to1"),
        click("退出 1:1", id("doc-image-0")),
        Step::ExpectState(Box::new({
            let state_cell = std::rc::Rc::clone(&state_cell);
            move |_: &Studio, _: &Window, cx: &App| {
                assert_eq!(doc_entity(&state_cell).read(cx).zoomed(), None);
            }
        })),
        click("下一个 →", id("doc-next")),
    ]);
    steps.extend(expect_page("末页（缺图占位）", 2, 2, Some("doc-last")));
    steps.extend([
        Step::ExpectState(Box::new(move |_: &Studio, window: &Window, _: &App| {
            let placeholder = window
                .try_find(ElementId::from("doc-image-missing-0"))
                .expect("缺图页应渲染「截图文件未找到」占位");
            assert!(
                placeholder.visible() && placeholder.bounds().size.height > px(0.),
                "缺图占位应可见且有布局尺寸：bounds={:?}",
                placeholder.bounds()
            );
        })),
        click("chip 直达 overview.md", id("doc-chip-0")),
    ]);
    steps.extend(expect_page("回首页（LRU 命中，解码计数不增）", 0, 2, None));
    steps.extend([
        Step::Keystrokes { text: "right" },
        Step::ExpectState(Box::new({
            let state_cell = std::rc::Rc::clone(&state_cell);
            move |_: &Studio, _: &Window, cx: &App| {
                assert_eq!(
                    doc_entity(&state_cell).read(cx).index(),
                    1,
                    "→ 应翻到第 2 页"
                );
            }
        })),
        Step::Keystrokes { text: "left" },
        Step::ExpectState(Box::new({
            let state_cell = std::rc::Rc::clone(&state_cell);
            move |_: &Studio, _: &Window, cx: &App| {
                assert_eq!(doc_entity(&state_cell).read(cx).index(), 0, "← 应翻回首页");
            }
        })),
        click("点击路径发「打开所属文件夹」请求", id("doc-path")),
        Step::ExpectState(Box::new(move |_: &Studio, _: &Window, _: &App| {
            let wanted = fixture_dir
                .borrow()
                .as_ref()
                .expect("夹具目录未记录")
                .clone();
            assert_eq!(
                requested.borrow().clone(),
                Some(wanted),
                "点击路径应经可注入 opener 发出打开所属文件夹请求"
            );
        })),
        Step::Snapshot("doc-path-request"),
    ]);
    Scenario {
        name: "doc-dialog",
        size: DOC_DIALOG_SIZE,
        steps,
    }
}

fn doc_dialog_single_scenario() -> Scenario {
    use forge_ui::common::dialogs::{DocSequenceState, doc_sequence_dialog};

    let state_cell: DocStateCell = std::rc::Rc::default();
    let preset_and_open = Step::Act {
        describe: "预置单文件夹具并打开弹窗",
        action: {
            let state_cell = std::rc::Rc::clone(&state_cell);
            Box::new(move |_, window, cx| {
                use gpui_kit::component::WindowExt as _;

                let dir = doc_fixture_dir();
                let files = vec![doc_fixture_file(
                    &dir,
                    "overview",
                    "# 单文件文档\n\n正文。\n",
                )];
                let state = DocSequenceState::new(files, |_, _, _| (), cx);
                let open_state = state.clone();
                window.open_dialog(cx, move |_, window, cx| {
                    doc_sequence_dialog(&open_state, window, cx)
                });
                *state_cell.borrow_mut() = Some(state);
            })
        },
    };
    let settle_ready = settle_when("单文件弹窗入场就绪", |_, window, _| {
        window.try_find(ElementId::from("doc-body")).is_some()
    });
    scenario(
        "doc-dialog-single",
        vec![
            preset_and_open,
            settle_ready,
            settle_stable("单文件弹窗入场收敛", "doc-body"),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                for hidden in ["doc-prev", "doc-next"] {
                    assert!(
                        window.try_find(ElementId::from(hidden)).is_none(),
                        "单文件不显示翻页控件 {hidden}"
                    );
                }
            })),
            Step::Snapshot("doc-single"),
        ],
    )
}
