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
    click_scope_segment,
    reload_studio,
    select_project_steps,
};


use std::path::Path;

use chrono::{DateTime, Utc};
use forge_agents::install::{InstallRequest, run as install_run};
use forge_agents::{Agent, Scope};
use forge_compose::open_forge_db;
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use forge_ui::catalog;
use forge_ui::pages::{PageId, ViewScope};
use forge_ui::skills_page::{SkillView, SkillsPage};
use forge_ui::{Studio, common::widgets};
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{
    App, ElementId, Pixels, Point, SharedString, Size, Window, point, px,
};

use crate::harness::{
    Anchor, HEADER_BACKGROUND, Rgb, Scenario, Step, VIEW_HEADER_PROBE, expect_pixel,
    id, segment, settle_when,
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

// ===== 两级并存徽标共享夹具（skills / experts / mcp / hooks 四个徽标场景共用）=====

/// 徽标夹具项目键；弹层行 id = `proj-row-{key}`。
pub(super) const BADGE_PROJ_KEY: &str = "walk-badge-scope";

/// 只装项目级的 Agent：生效视图徽标取项目级那份（已装）；未接合并的页面读
/// 用户级那一份会显示未装——两级状态不同的防假绿锚。选 Claude Code 因其
/// 技能/专家/hooks 两级落点同径（其余 Agent 项目级落点在 `.agents/` 下，
/// 目录见 catalog::builtin_entries 的扫描口径），且项目级 MCP 是 `.mcp.json`
/// 文件条目、无需 claude 在场。
pub(super) const BADGE_AGENT_PROJECT: Agent = Agent::ClaudeCode;

/// 只装用户级的 Agent：项目级视图徽标显示「用户级」。
pub(super) const BADGE_AGENT_USER: Agent = Agent::Antigravity;

struct BadgeSeedClock;

impl Clock for BadgeSeedClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

struct BadgeNoopRunner;

impl CommandRunner for BadgeNoopRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Err(RunError {
            message: "徽标夹具装配不应发起外部命令".to_owned(),
            timed_out: false,
        })
    }
}

/// 经生产写径 `install::run` 把一个 Agent 装到指定层级：一次写入技能、专家、
/// MCP 登记与 hooks 落点，四页徽标共用。
fn badge_agent_install(agent: Agent, scope: Scope) {
    let home = catalog::forge_home();
    let exe = std::env::current_exe().expect("当前测试进程可执行路径");
    let request = InstallRequest {
        scope,
        uninstall: false,
        home_root: &home,
        project_root: &home.join("project"),
        exe: &exe,
        runner: &BadgeNoopRunner,
        claude_command: None,
        now_utc: Utc::now(),
        eager_tool_names: &forge_mcp::TOOL_NAMES,
        custom_skills: &[],
        custom_experts: &[],
    };
    install_run(agent, &request, &mut |_, _| {}).expect("经生产写径安装徽标夹具 Agent");
}

/// 伪造项目行 + 主工作区行（workdir 读面据此给出项目根 = 临时根下 project/），
/// 均经生产建库入口 `open_forge_db` 直插（项目登记无测试侧 service 写径）。
fn seed_badge_project() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(
        &home,
        "badge-scope-proj",
        BADGE_PROJ_KEY,
        "徽标口径走查项目",
    );
    open_forge_db(&home, &BadgeSeedClock)
        .expect("种子开库")
        .lock()
        .expect("连接锁")
        .execute(
            "INSERT OR IGNORE INTO project_workspaces (project_id, workspace_id, ws_path, member_role, bound_at, created_at)
             VALUES (?1, ?2, ?3, 'main', '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [
                "badge-scope-proj",
                "badge-scope-proj-ws-main",
                home.join("project").to_string_lossy().as_ref(),
            ],
        )
        .expect("预置徽标夹具项目主工作区行");
}

/// 四页徽标场景共享前置（对齐 test-strategy §3.1）：夹具进首个 Act——先用户级
/// 再项目级、全部经生产写径；伪造项目只落临时根；预置后重读壳清单并真实点击
/// 切入目标页（页面按带项目根的种子装配）。
pub(super) fn badge_fixture_steps(page: PageId) -> Vec<Step> {
    let mut steps = vec![
        Step::Act {
            describe: "预置两级并存徽标夹具（先用户级后项目级，全部经生产写径）",
            action: Box::new(|_, _, _| {
                seed_badge_project();
                badge_agent_install(BADGE_AGENT_USER, Scope::User);
                badge_agent_install(BADGE_AGENT_PROJECT, Scope::Project);
            }),
        },
        reload_studio(),
        settle_when("项目清单收敛（含徽标夹具项目）", |studio, _, _| {
            studio
                .projects()
                .iter()
                .any(|row| row.key == BADGE_PROJ_KEY)
        }),
    ];
    steps.extend(select_project_steps("proj-row-walk-badge-scope", BADGE_PROJ_KEY));
    steps.extend(super::support::click_sidebar(page));
    steps
}

/// 徽标 tag 元素在场且可见：mini_badge / pill 以「tag-{文本}」注册、「用户级」
/// 徽标为「tag-user-scope」——元素 id 即徽标文本，是可靠的文本锚；tag 文本
/// 命中 GPUI 绘制缓存时不进快照文本记录（scope_bar 同坑），不做 texts 断言。
pub(super) fn badge_tag_visible(window: &Window, tag: &str) -> bool {
    window
        .find_all(ElementId::Name(SharedString::from(format!("tag-{tag}"))))
        .into_iter()
        .any(|el| el.visible())
}

pub(super) fn expect_badge_tags(window: &Window, tags: &[&str], describe: &'static str) {
    for tag in tags {
        assert!(
            badge_tag_visible(window, tag),
            "{describe}: 徽标 tag-{tag} 应在场且可见"
        );
    }
}

/// 切到项目级口径并等整页重挂收敛（以项目级视图独有的「用户级」徽标为收敛锚）。
pub(super) fn switch_to_project_scope() -> Vec<Step> {
    vec![
        click_scope_segment("口径切到项目级", 2),
        settle_when("壳口径切到项目级", |studio, _, _| {
            studio.view_scope() == ViewScope::Project
        }),
        settle_when("项目级视图重挂收敛（「用户级」徽标在场）", |_, window, _| {
            badge_tag_visible(window, "user-scope")
        }),
    ]
}

fn badge_scope_scenario() -> Scenario {
    let mut steps = badge_fixture_steps(PageId::Skills);
    steps.extend([
        settle_when(
            "技能页按生效口径挂载收敛（Claude Code 徽标在场）",
            |_, window, _| badge_tag_visible(window, "Claude Code 已装"),
        ),
        Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
            expect_badge_tags(
                window,
                &["Claude Code 已装", "Antigravity 已装"],
                "技能页生效视图",
            );
        })),
        Step::Snapshot("skills-badge-effective"),
    ]);
    steps.extend(switch_to_project_scope());
    steps.extend([
        Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
            expect_badge_tags(
                window,
                &["Claude Code 已装", "user-scope"],
                "技能页项目级视图",
            );
        })),
        Step::Snapshot("skills-badge-project"),
    ]);
    scenario("skills-badge-two-level-scope", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    let codex_ix = catalog::agent_display_names()
        .iter()
        .position(|name| *name == "Codex")
        .expect("Agent 列表应含 Codex");
    let mut scenarios = skills_view_scenarios();
    scenarios.extend(skills_panel_scenarios(codex_ix));
    scenarios.push(skills_tree_scenario());
    let mut all = scenarios_on(PageId::Skills, scenarios);
    all.push(badge_scope_scenario());
    all
}
