//! 技能页走查：列表视图、搜索、详情面板折叠拖拽与技能树。

use super::support::{
    STUDIO_SIZE, click, click_scope_segment, expect_list_bounded, expect_mermaid_block_rendered,
    expect_no_report_line, expect_toast_count, expect_toasts_avoid_elements, expect_toasts_disjoint,
    hover_toast_stack,
    reload_studio, scenario, scenarios_on, scroll_content, scroll_list, select_agent, select_open,
    select_project_steps, select_skill, settle_dialog_stable, settle_toasts, settle_toasts_placed,
    skill_catalog_source, skills_panel_visible, skills_state,
};

use std::path::Path;

use chrono::{DateTime, Utc};
use forge_agents::capabilities::{self, CapabilityKind};
use forge_agents::install::{AssetEnv, InstallRequest, run as install_run};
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
    Anchor, HEADER_BACKGROUND, Rgb, Scenario, Step, VIEW_HEADER_PROBE, click as click_at,
    expect_pixel, id, segment, settle_stable, settle_when,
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


pub(super) const BADGE_PROJ_KEY: &str = "walk-badge-scope";
const BADGE_PROJ_TITLE: &str = "徽标口径走查项目"; // 弹层行排除谓词用，须与 seed_badge_project 夹具标题同源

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

/// 卸载径专用：放行 claude 替身的 MCP 登记撤销（替身恒非零退出 → 登记跳过）。
struct BadgeUninstallRunner;

impl CommandRunner for BadgeUninstallRunner {
    fn run(&self, program: &str, args: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        let is_claude = Path::new(program)
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("claude"));
        if is_claude && args.first().is_some_and(|arg| *arg == "mcp") {
            return Err(RunError {
                message: "claude 替身非零退出（登记撤销跳过）".to_owned(),
                timed_out: false,
            });
        }
        Err(RunError {
            message: "徽标夹具卸载不应发起 claude 之外的命令".to_owned(),
            timed_out: false,
        })
    }
}

/// 经生产写径 `install::run` 把一个 Agent 装到指定层级：一次写入技能、专家、
/// MCP 登记与 hooks 落点，四页徽标共用。
fn badge_agent_run(agent: Agent, scope: Scope, uninstall: bool) {
    let home = catalog::forge_home();
    let exe = std::env::current_exe().expect("当前测试进程可执行路径");
    let path_entries: Vec<std::path::PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    // claude 替身经走查入口前插的 PATH 解析：卸载径缺 claude 会以 ClaudeMissing 失败。
    let claude = forge_ui::integration_page::claude_command(&path_entries)
        .map(|path| path.to_string_lossy().into_owned());
    let runner: &dyn CommandRunner = if uninstall {
        &BadgeUninstallRunner
    } else {
        &BadgeNoopRunner
    };
    let request = InstallRequest {
        scope,
        uninstall,
        home_root: &home,
        project_root: &home.join("project"),
        exe: &exe,
        runner,
        claude_command: claude.as_deref(),
        now_utc: Utc::now(),
        eager_tool_names: &forge_mcp::TOOL_NAMES,
        custom_skills: &[],
        custom_experts: &[],
    };
    install_run(agent, &request, &mut |_, _| {}).expect("经生产写径装配徽标夹具 Agent");
}

fn badge_agent_install(agent: Agent, scope: Scope) {
    badge_agent_run(agent, scope, false);
}

/// 经生产写径卸载复位：恢复后续场景需要的「未装」前提（不加测试开关）。
pub(super) fn badge_agent_uninstall(agent: Agent, scope: Scope) {
    badge_agent_run(agent, scope, true);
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
        settle_when(
            "项目清单收敛（含徽标夹具项目）",
            |studio, _, _| {
                studio
                    .projects()
                    .iter()
                    .any(|row| row.key == BADGE_PROJ_KEY)
            },
        ),
    ];
    steps.extend(select_project_steps(
        "proj-row-walk-badge-scope",
        BADGE_PROJ_KEY,
    ));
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
    let last_bar = std::cell::RefCell::new(None::<[f32; 4]>);
    vec![
        click_scope_segment("口径切到项目级", 2),
        settle_when("壳口径切到项目级", |studio, _, _| {
            studio.view_scope() == ViewScope::Project
        }),
        // 重挂 + 落点扫描在全量负载下超单段 settle 上限：先等帧收敛（元素缺席须容忍）再等徽标。
        settle_when("项目级视图重挂帧收敛（口径条稳定）", move |_, window, _| {
            let Some(el) = window.try_find(ElementId::from("scope-bar-wrap")) else {
                *last_bar.borrow_mut() = None;
                return false;
            };
            let bounds = el.bounds();
            let rect = [
                bounds.origin.x.as_f32(),
                bounds.origin.y.as_f32(),
                bounds.size.width.as_f32(),
                bounds.size.height.as_f32(),
            ];
            let stable = *last_bar.borrow() == Some(rect);
            *last_bar.borrow_mut() = Some(rect);
            stable
        }),
        settle_when(
            "项目级视图重挂收敛（「用户级」徽标在场）",
            |_, window, _| badge_tag_visible(window, "user-scope"),
        ),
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

// ===== 安装对话框落点选择走查（ui-usage §3，test-strategy §2 Goal 4）=====

/// 落点换选项目键：随徽标夹具 reload 进壳清单的第二个项目，作弹层行备选。
const TARGET_PROJ_B_KEY: &str = "walk-target-proj-b";

struct ClearClock;

impl Clock for ClearClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// 清空项目行制造「无项目」前置（清单空态只能删除、无法预置）。
fn clear_project_rows() {
    let home = catalog::forge_home();
    open_forge_db(&home, &ClearClock)
        .expect("清空项目行开库")
        .lock()
        .expect("连接锁")
        .execute("DELETE FROM project_projects", [])
        .expect("清空项目行");
}

/// 第二个项目行（含主工作区行）：随徽标夹具的 reload_projects 进壳清单。
fn seed_target_project_b() {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(
        &home,
        "target-proj-b",
        TARGET_PROJ_B_KEY,
        "落点换选项目乙",
    );
    open_forge_db(&home, &BadgeSeedClock)
        .expect("种子开库")
        .lock()
        .expect("连接锁")
        .execute(
            "INSERT OR IGNORE INTO project_workspaces (project_id, workspace_id, ws_path, member_role, bound_at, created_at)
             VALUES (?1, ?2, ?3, 'main', '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [
                "target-proj-b",
                "target-proj-b-ws-main",
                home.join("project-b").to_string_lossy().as_ref(),
            ],
        )
        .expect("预置换选项目主工作区行");
    // workdir 根落盘：落点路径文本断言要求真实临时目录。
    std::fs::create_dir_all(home.join("project-b")).expect("创建项目乙 workdir 根目录");
}

/// 安装对话框场景共享前置：换选项目行 + 徽标夹具（选中徽标夹具项目）。
fn install_fixture_steps() -> Vec<Step> {
    let mut steps = vec![Step::Act {
        describe: "预置落点换选项目乙夹具",
        action: Box::new(|_, _, _| seed_target_project_b()),
    }];
    steps.extend(badge_fixture_steps(PageId::Skills));
    steps
}

fn leak_button_id(prefix: &str, name: &str) -> &'static str {
    Box::leak(format!("{prefix}{name}").into_boxed_str())
}

fn expect_pick_target(
    describe: &'static str,
    scope: Scope,
    project_key: Option<&'static str>,
) -> Step {
    Step::ExpectState(Box::new(move |studio: &Studio, _: &Window, cx: &App| {
        let pick = skills_state(studio, cx)
            .install_pick
            .clone()
            .unwrap_or_else(|| panic!("{describe}: 安装对话框应已打开"));
        assert_eq!(pick.target.scope, scope, "{describe}: 落点应为 {scope:?}");
        assert_eq!(
            pick.target.project_key.as_deref(),
            project_key,
            "{describe}: 对话框项目应为 {project_key:?}"
        );
    }))
}

/// 只断言落点层级（无项目时 project_key 是壳的陈旧值，不构成「有项目」口径）。
fn expect_pick_scope(describe: &'static str, scope: Scope) -> Step {
    Step::ExpectState(Box::new(move |studio: &Studio, _: &Window, cx: &App| {
        let pick = skills_state(studio, cx)
            .install_pick
            .clone()
            .unwrap_or_else(|| panic!("{describe}: 安装对话框应已打开"));
        assert_eq!(pick.target.scope, scope, "{describe}: 落点应为 {scope:?}");
    }))
}

fn expect_project_select_present(describe: &'static str, present: bool) -> Step {
    Step::ExpectState(Box::new(move |_, window: &Window, _: &App| {
        assert_eq!(
            window
                .try_find(ElementId::from("skill-project-select"))
                .is_some_and(|el| el.visible()),
            present,
            "{describe}"
        );
    }))
}

/// 标题/路径行文本通道缺失的兜底观测：路径行逐行在场（行数 = 勾选 Agent 数）。
/// 弹层文本不进 texts() 录制面、标题无 a11y label——三通道实测见结算 notes。
fn expect_target_rows(describe: &'static str) -> Step {
    Step::ExpectState(Box::new(
        move |studio: &Studio, window: &Window, cx: &App| {
            let pick = skills_state(studio, cx)
                .install_pick
                .clone()
                .unwrap_or_else(|| panic!("{describe}: 安装对话框应已打开"));
            let expected = pick.selected.len();
            let mut count = 0;
            for index in 0..catalog::agent_display_names().len() {
                let row_id = ElementId::Name(SharedString::from(format!(
                    "skill-install-targets-row-{index}"
                )));
                if window.try_find(row_id).is_some_and(|el| el.visible()) {
                    count += 1;
                }
            }
            assert_eq!(
                count, expected,
                "{describe}: 落点路径行数应等于勾选 Agent 数（{expected}）"
            );
        },
    ))
}

/// 从详情头「安装到 Agent」按钮真实点击打开对话框；文本断言需紧随其后直读。
fn open_install_dialog(button_id: &'static str) -> Vec<Step> {
    vec![
        click("详情头「安装到 Agent」按钮", id(button_id)),
        settle_when("安装对话框打开", |studio, _, cx| {
            skills_state(studio, cx).install_pick.is_some()
        }),
    ]
}

fn close_install_dialog() -> Vec<Step> {
    vec![
        click("安装对话框取消", id("skill-install-cancel")),
        settle_when("安装对话框关闭", |_, window, _| {
            window
                .try_find(ElementId::from("skill-install-cancel"))
                .is_none()
        }),
    ]
}

/// 弹层行按谓词锚定点击（integration-toast-jump 同型解法）：Select 弹层行窗口
/// 封顶、目标行越出过绘视口、harness 滚轮不能路由进 overlay（真实用户可滚），
/// 产品不迁就断言——锚定下拉里第一个非当前项目且带工作区根的可见渲染行。
fn select_pick_other_project(
    describe: &'static str,
) -> (Vec<Step>, std::rc::Rc<std::cell::RefCell<Option<String>>>) {
    let picked = std::rc::Rc::new(std::cell::RefCell::new(None::<String>));
    let captured = std::rc::Rc::clone(&picked);
    let steps = vec![Step::Act {
        describe: "在弹层渲染行中锚定第一个非当前项目（带根路径）的行并点击",
        action: Box::new(move |_, window, cx| {
            let rendered_rows = |window: &Window| {
                gpui_kit::base::test_support::snapshots(window)
                    .into_iter()
                    .filter(|snapshot| {
                        snapshot.visible()
                            && snapshot
                                .role()
                                .is_some_and(|role| format!("{role:?}") == "ListItem")
                    })
                    .map(|snapshot| {
                        (
                            snapshot.label().unwrap_or_default().to_owned(),
                            snapshot.bounds(),
                        )
                    })
                    .collect::<Vec<_>>()
            };
            // 排除当前项目行与无工作区根的行：空根选不出「落点含项目根」的判据。
            let excluded = |label: &str| {
                label.contains(BADGE_PROJ_TITLE)
                    || label.rsplit('·').next().unwrap_or("").trim().is_empty()
            };
            for _ in 0..5 {
                let rows = rendered_rows(window);
                if let Some((label, bounds)) =
                    rows.iter().find(|(label, _)| !excluded(label))
                {
                    *captured.borrow_mut() = Some(
                        label
                            .rsplit('·')
                            .next()
                            .unwrap_or("")
                            .trim()
                            .to_string(),
                    );
                    click_at(window, &Anchor::At(bounds.center()), cx);
                    return;
                }
                let Some((_, first)) = rows.first() else {
                    break;
                };
                // 滚轮路由要求悬停先落帧（harness::scroll 内部保证），靠滚轮把目标行滚入视口。
                crate::harness::scroll(
                    window,
                    &Anchor::At(first.center()),
                    point(px(0.), px(240.)),
                    cx,
                );
            }
            panic!(
                "{describe}: 弹层渲染行无非当前项目（带根路径）可选，最终渲染行 {:?}",
                rendered_rows(window)
                    .iter()
                    .map(|(label, _)| label.as_str())
                    .collect::<Vec<_>>()
            );
        }),
    },
    settle_when(describe, |studio, _, cx| {
        skills_state(studio, cx)
            .install_pick
            .as_ref()
            .is_some_and(|pick| {
                pick.target.scope == Scope::Project
                    && pick.target.project_key.as_deref() != Some(BADGE_PROJ_KEY)
            })
    })];
    (steps, picked)
}

/// 生效视图 + 徽标取自项目级：默认落点项目级、下拉默认当前项目、换选项目跟新。
fn install_project_scope_scenario(first_install_id: &'static str) -> Scenario {
    let mut steps = install_fixture_steps();
    steps.extend([
        settle_when(
            "技能页生效视图收敛（Claude Code 徽标在场）",
            |_, window, _| badge_tag_visible(window, "Claude Code 已装"),
        ),
        select_first_skill("选择首个技能"),
        expect_first_skill_selected(),
    ]);
    steps.extend(open_install_dialog(first_install_id));
    steps.push(settle_stable("对话框入场收敛", "skill-install-cancel"));
    steps.extend([
        expect_pick_target(
            "生效视图徽标取自项目级，默认落点项目级",
            Scope::Project,
            Some(BADGE_PROJ_KEY),
        ),
        expect_project_select_present("项目级落点出现项目下拉", true),
        expect_target_rows("落点路径行按勾选 Agent 逐行在场"),
        Step::Snapshot("install-project-default"),
    ]);

    steps.push(settle_stable("项目下拉触发器入场收敛", "skill-project-select"));
    steps.extend(select_open(
        "skill-project-select",
        "项目下拉弹层在触发器下方打开",
        super::support::popup_rows_below_trigger("skill-project-select"),
    ));
    let (pick_steps, picked) = select_pick_other_project("换选到非当前项目");
    steps.extend(pick_steps);
    steps.extend([
        expect_target_rows("换选后落点路径行仍在场"),
        // 落点路径文本含所选行的项目根（动态键读壳 ProjectRow.path，并与点中行对账）。
        {
            let picked = std::rc::Rc::clone(&picked);
            Step::ExpectState(Box::new(
                move |studio: &Studio, window: &Window, cx: &App| {
                    let picked_path = picked
                        .borrow()
                        .clone()
                        .expect("应已点中非当前项目渲染行");
                    let pick = skills_state(studio, cx)
                        .install_pick
                        .clone()
                        .expect("换选后对话框应仍打开");
                    assert_ne!(
                        pick.target.project_key.as_deref(),
                        Some(BADGE_PROJ_KEY),
                        "换选后落点应非当前项目"
                    );
                    assert_eq!(
                        pick.target.scope,
                        Scope::Project,
                        "换选后落点仍项目级"
                    );
                    let row = studio
                        .projects()
                        .iter()
                        .find(|row| {
                            Some(row.key.as_str()) == pick.target.project_key.as_deref()
                        })
                        .expect("所选键应命中壳项目清单");
                    assert_eq!(
                        row.path, picked_path,
                        "点中行捕获路径应与壳项目行工作区根一致"
                    );
                    let hit = gpui_kit::base::test_support::texts(window)
                        .into_iter()
                        .filter(gpui_kit::base::test_support::TextSnapshot::visible)
                        .any(|text| text.text().contains(&row.path));
                    assert!(
                        hit,
                        "换选后落点路径文本应含所选项目根路径 {}",
                        row.path
                    );
                },
            ))
        },
        Step::Snapshot("install-project-switched"),
    ]);
    steps.extend(close_install_dialog());
    scenario("skills-install-dialog-project-scope", steps)
}

/// 项目级视图打开：默认落点项目级。
fn install_project_view_scenario(first_install_id: &'static str) -> Scenario {
    let mut steps = install_fixture_steps();
    steps.extend([settle_when(
        "技能页生效视图收敛（Claude Code 徽标在场）",
        |_, window, _| badge_tag_visible(window, "Claude Code 已装"),
    )]);
    steps.extend(switch_to_project_scope());
    steps.extend([
        select_first_skill("选择首个技能"),
        expect_first_skill_selected(),
    ]);
    steps.extend(open_install_dialog(first_install_id));
    steps.push(settle_stable("对话框入场收敛", "skill-install-cancel"));
    steps.extend([
        expect_pick_target(
            "项目级视图打开默认落点项目级",
            Scope::Project,
            Some(BADGE_PROJ_KEY),
        ),
        expect_project_select_present("项目级落点出现项目下拉", true),
        expect_target_rows("落点路径行按勾选 Agent 逐行在场"),
        Step::Snapshot("install-project-view-default"),
    ]);
    steps.extend(close_install_dialog());
    scenario("skills-install-dialog-project-view", steps)
}

/// 只预置项目行 + 用户级 Agent（不装任何项目级）：所有内置条目项目级均未装，
/// 生效视图徽标取自用户级那份。不复用徽标夹具（它会装 Claude Code 项目级）；
/// 自定义技能也不可作锚——项目级扫描对无安装记录的自定义条目给 Unknown（按已装对待）。
fn user_only_fixture_steps() -> Vec<Step> {
    let mut steps = vec![Step::Act {
        describe: "预置项目行并只装用户级 Agent",
        action: Box::new(|_, _, _| {
            seed_target_project_b();
            seed_badge_project();
            // 全量下徽标夹具已把 Claude Code 项目级装进同一伪造项目：卸载复位保前提。

            badge_agent_uninstall(BADGE_AGENT_PROJECT, Scope::Project);
            badge_agent_install(BADGE_AGENT_USER, Scope::User);
        }),
    }];
    steps.push(reload_studio());
    steps.push(settle_when(
        "项目清单收敛（含徽标夹具项目）",
        |studio, _, _| {
            studio
                .projects()
                .iter()
                .any(|row| row.key == BADGE_PROJ_KEY)
        },
    ));
    steps.extend(select_project_steps(
        "proj-row-walk-badge-scope",
        BADGE_PROJ_KEY,
    ));
    steps.extend(super::support::click_sidebar(PageId::Skills));
    steps
}

/// 生效视图 + 徽标取自用户级（仅装用户级 Agent）：默认落点用户级、无项目下拉。
fn install_effective_user_badge_scenario() -> Scenario {
    let first_install_id = leak_button_id("skill-install-", &catalog::skills()[0].name);
    let mut steps = user_only_fixture_steps();
    steps.extend([
        settle_stable("技能页按生效口径挂载收敛", "skill-list"),
        select_first_skill("选择首个技能"),
        expect_first_skill_selected(),
    ]);
    steps.extend(open_install_dialog(first_install_id));
    steps.push(settle_stable("对话框入场收敛", "skill-install-cancel"));
    steps.extend([
        expect_pick_target(
            "生效视图徽标取自用户级，默认落点用户级",
            Scope::User,
            Some(BADGE_PROJ_KEY),
        ),
        expect_project_select_present("用户级落点不出现项目下拉", false),
        expect_target_rows("落点路径行按勾选 Agent 逐行在场"),
        Step::Snapshot("install-effective-user-badge-default"),
    ]);
    steps.extend(close_install_dialog());
    scenario("skills-install-dialog-effective-user-badge", steps)
}

/// 用户级视图打开：默认落点用户级；点「项目级」单选出现下拉、点回「用户级」
/// 下拉消失（落点单选行为）。
fn install_user_view_scenario(first_install_id: &'static str) -> Scenario {
    let mut steps = install_fixture_steps();
    steps.extend([settle_when(
        "技能页生效视图收敛（Claude Code 徽标在场）",
        |_, window, _| badge_tag_visible(window, "Claude Code 已装"),
    )]);
    steps.extend([
        click_scope_segment("口径切到用户级", 1),
        settle_when("壳口径切到用户级", |studio, _, _| {
            studio.view_scope() == ViewScope::User
        }),
        settle_stable("用户级视图整页重挂收敛", "skill-list"),
        select_first_skill("选择首个技能"),
        expect_first_skill_selected(),
    ]);
    steps.extend(open_install_dialog(first_install_id));
    steps.push(settle_stable("对话框入场收敛", "skill-install-cancel"));
    steps.extend([
        expect_pick_target(
            "用户级视图打开默认落点用户级",
            Scope::User,
            Some(BADGE_PROJ_KEY),
        ),
        expect_project_select_present("用户级落点不出现项目下拉", false),
        expect_target_rows("落点路径行按勾选 Agent 逐行在场"),
    ]);
    steps.push(click("落点单选切到项目级", id("scope-choice-project")));
    steps.extend([
        expect_pick_target(
            "点「项目级」后落点切到项目级",
            Scope::Project,
            Some(BADGE_PROJ_KEY),
        ),
        expect_project_select_present("落点选「项目级」时出现项目下拉", true),
    ]);
    steps.push(click("落点单选切回用户级", id("scope-choice-user")));
    steps.extend([
        expect_pick_target(
            "点回「用户级」后落点切回用户级",
            Scope::User,
            Some(BADGE_PROJ_KEY),
        ),
        expect_project_select_present("切回用户级后项目下拉消失", false),
        Step::Snapshot("install-user-view-default"),
    ]);
    steps.extend(close_install_dialog());
    scenario("skills-install-dialog-user-view", steps)
}

/// 无项目：项目级单选禁用并显示提示，点击不改变落点（本场景清空项目行，
/// 排在模块末位）。
fn install_no_project_scenario(first_install_id: &'static str) -> Scenario {
    let mut steps = vec![
        Step::Act {
            describe: "清空项目行制造「无项目」前置（经生产建库入口）",
            action: Box::new(|_, _, _| clear_project_rows()),
        },
        reload_studio(),
        settle_when("项目清单收敛为空", |studio, _, _| {
            studio.projects().is_empty()
        }),
    ];
    steps.extend(super::support::click_sidebar(PageId::Skills));
    steps.extend([
        click_scope_segment("口径回生效（触发整页按无项目 seed 重挂）", 0),
        settle_when("壳口径回生效", |studio, _, _| {
            studio.view_scope() == ViewScope::Effective
        }),
        settle_stable("无项目整页重挂收敛", "skill-list"),
        select_first_skill("选择首个技能"),
        expect_first_skill_selected(),
    ]);
    steps.extend(open_install_dialog(first_install_id));
    steps.push(settle_stable("对话框入场收敛", "skill-install-cancel"));
    steps.extend([
        expect_pick_scope("无项目时默认落点用户级", Scope::User),
        Step::ExpectState(Box::new(|_, window: &Window, _: &App| {
            assert!(
                window
                    .try_find(ElementId::from("scope-choice-hint"))
                    .is_some_and(|el| el.visible()),
                "无项目时项目级单选后应显示提示"
            );
        })),
        Step::Snapshot("install-no-project-hint"),
        click("禁用的项目级单选", id("scope-choice-project")),
        expect_pick_scope("点击禁用项目级不改变落点", Scope::User),
        Step::Snapshot("install-no-project-disabled"),
    ]);
    steps.extend(close_install_dialog());
    scenario("skills-install-dialog-no-project", steps)
}

// ===== toast 结果通知与页内报告行移除走查（ui-usage §5，test-strategy §2 Goal 6）=====

/// toast 场景专用技能名：全新条目零既有安装，判定不受他场景盘上状态影响。
const TOAST_SKILL: &str = "toast-skill";

/// 备份场景专用技能名：全量跑里 toast 条目已被前序场景装到用户级，复用会使默认勾选为空、无 toast。
const BACKUP_SKILL: &str = "backup-skill";

fn backup_skill_files() -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    files.insert(
        std::path::PathBuf::from("SKILL.md"),
        format!("---\nname: {BACKUP_SKILL}\ndescription: 备份走查技能\n---\n\n正文。\n")
            .into_bytes(),
    );
    files
}

fn toast_skill_files() -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    files.insert(
        std::path::PathBuf::from("SKILL.md"),
        format!("---\nname: {TOAST_SKILL}\ndescription: toast 走查技能\n---\n\n正文。\n")
            .into_bytes(),
    );
    files
}

/// 经生产写径预置自定义技能正本；批内幂等（b16970a 判例）：已存在即跳过创建。
fn ensure_skill_canonical(
    home: &Path,
    name: &str,
    files: &std::collections::BTreeMap<std::path::PathBuf, Vec<u8>>,
) {
    let dir = home.join("capabilities").join("skills").join(name);
    if !dir.exists() {
        capabilities::create_skill(home, name).expect("创建技能正本");
    }
    capabilities::save_skill(home, name, files).expect("写入技能正本");
}

fn preset_toast_skill() -> Step {
    Step::Act {
        describe: "预置 toast 场景技能正本",
        action: Box::new(|_, _, _| {
            ensure_skill_canonical(
                &catalog::forge_home(),
                TOAST_SKILL,
                &toast_skill_files(),
            );
        }),
    }
}

fn backup_skill_dir() -> std::path::PathBuf {
    catalog::forge_home()
        .join("project")
        .join(".forge")
        .join("backup")
        .join("claude")
}

/// 技能页安装成功：逐 Agent 一条 toast、条数恰等于 Agent 数、堆叠互不遮挡、
/// 无页内报告行。逐字文案由同帧截图目视取证（Notification.message 无观察缝）。
fn install_toast_scenario() -> Scenario {
    let agent_count = catalog::agent_display_names().len();
    let mut steps = vec![preset_toast_skill()];
    steps.extend(super::support::click_sidebar(PageId::Skills));
    steps.extend([
        settle_stable("技能页挂载收敛", "skill-list"),
        select_skill(TOAST_SKILL),
        settle_when("目标技能选中收敛", |studio, _, cx| {
            skills_state(studio, cx).selected.as_deref() == Some(TOAST_SKILL)
        }),
        click(
            "详情头安装按钮",
            id(leak_button_id("skill-install-", TOAST_SKILL)),
        ),
        settle_when("安装对话框打开", |studio, _, cx| {
            skills_state(studio, cx).install_pick.is_some()
        }),
        settle_dialog_stable("对话框入场收敛", "skill-install-confirm"),
        expect_pick_scope("生效视图未装默认落点用户级", Scope::User),
        Step::ExpectState(Box::new(move |studio: &Studio, _: &Window, cx: &App| {
            let pick = skills_state(studio, cx)
                .install_pick
                .clone()
                .expect("对话框应已打开");
            assert_eq!(
                pick.selected.len(),
                agent_count,
                "全新条目默认应勾选全部 {agent_count} 个 Agent"
            );
        })),
        click("确认安装", id("skill-install-confirm")),
        settle_toasts("逐 Agent toast 到场", agent_count),
        expect_toast_count("一次安装每 Agent 恰一条 toast", agent_count),
        settle_toasts_placed("toast 堆叠入场收敛"),
        hover_toast_stack("悬停展开 toast 栈"),
        settle_toasts_placed("toast 栈展开收敛"),
        expect_toasts_disjoint("多条 toast 堆叠"),
        expect_toasts_avoid_elements(
            "toast 不盖详情头动作区（编辑/安装/删除按钮 bounds 与 toast 不相交）",
            vec![
                leak_button_id("skill-edit-", TOAST_SKILL),
                leak_button_id("skill-install-", TOAST_SKILL),
                leak_button_id("skill-delete-", TOAST_SKILL),
            ],
        ),
        expect_no_report_line("skill-report", "技能页安装后"),
        Step::Snapshot("skills-install-toast-stacked"),
    ]);
    scenario("skills-install-toast-stacked", steps)
}

/// 重装段：勾选收敛到单 Agent、确认重装并核对内核备份目录。
fn backup_reinstall_steps() -> Vec<Step> {
    vec![
        click(
            "详情头安装按钮（重装）",
            id(leak_button_id("skill-install-", BACKUP_SKILL)),
        ),
        settle_dialog_stable("重装对话框入场收敛", "skill-install-confirm"),
        expect_pick_target(
            "已装条目重装默认落点项目级",
            Scope::Project,
            Some(BADGE_PROJ_KEY),
        ),
        Step::Act {
            describe: "勾选收敛到仅 Claude Code（默认勾选随 Stale 态变化，逐项对齐）",
            action: Box::new(|studio, window, cx| {
                for (ix, _) in catalog::agent_display_names().iter().enumerate() {
                    let picked = skills_state(studio.read(cx), cx)
                        .install_pick
                        .clone()
                        .expect("对话框应已打开")
                        .selected;
                    if picked.contains(&ix) != (ix == 0) {
                        click_at(
                            window,
                            &Anchor::By(ElementId::Name(SharedString::from(format!(
                                "skill-install-opt-{ix}"
                            )))),
                            cx,
                        );
                    }
                }
            }),
        },
        Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
            let pick = skills_state(studio, cx)
                .install_pick
                .clone()
                .expect("对话框应已打开");
            assert_eq!(pick.selected.len(), 1, "重装应只勾选被点选的 Agent");
        })),
        click("确认重装", id("skill-install-confirm")),
        settle_when("重装写径回流（busy 清）", |studio, _, cx| {
            !skills_state(studio, cx).busy
        }),
        Step::Act {
            describe: "重装产生内核备份（.forge/backup/claude 下含被替换技能）",
            action: Box::new(|_, _, _| {
                let backup = backup_skill_dir();
                let found = std::fs::read_dir(&backup)
                    .expect("备份目录应在场")
                    .filter_map(Result::ok)
                    .any(|batch| batch.path().join("skills").join(BACKUP_SKILL).is_dir());
                assert!(found, "备份应含被替换版本 skills/{BACKUP_SKILL}");
            }),
        },
    ]
}

/// 项目级安装触发内核备份：重装同一落点产生冲突换位，toast 在场且真实临时根
/// 的 .forge/backup 出现被替换版本；首次安装不得产生备份。
fn install_backup_scenario() -> Scenario {
    let mut steps = vec![
        Step::Act {
            describe: "预置徽标夹具项目与备份场景技能正本",
            action: Box::new(|_, _, _| {
                seed_badge_project();
                ensure_skill_canonical(
                    &catalog::forge_home(),
                    BACKUP_SKILL,
                    &backup_skill_files(),
                );
            }),
        },
        reload_studio(),
        settle_when(
            "项目清单收敛（含徽标夹具项目）",
            |studio, _, _| {
                studio
                    .projects()
                    .iter()
                    .any(|row| row.key == BADGE_PROJ_KEY)
            },
        ),
    ];
    steps.extend(select_project_steps(
        "proj-row-walk-badge-scope",
        BADGE_PROJ_KEY,
    ));
    steps.extend(super::support::click_sidebar(PageId::Skills));
    steps.extend([
        settle_stable("技能页挂载收敛", "skill-list"),
        select_skill(BACKUP_SKILL),
        click("详情头安装按钮", id(leak_button_id("skill-install-", BACKUP_SKILL))),
        settle_dialog_stable("对话框入场收敛", "skill-install-confirm"),
        click("落点单选切到项目级", id("scope-choice-project")),
        expect_pick_target(
            "项目级落点默认当前项目",
            Scope::Project,
            Some(BADGE_PROJ_KEY),
        ),
        click("确认安装", id("skill-install-confirm")),
        settle_toasts("首次项目级安装 toast 到场", 1),
        Step::Act {
            describe: "首次安装不产生备份（backup 目录缺席）",
            action: Box::new(|_, _, _| {
                assert!(
                    !backup_skill_dir().exists(),
                    "首次安装不应产生备份目录：{:?}",
                    backup_skill_dir()
                );
            }),
        },
        Step::Act {
            describe: "更新正本内容（重装触发冲突换位备份的前提）",
            action: Box::new(|_, _, _| {
                let home = catalog::forge_home();
                let mut files = backup_skill_files();
                files.insert(
                    std::path::PathBuf::from("SKILL.md"),
                    format!(
                        "---\nname: {BACKUP_SKILL}\ndescription: 备份走查技能\n---\n\n更新后的正文。\n"
                    )
                    .into_bytes(),
                );
                capabilities::save_skill(&home, BACKUP_SKILL, &files)
                    .expect("更新技能正本");
            }),
        },
    ]);
    // 首次安装 toast（5 秒自动隐藏）会遮住详情头安装按钮：清场后再开重装对话框。
    steps.push(Step::Act {
        describe: "首次安装 toast 清场（读注册表计数后清场）",
        action: Box::new(|_, window, cx| {
            use gpui_kit::component::WindowExt as _;
            assert!(
                window.notifications(cx).len() == catalog::agent_display_names().len(),
                "首次项目级安装 toast 应仍注册在通知列表"
            );
            window.clear_notifications(cx);
        }),
    });
    steps.push(settle_when("toast 清场后不在场", |_, window, _| {
        super::support::visible_toasts(window).is_empty()
    }));
    steps.extend(backup_reinstall_steps());
    steps.extend([Step::Snapshot("skills-install-backup-toast")]);
    scenario("skills-install-backup-toast", steps)
}

// ===== 按落点安装与卸载的界面反馈走查（test-strategy §2 Goal 5 ui 八条）=====

/// 反馈场景共用 Agent：夹具只装这一个 Agent 的自定义条目；本夹具下无其他安装，
/// 「{Codex} 已装 / 待卸载 / 未装」与「用户级」tag 的在场即该条目徽标的唯一信号。
pub(super) const FEEDBACK_AGENT_NAME: &str = "Codex";

/// 反馈场景共用技能名：全新自定义条目，安装前后状态只由本场景写径决定。
pub(super) const FEEDBACK_SKILL: &str = "feedbackskill";

fn feedback_agent() -> Agent {
    let agents = catalog::agent_display_names();
    let ix = agents
        .iter()
        .position(|name| *name == FEEDBACK_AGENT_NAME)
        .expect("Agent 列表应含 Codex");
    forge_agents::AGENTS[ix]
}

/// 「{共用 Agent} {状态字}」徽标 tag 的在场判定（tag id 即徽标文本）。
pub(super) fn agent_word_tag(window: &Window, word: &str) -> bool {
    badge_tag_visible(window, &format!("{FEEDBACK_AGENT_NAME} {word}"))
}

/// 经生产写径把自定义能力装到指定层级（夹具顺序铁律：只经 install API）。
pub(super) fn install_custom_fixture(kind: CapabilityKind, name: &str, scope: Scope) {
    let home = catalog::forge_home();
    let user_root = catalog::user_root();
    let project_root;
    let env = AssetEnv {
        scope,
        home_root: &user_root,
        project_root: match scope {
            Scope::User => Path::new(""),
            Scope::Project => {
                project_root = home.join("project");
                &project_root
            }
        },
        now_utc: Utc::now(),
    };
    let mut emit = |_: bool, _: &str| {};
    let result = match kind {
        CapabilityKind::Skill => {
            capabilities::install_custom_skill(&home, feedback_agent(), &env, name, &mut emit)
        }
        CapabilityKind::Expert => {
            capabilities::install_custom_expert(&home, feedback_agent(), &env, name, &mut emit)
        }
    };
    result.expect("经生产写径安装自定义夹具条目");
}

/// 禁用即制造「已装待卸载」前置（卸载模式由页面对禁用已装条目自动判定）。
pub(super) fn disable_custom_fixture(kind: CapabilityKind, name: &str) {
    capabilities::set_enabled(&catalog::forge_home(), kind, name, false)
        .expect("禁用自定义夹具条目");
}

fn feedback_skill_files(name: &str) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    files.insert(
        std::path::PathBuf::from("SKILL.md"),
        format!("---\nname: {name}\ndescription: 安装卸载反馈走查技能\n---\n\n正文。\n")
            .into_bytes(),
    );
    files
}


pub(super) fn feedback_project_steps(page: PageId) -> Vec<Step> {
    let mut steps = vec![
        Step::Act {
            describe: "预置反馈夹具项目（项目级写入只落临时根内的伪造项目）",
            action: Box::new(|_, _, _| seed_badge_project()),
        },
        reload_studio(),
        settle_when(
            "项目清单收敛（含反馈夹具项目）",
            |studio, _, _| {
                studio
                    .projects()
                    .iter()
                    .any(|row| row.key == BADGE_PROJ_KEY)
            },
        ),
    ];
    steps.extend(select_project_steps(
        "proj-row-walk-badge-scope",
        BADGE_PROJ_KEY,
    ));
    steps.extend(super::support::click_sidebar(page));
    steps
}

fn preset_feedback_skill() -> Step {
    Step::Act {
        describe: "预置反馈场景技能正本",
        action: Box::new(|_, _, _| {
            ensure_skill_canonical(
                &catalog::forge_home(),
                FEEDBACK_SKILL,
                &feedback_skill_files(FEEDBACK_SKILL),
            );
        }),
    }
}

/// 两级都装并禁用的夹具技能（先用户级再项目级，卸载确认框提示句的前提）。
fn feedback_skill_two_level_act() -> Step {
    Step::Act {
        describe: "预置两级都装并禁用的夹具技能（先用户级后项目级，经生产写径）",
        action: Box::new(|_, _, _| {
            ensure_skill_canonical(
                &catalog::forge_home(),
                FEEDBACK_SKILL,
                &feedback_skill_files(FEEDBACK_SKILL),
            );
            install_custom_fixture(CapabilityKind::Skill, FEEDBACK_SKILL, Scope::User);
            install_custom_fixture(CapabilityKind::Skill, FEEDBACK_SKILL, Scope::Project);
            disable_custom_fixture(CapabilityKind::Skill, FEEDBACK_SKILL);
        }),
    }
}

fn select_feedback_skill() -> Vec<Step> {
    vec![
        settle_stable("条目列表挂载收敛", "skill-list"),
        select_skill(FEEDBACK_SKILL),
        settle_when("反馈夹具技能选中收敛", |studio, _, cx| {
            skills_state(studio, cx).selected.as_deref() == Some(FEEDBACK_SKILL)
        }),
    ]
}

/// 卸载模式对话框入场：确认键 id 随模式换名，其在场即卸载模式信号。
fn open_uninstall_dialog(button_id: &'static str, ok_id: &'static str) -> Vec<Step> {
    vec![
        click("详情头卸载按钮", id(button_id)),
        settle_stable("卸载对话框入场收敛（卸载确认键在场）", ok_id),
    ]
}

/// 技能页项目级安装反馈（Goal 5 AC1）：落点选项目级执行安装后，当前项目
/// 口径下徽标变为已装。安装前「Codex 已装」不在场是「变为」的负锚。
fn install_project_feedback_scenario() -> Scenario {
    let install_id = leak_button_id("skill-install-", FEEDBACK_SKILL);
    let mut steps = vec![preset_feedback_skill()];
    steps.extend(feedback_project_steps(PageId::Skills));
    steps.extend(select_feedback_skill());
    steps.extend([Step::ExpectState(Box::new(
        |_: &Studio, window: &Window, _: &App| {
            assert!(
                !agent_word_tag(window, "已装"),
                "安装前当前项目口径下该技能不应显示已装徽标"
            );
        },
    ))]);
    steps.extend(open_install_dialog(install_id));
    steps.push(settle_dialog_stable(
        "对话框入场收敛",
        "skill-install-confirm",
    ));
    steps.extend([
        click("落点单选切到项目级", id("scope-choice-project")),
        expect_pick_target(
            "落点选项目级且项目为夹具项目",
            Scope::Project,
            Some(BADGE_PROJ_KEY),
        ),
        click("确认安装", id("skill-install-confirm")),
        settle_when("安装写径回流（busy 清）", |studio, _, cx| {
            !skills_state(studio, cx).busy
        }),
        settle_when(
            "项目级安装后当前项目口径徽标变为已装",
            |_, window, _| agent_word_tag(window, "已装"),
        ),
        Step::Snapshot("skills-install-project-badge-installed"),
    ]);
    scenario("skills-install-project-feedback", steps)
}

/// 技能页用户级视图卸载反馈（Goal 5 AC3）：待卸载 → 未装。
fn uninstall_user_feedback_scenario() -> Scenario {
    let install_id = leak_button_id("skill-install-", FEEDBACK_SKILL);
    let mut steps = vec![
        preset_feedback_skill(),
        Step::Act {
            describe: "用户级安装并禁用（经生产写径）",
            action: Box::new(|_, _, _| {
                install_custom_fixture(CapabilityKind::Skill, FEEDBACK_SKILL, Scope::User);
                disable_custom_fixture(CapabilityKind::Skill, FEEDBACK_SKILL);
            }),
        },
    ];
    steps.extend(feedback_project_steps(PageId::Skills));
    steps.extend([
        click_scope_segment("口径切到用户级", 1),
        settle_when("壳口径切到用户级", |studio, _, _| {
            studio.view_scope() == ViewScope::User
        }),
    ]);
    steps.extend(select_feedback_skill());
    steps.extend([settle_when(
        "禁用已装条目显示待卸载徽标",
        |_, window, _| agent_word_tag(window, "待卸载"),
    )]);
    steps.extend(open_uninstall_dialog(install_id, "skill-install-uninstall"));
    steps.extend([
        click("确认卸载", id("skill-install-uninstall")),
        settle_when("卸载写径回流（busy 清）", |studio, _, cx| {
            !skills_state(studio, cx).busy
        }),
        settle_when("用户级口径徽标变为未装", |_, window, _| {
            agent_word_tag(window, "未装")
        }),
        settle_when(
            "卸载重扫收敛（待卸载徽标清空）",
            |_, window, _| !agent_word_tag(window, "待卸载"),
        ),
        Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
            assert!(!agent_word_tag(window, "待卸载"), "卸载后待卸载徽标应消失");
        })),
        Step::Snapshot("skills-uninstall-user-badge-missing"),
    ]);
    scenario("skills-uninstall-user-feedback", steps)
}

/// 技能页项目级视图卸载反馈（Goal 5 AC5）：已装 → 「用户级」。
/// 反馈场景的项目级切换：夹具没有用户级独装的条目，不能用「用户级」徽标做
/// 收敛锚，改以壳口径状态 + 整页重挂稳定收敛（列表元素随页传入）。
pub(super) fn switch_project_scope_steps(list: &'static str) -> Vec<Step> {
    vec![
        click_scope_segment("口径切到项目级", 2),
        settle_when("壳口径切到项目级", |studio, _, _| {
            studio.view_scope() == ViewScope::Project
        }),
        settle_stable("项目级视图整页重挂收敛", list),
    ]
}

fn uninstall_project_feedback_scenario() -> Scenario {
    let install_id = leak_button_id("skill-install-", FEEDBACK_SKILL);
    let mut steps = vec![feedback_skill_two_level_act()];
    steps.extend(feedback_project_steps(PageId::Skills));
    steps.extend(switch_project_scope_steps("skill-list"));
    steps.extend(select_feedback_skill());
    steps.extend([settle_when(
        "项目级口径显示待卸载徽标（项目级那份已装但条目被禁用）",
        |_, window, _| agent_word_tag(window, "待卸载"),
    )]);
    steps.extend(open_uninstall_dialog(install_id, "skill-install-uninstall"));
    steps.extend([
        click("确认卸载", id("skill-install-uninstall")),
        settle_when("卸载写径回流（busy 清）", |studio, _, cx| {
            !skills_state(studio, cx).busy
        }),
        settle_when(
            "项目级口径徽标变为「用户级」",
            |_, window, _| badge_tag_visible(window, "user-scope"),
        ),
        // 卸载写径回流后整页重扫异步：徽标清空收敛先行，断言同帧复核。
        settle_when(
            "卸载重扫收敛（已装/待卸载徽标清空）",
            |_, window, _| !agent_word_tag(window, "已装") && !agent_word_tag(window, "待卸载"),
        ),
        Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
            assert!(
                !agent_word_tag(window, "已装") && !agent_word_tag(window, "待卸载"),
                "卸掉项目级那一份后不应再显示已装 / 待卸载徽标"
            );
        })),
        Step::Snapshot("skills-uninstall-project-badge-user-scope"),
    ]);
    scenario("skills-uninstall-project-feedback", steps)
}

/// 技能页生效视图两级卸载确认框提示句（Goal 5 AC7）。提示句是普通 div 文本，
/// 不进 texts() 录制面（见 open_install_dialog 上方三通道实测注释）；改用
/// 「生效视图对话框比项目级视图高出一行提示」的确认键纵向位移做可红断言，
/// 句子本身由同帧截图目视取证。
fn uninstall_note_scenario() -> Scenario {
    let install_id = leak_button_id("skill-install-", FEEDBACK_SKILL);
    let base_y = std::rc::Rc::new(std::cell::Cell::new(0.0_f32));
    let note_y = std::rc::Rc::new(std::cell::Cell::new(0.0_f32));
    let mut steps = vec![feedback_skill_two_level_act()];
    steps.extend(feedback_project_steps(PageId::Skills));
    steps.extend(switch_project_scope_steps("skill-list"));
    steps.extend(select_feedback_skill());
    steps.extend([settle_when(
        "项目级口径显示待卸载徽标",
        |_, window, _| agent_word_tag(window, "待卸载"),
    )]);
    steps.extend(open_uninstall_dialog(install_id, "skill-install-uninstall"));
    steps.push(Step::Act {
        describe: "记录项目级视图卸载对话框确认键纵向位置（无提示句基准）",
        action: {
            let cell = std::rc::Rc::clone(&base_y);
            Box::new(move |_, window, _| {
                cell.set(
                    window
                        .find(ElementId::from("skill-install-uninstall"))
                        .bounds()
                        .top()
                        .as_f32(),
                );
            })
        },
    });
    steps.extend(close_install_dialog());
    steps.extend([
        click_scope_segment("口径切到生效", 0),
        settle_when("壳口径切到生效", |studio, _, _| {
            studio.view_scope() == ViewScope::Effective
        }),
    ]);
    steps.extend(select_feedback_skill());
    steps.extend([settle_when(
        "两级都装的禁用条目显示待卸载徽标",
        |_, window, _| agent_word_tag(window, "待卸载"),
    )]);
    steps.extend(open_uninstall_dialog(install_id, "skill-install-uninstall"));
    steps.push(Step::Act {
        describe: "记录生效视图卸载对话框确认键纵向位置（含提示句一行）",
        action: {
            let cell = std::rc::Rc::clone(&note_y);
            Box::new(move |_, window, _| {
                cell.set(
                    window
                        .find(ElementId::from("skill-install-uninstall"))
                        .bounds()
                        .top()
                        .as_f32(),
                );
            })
        },
    });
    steps.extend([
        Step::ExpectState(Box::new(move |_: &Studio, _: &Window, _: &App| {
            assert!(
                note_y.get() - base_y.get() >= 12.0,
                "生效视图两级卸载确认框应比项目级视图高出一行改用用户级提示：基准 {} / 生效 {}",
                base_y.get(),
                note_y.get()
            );
        })),
        Step::Snapshot("skills-uninstall-effective-note"),
        click("确认卸载", id("skill-install-uninstall")),
        settle_when(
            "卸载写径回流（busy 清且对话框关闭）",
            |studio, _, cx| {
                let state = skills_state(studio, cx);
                !state.busy && state.install_pick.is_none()
            },
        ),
    ]);
    scenario("skills-uninstall-effective-note", steps)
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
    all.push(install_project_feedback_scenario());
    all.push(uninstall_user_feedback_scenario());
    all.push(uninstall_project_feedback_scenario());
    all.push(uninstall_note_scenario());
    let first_install_id = leak_button_id("skill-install-", &catalog::skills()[0].name);
    all.push(install_project_scope_scenario(first_install_id));
    all.push(install_project_view_scenario(first_install_id));
    all.push(install_effective_user_badge_scenario());
    all.push(install_user_view_scenario(first_install_id));
    all.push(install_no_project_scenario(first_install_id));
    all.push(install_toast_scenario());
    all.push(install_backup_scenario());
    all
}
