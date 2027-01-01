use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Utc;
use forge_agents::install::{InstallRequest, run as install_run};
use forge_agents::{Agent, CapabilityKind, Scope};
use forge_infra::ports::{CommandRunner, RunError, RunOutput};
use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::integration_page::RunAction;
use forge_ui::pages::PageId;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{App, ElementId, SharedString, Size, Window, px, size};

/// 本批场景取证档位（ui-usage §7：1280 档）。
const CLI_VIEWPORT: Size<gpui_kit::Pixels> = size(px(1280.), px(820.));
const CLI_MISSING_BANNER: &str = "未找到 Forge CLI，去设置指定路径";

use super::settings::{plain_cli, seed_stale_mcp, store_saved_path};
use super::skills::{BADGE_PROJ_KEY, badge_fixture_steps};
use super::support::{
    agent_card_ix, click, click_sidebar, click_toast, expect_dialog, expect_no_report_line,
    expect_toast_count, expect_toasts_disjoint, expect_viewport, hover_toast_stack,
    integration_ready, integration_state, page_of, page_text, pick_agent, reload_studio, scenario,
    scenarios_on, select_project_steps, select_row, select_row_visible, settle_dialog_stable,
    settle_toasts, settle_toasts_placed, text_under, visible_toasts,
};

use crate::harness::{Anchor, Scenario, Step, id, settle_stable, settle_when};
fn expect_integration_selected(studio: &Studio, _window: &Window, cx: &App) {
    let state = integration_state(studio, cx);
    assert_eq!(studio.current_page(), PageId::Integration);
    assert_eq!(
        state.selected_agent.as_deref(),
        Some(catalog::agent_picker_options()[0].display_name.as_str()),
        "进入集成页默认选中 Agent 选择器首项"
    );
}

// ===== toast 通知与跳转走查（ui-usage §5，test-strategy §2 Goal 6 / Goal 7）=====
// toast 逐字文案无走查层观察缝（gpui-kit Notification.message 私有、未注册
// test_text）：在场、条数与 bounds 走元素断言，文案以同帧截图目视取证。

/// 失败夹具项目键（toast 失败场景）：Claude Code 项目技能落点被 sabotage 成文件。
const FAIL_PROJ_KEY: &str = "walk-toast-fail";

/// 跳转目标项目键（toast 跳转场景）：键序紧随徽标夹具项目（当前落点）之后——
/// Select 弹层窗口锚在已提交项开始渲染，目标键相邻保证跳转目标行始终在可视
/// 窗口内，全量跑下清单被批内其他场景项目撑大也不出窗。
const JUMP_PROJ_KEY: &str = "walk-badge-scope-jump";

struct RefuseRunner;

impl CommandRunner for RefuseRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Err(RunError {
            message: "夹具装配不应发起外部命令".to_owned(),
            timed_out: false,
        })
    }
}

/// 额外夹具项目行 + 主工作区行（对齐 badge 夹具形态，ws_path 指向临时根子目录）。
fn seed_extra_project(key: &'static str, id: &'static str, title: &'static str, ws_dir: &str) {
    let home = catalog::forge_home();
    crate::project_seed::seed_project_row(&home, id, key, title);
    crate::project_seed::seed_project_workspace(&home, id, &home.join(ws_dir).to_string_lossy());
}

/// 经生产写径 `install::run` 补装一个 Agent（卸载场景的前置落盘）。
fn fixture_agent_install(agent: Agent, scope: Scope) {
    let home = catalog::forge_home();
    let exe = std::env::current_exe().expect("当前测试进程可执行路径");
    let request = InstallRequest {
        scope,
        uninstall: false,
        forge_home: &home,
        home_root: &home,
        project_root: &home.join("project"),
        exe: &exe,
        runner: &RefuseRunner,
        claude_command: None,
        now_utc: Utc::now(),
        eager_tool_names: &forge_mcp::TOOL_NAMES,
        duplicate_override: None,
        custom_skills: &[],
        custom_experts: &[],
    };
    install_run(agent, &request, &mut |_, _| {}).expect("经生产写径安装夹具 Agent");
}

/// 被锁定的落点文件：Antigravity 项目级首个内置技能的 SKILL.md。
fn locked_skill_file() -> PathBuf {
    let agy_ix = agent_card_ix("Antigravity");
    catalog::install_target_path(
        CapabilityKind::Skill,
        agy_ix,
        Scope::Project,
        &catalog::forge_home().join("project"),
    )
    .join(catalog::skills()[0].name.as_str())
    .join("SKILL.md")
}

static HELD_LOCK: Mutex<Option<std::fs::File>> = Mutex::new(None);

fn visible(window: &Window, name: &'static str) -> bool {
    window
        .try_find(ElementId::from(name))
        .is_some_and(|el| el.visible())
}

fn ready() -> Step {
    integration_ready()
}

fn row_text(window: &Window, row: usize) -> Option<String> {
    let key = ElementId::from(SharedString::from(format!("integration-row-{row}-entry")));
    gpui_kit::base::test_support::texts(window)
        .into_iter()
        .find(|t| t.visible() && t.path().last() == Some(&key))
        .map(|t| t.text().to_owned())
}

fn expect_columns(_: &Studio, window: &Window, _: &App) {
    let columns = [
        "integration-row-0-check",
        "integration-row-0-entry",
        "integration-row-0-user-cell",
        "goto-0",
    ]
    .map(|key| {
        let el = window.find(ElementId::from(key));
        assert!(el.visible(), "{key} 不可见");
        el.bounds()
    });
    assert!(
        columns
            .windows(2)
            .all(|pair| pair[0].right() <= pair[1].left())
    );
    assert!(columns[3].right() <= window.viewport_size().width);
    assert!(columns[3].right() - columns[0].left() > window.viewport_size().width * 0.75);
    let header_texts = gpui_kit::base::test_support::texts(window);
    for (key, expected) in [
        ("integration-th-entry", "条目"),
        ("integration-th-storage", "存储路径"),
        ("integration-th-action", "快捷"),
    ] {
        assert!(
            header_texts.iter().any(|t| {
                t.visible()
                    && t.path().last() == Some(&ElementId::from(key))
                    && t.text() == expected
            }),
            "表头 {key} 应为「{expected}」"
        );
    }
    let user_cell = window
        .find(ElementId::from("integration-row-0-user-cell"))
        .bounds();
    let project_cell = window
        .find(ElementId::from("integration-row-0-project-cell"))
        .bounds();
    assert!(
        user_cell.bottom() <= project_cell.origin.y,
        "存储路径格内用户级行在上、项目级行在下：{user_cell:?} {project_cell:?}"
    );
    assert!(
        project_cell.right() <= columns[3].left(),
        "存储路径格不越过快捷列"
    );
    assert!(
        row_text(window, 0)
            .expect("首行")
            .contains("|技能 · Forge 内置")
    );
}

fn fingerprint(hook: bool) -> Scenario {
    let (name, query, prefix, suffix, page, expanded) = if hook {
        (
            "integration-hook-fingerprint",
            "p r e t o o l u s e",
            "PreToolUse · mcp__forge__|^Agent$|^Task$|Hook · Forge 内置 · ",
            "hook pre-tool-use --agent claude",
            PageId::Hooks,
            "hooks-preview-pre-tool-use",
        )
    } else {
        (
            "integration-mcp-fingerprint",
            "m c p",
            "forge|MCP · Forge 内置 · ",
            " mcp",
            PageId::Mcp,
            "mcp-project-copy-snippet",
        )
    };
    let row = std::rc::Rc::new(std::cell::Cell::new(None));
    let selected = std::rc::Rc::clone(&row);
    let mut steps = badge_fixture_steps(PageId::Integration);
    steps.extend(pick_agent("Claude Code"));
    steps.extend([
        ready(),
        click("搜索条目", id("integration-search-input")),
        Step::Keystrokes { text: query },
        settle_when(
            "筛选后可见真实主行与命令摘要",
            move |_, window, _| {
                let found = (0..8).find(|ix| {
                    row_text(window, *ix)
                        .is_some_and(|text| text.starts_with(prefix) && text.ends_with(suffix))
                });
                selected.set(found);
                found.is_some()
            },
        ),
        Step::Snapshot("filtered"),
        Step::Act {
            describe: "点击筛选结果的详情快捷入口",
            action: Box::new({
                let row = std::rc::Rc::clone(&row);
                move |_, window, cx| {
                    let ix = row.get().expect("匹配行");
                    let key = ElementId::from(SharedString::from(format!(
                        "integration-row-{ix}-entry-btn"
                    )));
                    let button = window.find(key.clone());
                    assert!(
                        button.visible()
                            && button.bounds().bottom() <= window.viewport_size().height
                    );
                    crate::harness::click(window, &Anchor::By(key), cx);
                }
            }),
        },
        settle_when("行内详情 Popover 展开", {
            let row = std::rc::Rc::clone(&row);
            move |_, window, _| {
                let ix = row.get().expect("匹配行");
                window
                    .try_find(ElementId::from(SharedString::from(format!(
                        "detail-pop-{ix}-content"
                    ))))
                    .is_some_and(|node| node.visible())
            }
        }),
        Step::ExpectState(Box::new(move |studio, window, _| {
            let _ = expanded;
            assert_eq!(studio.current_page(), PageId::Integration);
            let ix = row.get().expect("匹配行");
            let content = window.find(ElementId::from(SharedString::from(format!(
                "detail-pop-{ix}-content"
            ))));
            assert!(content.visible(), "详情 Popover 展开后可见");
            assert!(
                (content.bounds().size.width - px(630.)).as_f32().abs() < 1.,
                "详情 Popover 宽度 = 420 × 1.5，实际 {:?}",
                content.bounds().size.width
            );
            let _ = page;
        })),
        Step::Snapshot("expanded"),
    ]);
    scenario(name, steps)
}

fn skill_file(scope: Scope, ix: usize) -> PathBuf {
    let home = catalog::forge_home();
    let root = if scope == Scope::User {
        home
    } else {
        home.join("project")
    };
    Agent::ClaudeCode
        .definition()
        .install
        .layout(scope)
        .skill_dir
        .resolve(&root)
        .join(forge_agents::SKILLS[ix].0)
        .join("SKILL.md")
}

fn clear_user_skills() -> Step {
    Step::Act {
        describe: "清理隔离用户目录中首两项内置技能",
        action: Box::new(|_, _, _| {
            let home = catalog::forge_home();
            let env = forge_agents::install::AssetEnv {
                scope: Scope::User,
                home_root: &home,
                project_root: &home.join("project"),
                now_utc: Utc::now(),
            };
            for (name, _) in forge_agents::SKILLS.iter().take(2) {
                forge_agents::install::uninstall_skill(
                    Agent::ClaudeCode,
                    &env,
                    name,
                    &[],
                    &mut |_, _| {},
                )
                .expect("清理走查技能");
            }
        }),
    }
}

fn action_fixture() -> Vec<Step> {
    let mut steps = vec![clear_user_skills()];
    steps.extend(badge_fixture_steps(PageId::Integration));
    steps.extend(pick_agent("Claude Code"));
    steps.push(Step::ExpectState(Box::new(|studio, window, cx| {
        assert_eq!(
            integration_state(studio, cx).selected_agent.as_deref(),
            Some("Claude Code"),
            "行内动作场景固定 Claude Code 行集"
        );
        for ix in 0..2 {
            assert!(
                row_text(window, ix)
                    .expect("内置条目")
                    .starts_with(forge_agents::SKILLS[ix].0)
            );
            assert!(!skill_file(Scope::User, ix).exists());
            assert!(skill_file(Scope::Project, ix).is_file());
        }
    })));
    steps
}

fn expect_skill(user: bool, project: bool) -> Step {
    Step::ExpectState(Box::new(move |_, _, _| {
        assert_eq!(skill_file(Scope::User, 0).is_file(), user);
        assert_eq!(skill_file(Scope::Project, 0).is_file(), project);
    }))
}

fn single_actions() -> Scenario {
    let mut steps = action_fixture();
    steps.extend([
        click("项目级卸载", id("integration-row-0-project-cell-act")),
        settle_stable("撤销按钮就绪", "integration-undo-btn"),
        expect_skill(false, false),
        Step::Snapshot("project-undo"),
        click("即点撤销", id("integration-undo-btn")),
        settle_when("项目技能已恢复", |_, window, _| {
            skill_file(Scope::Project, 0).is_file()
                && !visible(window, "integration-undo-btn")
                && visible(window, "integration-row-0-project-cell-path")
        }),
        expect_skill(false, true),
        Step::Snapshot("project-restored"),
        click("用户级安装", id("integration-row-0-user-cell-act")),
        settle_stable("用户级落点就绪", "integration-row-0-user-cell-path"),
        expect_skill(true, true),
        click("用户级卸载", id("integration-row-0-user-cell-act")),
        settle_dialog_stable("高危操作二次确认", "single-confirm-body"),
        Step::ExpectState(Box::new(|_, window, _| {
            let body = text_under(window, "single-confirm-body");
            assert!(
                body.contains("用户级")
                    && body.contains("影响")
                    && body.contains(&skill_file(Scope::User, 0).display().to_string()),
                "{body}"
            );
        })),
        Step::Snapshot("user-uninstall-confirm"),
        click("取消卸载", id("cancel")),
        settle_when("取消后退出", |_, w, _| {
            !visible(w, "single-confirm-body")
        }),
        expect_skill(true, true),
        click("再次卸载", id("integration-row-0-user-cell-act")),
        settle_dialog_stable("确认卸载", "single-confirm-body"),
        click("执行卸载", id("ok")),
        settle_when("用户级已移除", |_, w, _| {
            !skill_file(Scope::User, 0).exists()
                && visible(w, "integration-row-0-user-cell-act")
                && !visible(w, "integration-row-0-user-cell-path")
        }),
        expect_skill(false, true),
        Step::Snapshot("user-uninstalled"),
    ]);
    scenario("integration-single-actions", steps)
}

fn batch_retry() -> Scenario {
    let mut steps = action_fixture();
    steps.extend([
        Step::Act {
            describe: "第二项技能目录被文件占用",
            action: Box::new(|_, _, _| {
                let path = skill_file(Scope::User, 1);
                let blocker = path.parent().expect("技能目录");
                std::fs::create_dir_all(blocker.parent().expect("父目录")).expect("创建技能根");
                std::fs::write(blocker, b"blocked").expect("占用目录");
            }),
        },
        click("选中首项", id("integration-row-0-check")),
        click("选中次项", id("integration-row-1-check")),
        click("批量安装", id("batch-install")),
        settle_dialog_stable("安装确认入场", "batch-confirm-ok"),
        Step::ExpectState(Box::new(|_, window, _| {
            assert!(text_under(window, "batch-confirm-summary").contains("将执行 2 项，跳过 0 项"));
        })),
        Step::Snapshot("batch-install-confirm"),
        click("执行批量安装", id("batch-confirm-ok")),
        settle_stable("失败重试入口就绪", "batch-retry"),
        settle_toasts_placed("常驻通知就绪"),
        Step::Snapshot("partial-failure"),
        settle_stable("通知重试入口就绪", "batch-retry-toast-btn"),
        expect_retry(),
        click("工具栏重试失败项", id("batch-retry")),
        settle_stable("再次失败后保留勾选", "batch-retry"),
        settle_stable("常驻通知重试入口就绪", "batch-retry-toast-btn"),
        expect_retry(),
        Step::Act {
            describe: "解除次项目录占用，标识首项",
            action: Box::new(|_, _, _| {
                std::fs::remove_file(skill_file(Scope::User, 1).parent().expect("技能目录"))
                    .expect("解除占用");
                std::fs::write(skill_file(Scope::User, 0), b"preserve").expect("记录首项");
            }),
        },
        click("常驻通知重试", id("batch-retry-toast-btn")),
        settle_when("仅失败行重试成功", |_, w, _| {
            skill_file(Scope::User, 1).is_file()
                && !visible(w, "batch-retry")
                && visible(w, "integration-row-1-user-cell-path")
        }),
        Step::ExpectState(Box::new(|_, _, _| {
            assert_eq!(
                std::fs::read(skill_file(Scope::User, 0)).expect("首项"),
                b"preserve"
            );
        })),
        Step::Snapshot("retry-success"),
        click("选中已装项", id("integration-row-1-check")),
        click("批量卸载", id("batch-uninstall")),
        settle_dialog_stable("卸载确认入场", "batch-confirm-ok"),
        Step::Snapshot("batch-uninstall-confirm"),
        click("执行批量卸载", id("batch-confirm-ok")),
        settle_when("卸载完成", |studio, _, cx| {
            !integration_state(studio, cx).busy && !skill_file(Scope::User, 1).exists()
        }),
        expect_skill(true, true),
        Step::Snapshot("batch-uninstalled"),
        clear_user_skills(),
    ]);
    scenario("integration-batch-retry", steps)
}

fn expect_retry() -> Step {
    Step::ExpectState(Box::new(|_, window, _| {
        assert!(skill_file(Scope::User, 0).is_file() && !skill_file(Scope::User, 1).exists());
        assert_eq!(
            window.find("integration-row-0-check").checked(),
            Some(false)
        );
        assert_eq!(window.find("integration-row-1-check").checked(), Some(true));
        assert!(row_text(window, 1).expect("失败行").contains("失败"));
        assert!(visible(window, "batch-retry-toast-btn") && visible(window, "batch-retry"));
    }))
}

fn overall_dialog(uninstall: bool) -> Scenario {
    let (name, title, button, action, label) = if uninstall {
        (
            "integration-multi-uninstall",
            "卸载全部托管项",
            "uninstall-from-agent",
            "confirm-uninstall",
            "执行卸载 (2)",
        )
    } else {
        (
            "integration-multi-install",
            "安装全部托管项",
            "install-to-agent",
            "confirm-install",
            "执行安装 (2)",
        )
    };
    let mut steps = badge_fixture_steps(PageId::Integration);
    steps.extend(pick_agent("Claude Code"));
    steps.extend([
        ready(),
        click("整体操作", id(button)),
        settle_dialog_stable("整体确认框入场", "overall-total"),
        click("同时选择 Codex", id("overall-agent-codex")),
        settle_when("确认按钮按勾选数计数", move |_, w, _| {
            w.find(action).label() == Some(label)
        }),
        Step::ExpectState(Box::new(move |_, w, _| {
            assert!(text_under(w, "overall-title").contains(title));
            let blocks = text_under(w, "overall-blocks");
            assert!(
                blocks.contains("CLAUDE.md") && blocks.contains("AGENTS.md"),
                "{blocks}"
            );
            for key in ["overall-agent-codex", "overall-agent-claude"] {
                assert_eq!(w.find(key).checked(), Some(true));
            }
            assert_eq!(w.find("overall-agent-agy").checked(), Some(false));
        })),
        Step::Snapshot("user-targets"),
        click("项目级", id("scope-choice-project")),
        settle_target_scope("项目级生效", Scope::Project),
        settle_when("项目级托管块说明更新", |_, w, _| {
            text_under(w, "overall-blocks").contains("不涉及指令托管块")
        }),
        Step::Snapshot("project-targets"),
        click("取消整体操作", id("dialog-cancel")),
        settle_when("关闭确认框", |studio, _, cx| {
            integration_state(studio, cx).pending.is_none()
        }),
    ]);
    scenario(name, steps)
}
fn open_install_dialog() -> Vec<Step> {
    vec![
        ready(),
        click("整体安装", id("install-to-agent")),
        Step::ExpectState(expect_dialog(true)),
        settle_dialog_stable("对话框入场收敛", "dialog-cancel"),
    ]
}

fn settle_run_done(describe: &'static str) -> Step {
    settle_when(describe, |studio, _, cx| {
        let state = integration_state(studio, cx);
        !state.busy && state.pending.is_none()
    })
}

fn settle_target_scope(describe: &'static str, scope: Scope) -> Step {
    settle_when(describe, move |studio, _, cx| {
        integration_state(studio, cx)
            .target
            .as_ref()
            .is_some_and(|target| target.scope == scope)
    })
}

fn choose_project_scope() -> Vec<Step> {
    vec![
        click("落点单选切到项目级", id("scope-choice-project")),
        settle_target_scope("落点切到项目级", Scope::Project),
    ]
}

fn confirm_and_settle(
    describe: &'static str,
    button_id: &'static str,
    control: &'static str,
) -> Vec<Step> {
    vec![click(control, id(button_id)), settle_run_done(describe)]
}

/// 安装成功（项目级，多 Agent）：每 Agent 一条 toast、堆叠互不遮挡、
/// 每 Agent 至多一条（条数恰等于安装次数）。
fn install_toasts_stacked_scenario() -> Scenario {
    let mut steps = badge_fixture_steps(PageId::Integration);
    steps.push(settle_stable("集成页挂载收敛", "install-to-agent"));
    steps.extend(pick_agent("Codex"));
    steps.extend(open_install_dialog());
    steps.extend(choose_project_scope());
    steps.extend(confirm_and_settle(
        "Codex 项目级安装回流",
        "confirm-install",
        "执行安装",
    ));
    steps.push(settle_toasts("Codex toast 到场", 1));
    steps.extend(pick_agent("Antigravity"));
    steps.extend(open_install_dialog());
    steps.extend(choose_project_scope());
    steps.extend(confirm_and_settle(
        "Antigravity 项目级安装回流",
        "confirm-install",
        "执行安装",
    ));
    steps.extend([
        settle_toasts("两条 toast 堆叠到场", 2),
        expect_toast_count("一次安装每 Agent 恰一条 toast", 2),
        settle_toasts_placed("toast 堆叠入场收敛"),
        hover_toast_stack("悬停展开 toast 栈"),
        settle_toasts_placed("toast 栈展开收敛"),
        expect_toasts_disjoint("多条 toast 堆叠互不遮挡"),
        expect_no_report_line("run-report", "集成页安装后"),
        Step::Snapshot("integration-install-toasts-stacked"),
    ]);
    scenario("integration-install-toasts-stacked", steps)
}

/// 切页不丢：发起安装后立即切到别的页面，安装完成时 toast 仍然弹出
/// （场景窗口全新、此前零 toast，settle 到场的那条即本次安装的 toast）。
fn toast_page_switch_scenario() -> Scenario {
    let mut steps = badge_fixture_steps(PageId::Integration);
    steps.push(settle_stable("集成页挂载收敛", "install-to-agent"));
    steps.extend(pick_agent("Claude Code"));
    steps.extend(open_install_dialog());
    steps.extend(choose_project_scope());
    steps.push(click("执行安装", id("confirm-install")));
    steps.extend(click_sidebar(PageId::Skills));
    steps.extend([
        settle_when("发起安装后已切到技能页", |studio, _, _| {
            studio.current_page() == PageId::Skills
        }),
        settle_toasts("安装完成 toast 在切页后到场", 1),
        expect_toast_count("切页不丢：toast 挂窗口不挂页面", 1),
        Step::Snapshot("integration-toast-page-switch"),
    ]);
    scenario("integration-toast-page-switch", steps)
}

/// 含失败：Claude Code 项目技能落点被 sabotage → 失败 toast 在场；
/// 随后 Antigravity 安装成功 toast 与失败 toast 同屏共存。
fn failure_and_success_toasts_scenario() -> Scenario {
    let sabotage = catalog::forge_home()
        .join("project-fail")
        .join(".claude")
        .join("skills");
    let sabotage_seed = sabotage.clone();
    let mut steps = vec![Step::Act {
        describe: "预置失败夹具项目并把 Claude Code 项目技能落点 sabotage 成文件",
        action: Box::new(move |_, _, _| {
            seed_extra_project(
                FAIL_PROJ_KEY,
                "toast-fail-proj",
                "toast 失败夹具项目",
                "project-fail",
            );
            std::fs::create_dir_all(sabotage_seed.parent().expect("有父目录"))
                .expect("创建 .claude 目录");
            std::fs::write(&sabotage_seed, "占位").expect("预置落点 sabotage 文件");
        }),
    }];
    steps.push(reload_studio());
    steps.push(settle_when(
        "项目清单收敛（含失败夹具项目）",
        move |studio, _, _| studio.projects().iter().any(|row| row.key == FAIL_PROJ_KEY),
    ));
    steps.extend(select_project_steps(
        "proj-row-walk-toast-fail",
        FAIL_PROJ_KEY,
    ));
    steps.extend(click_sidebar(PageId::Integration));
    steps.push(settle_stable("集成页挂载收敛", "install-to-agent"));
    steps.extend(pick_agent("Claude Code"));
    steps.extend(open_install_dialog());
    steps.extend(choose_project_scope());
    steps.extend(confirm_and_settle(
        "Claude Code 安装失败回流",
        "confirm-install",
        "执行安装",
    ));
    steps.push(settle_toasts("失败 toast 到场", 1));
    steps.push(Step::Act {
        describe: "移除 sabotage 文件",
        action: Box::new(move |_, _, _| {
            std::fs::remove_file(&sabotage).expect("移除 sabotage 文件");
        }),
    });
    steps.extend(pick_agent("Antigravity"));
    steps.extend(open_install_dialog());
    steps.extend(choose_project_scope());
    steps.extend(confirm_and_settle(
        "Antigravity 安装回流",
        "confirm-install",
        "执行安装",
    ));
    steps.extend([
        settle_toasts("失败与成功 toast 同屏", 2),
        expect_toast_count("失败不影响其余成功 toast", 2),
        settle_toasts_placed("失败与成功 toast 入场收敛"),
        hover_toast_stack("悬停展开 toast 栈"),
        settle_toasts_placed("toast 栈展开收敛"),
        expect_toasts_disjoint("失败与成功 toast 堆叠互不遮挡"),
        Step::Snapshot("integration-install-failure-toast"),
        Step::Act {
            describe: "落盘核对：Antigravity 落点已写入、Claude Code 技能落点缺席",
            action: Box::new(move |_, _, _| {
                let root = catalog::forge_home().join("project-fail");
                assert!(
                    root.join(".agents").is_dir(),
                    "Antigravity 项目落点应已写入"
                );
                assert!(
                    !root.join(".claude").join("skills").is_dir(),
                    "Claude Code 技能落点不应被创建"
                );
            }),
        },
    ]);
    scenario("integration-install-failure-toast", steps)
}

fn unlock_skill_file() {
    *HELD_LOCK.lock().expect("锁槽") = None;
    #[cfg(not(windows))]
    {
        let dir = locked_skill_file()
            .parent()
            .expect("有父目录")
            .to_path_buf();
        let mut perm = std::fs::metadata(&dir)
            .expect("取父目录元数据")
            .permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            perm.set_mode(perm.mode() | 0o200);
        }
        #[cfg(not(unix))]
        perm.set_readonly(false);
        std::fs::set_permissions(&dir, perm).expect("恢复父目录权限");
    }
}

/// 卸载失败/成功：锁住落点文件制造卸载失败 toast，解除后重试得到成功 toast。
fn uninstall_toasts_scenario() -> Scenario {
    let mut steps = badge_fixture_steps(PageId::Integration);
    steps.push(Step::Act {
        describe: "夹具补装 Antigravity 项目级（生产写径）",
        action: Box::new(|_, _, _| fixture_agent_install(Agent::Antigravity, Scope::Project)),
    });
    steps.push(settle_stable("集成页挂载收敛", "install-to-agent"));
    steps.extend(pick_agent("Antigravity"));
    steps.push(Step::Act {
        describe: "锁住技能落点文件制造卸载失败",
        action: Box::new(|_, _, _| {
            let path = locked_skill_file();
            assert!(path.is_file(), "落点文件应已在场：{path:?}");
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt as _;
                let file = std::fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(&path)
                    .expect("独占打开落点文件");
                *HELD_LOCK.lock().expect("锁槽") = Some(file);
            }
            #[cfg(not(windows))]
            {
                let dir = path.parent().expect("有父目录");
                let mut perm = std::fs::metadata(dir)
                    .expect("取父目录元数据")
                    .permissions();
                perm.set_readonly(true);
                std::fs::set_permissions(dir, perm).expect("收紧父目录权限");
            }
        }),
    });
    steps.extend([
        ready(),
        click("从此 Agent 卸载", id("uninstall-from-agent")),
        Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
            assert_eq!(
                integration_state(studio, cx).pending,
                Some(RunAction::Uninstall)
            );
        })),
        settle_dialog_stable("卸载对话框入场收敛", "dialog-cancel"),
        click("卸载落点单选切到项目级", id("scope-choice-project")),
        settle_target_scope("卸载落点项目级", Scope::Project),
        click("执行卸载", id("confirm-uninstall")),
        settle_run_done("卸载失败回流"),
        settle_toasts("卸载失败 toast 到场", 1),
    ]);
    steps.push(Step::Act {
        describe: "解除落点锁定",
        action: Box::new(|_, _, _| unlock_skill_file()),
    });
    steps.extend([
        Step::Act {
            describe: "失败 toast 收场：读通知注册表后经公开清场入口解除遮挡",
            action: Box::new(|_, window, cx| {
                let registered = window.notifications(cx).len();
                let visible = visible_toasts(window).len();
                assert_eq!(
                    registered, visible,
                    "卸载失败 toast 注册表应与在场 toast 一致（自动隐藏由产品侧定时器承担）"
                );
                window.clear_notifications(cx);
            }),
        },
        settle_when("toast 清场后不在场", |_, window, _| {
            visible_toasts(window).is_empty()
        }),
        ready(),
        click("从此 Agent 卸载（重试）", id("uninstall-from-agent")),
        Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
            let pending = integration_state(studio, cx).pending;
            assert_eq!(pending, Some(RunAction::Uninstall));
        })),
        settle_dialog_stable("重试卸载对话框入场收敛", "dialog-cancel"),
        click("重试卸载落点单选切到项目级", id("scope-choice-project")),
        settle_target_scope("重试卸载落点项目级", Scope::Project),
        click("执行卸载（重试）", id("confirm-uninstall")),
        settle_run_done("卸载成功回流"),
        settle_toasts("卸载成功 toast 到场", 1),
        Step::Act {
            describe: "落点文件已移除",
            action: Box::new(|_, _, _| {
                assert!(
                    !locked_skill_file().exists(),
                    "卸载成功后落点文件应已移除：{:?}",
                    locked_skill_file()
                );
            }),
        },
        expect_no_report_line("run-report", "集成页卸载后"),
        Step::Snapshot("integration-uninstall-toasts"),
    ]);
    scenario("integration-uninstall-toasts", steps)
}

/// toast 跳转：用户级安装 toast 点击不跳转（负分支）；项目级安装进非当前项目
/// 的 toast 点击后切项目、落发起页、口径停在项目级。
fn toast_jump_scenario() -> Scenario {
    let mut steps = vec![Step::Act {
        describe: "预置跳转目标项目",
        action: Box::new(|_, _, _| {
            seed_extra_project(
                JUMP_PROJ_KEY,
                "toast-jump-proj",
                "toast 跳转项目",
                "project-jump",
            );
        }),
    }];
    steps.extend(badge_fixture_steps(PageId::Integration));
    steps.push(settle_stable("集成页挂载收敛", "install-to-agent"));
    steps.extend(pick_agent("Antigravity"));
    // 正分支先做（场景窗口全新、此前零 toast）：项目级安装进非当前项目，
    // 跳转 toast 唯一在场，点击后断三项壳状态。
    steps.extend(open_install_dialog());
    steps.extend(choose_project_scope());
    // 下拉选项 = 壳项目清单全量；全量跑下清单被批内其他场景项目撑大，固定
    // 目标键是否出窗随批内清单规模漂移，弹层游标键盘与滚轮不可路由——锚定
    // 「非当前落点项目」的第一渲染行点击（行点击即提交），点中键动态断言。
    steps.push(settle_stable(
        "项目下拉触发器入场收敛",
        "integration-project-select",
    ));
    steps.extend(super::support::select_open(
        "integration-project-select",
        "项目下拉弹层在触发器下方打开",
        super::support::popup_rows_below_trigger("integration-project-select"),
    ));
    let picked = std::rc::Rc::new(std::cell::RefCell::new(None::<String>));
    let (pick_steps, _) = super::support::select_pick_other(
        |label| label.contains("徽标口径走查项目") || label.ends_with(" · "),
        "落点项目切到跳转目标",
        {
            let picked = std::rc::Rc::clone(&picked);
            move |studio, cx| {
                let key = integration_state(studio, cx)
                    .target
                    .as_ref()
                    .and_then(|target| target.project_key.clone());
                match key {
                    Some(key) if key != BADGE_PROJ_KEY => {
                        *picked.borrow_mut() = Some(key);
                        true
                    }
                    _ => false,
                }
            }
        },
    );
    steps.extend(pick_steps);
    steps.extend([
        click("执行安装（跳转目标）", id("confirm-install")),
        settle_run_done("跳转目标安装回流"),
        settle_toasts("跳转 toast 到场", 1),
        settle_toasts_placed("跳转 toast 入场收敛"),
        expect_toast_count("跳转 toast 唯一在场", 1),
        Step::ExpectState(Box::new(|studio: &Studio, _: &Window, _: &App| {
            assert_eq!(
                studio.project_key(),
                Some(BADGE_PROJ_KEY),
                "点击前当前项目仍为发起项目"
            );
        })),
        click_toast(0, "点击跳转 toast"),
        settle_when("toast 跳转收敛（项目已切）", {
            let picked = std::rc::Rc::clone(&picked);
            move |studio, _, _| {
                studio
                    .project_key()
                    .is_some_and(|key| picked.borrow().as_deref() == Some(key))
            }
        }),
        Step::ExpectState({
            let picked = std::rc::Rc::clone(&picked);
            Box::new(move |studio: &Studio, _: &Window, _: &App| {
                assert_ne!(
                    studio.project_key(),
                    Some(BADGE_PROJ_KEY),
                    "点击跳转 toast 后应离开发起项目"
                );
                assert_eq!(
                    studio.project_key(),
                    picked.borrow().as_deref(),
                    "点击跳转 toast 后当前项目为所选项目"
                );
                assert_eq!(
                    studio.current_page(),
                    PageId::Integration,
                    "点击跳转 toast 后当前页为发起页"
                );
            })
        }),
        Step::Snapshot("integration-toast-jump"),
    ]);
    steps.extend(toast_no_jump_steps(picked));
    scenario("integration-toast-jump", steps)
}

/// 负分支：跳转落定后用户级安装 toast 不携带切换提示——点击后项目、页面均不变。
fn toast_no_jump_steps(landed: std::rc::Rc<std::cell::RefCell<Option<String>>>) -> Vec<Step> {
    let mut steps = open_install_dialog();
    steps.extend([
        click("落点单选切到用户级", id("scope-choice-user")),
        settle_target_scope("落点用户级", Scope::User),
        click("执行安装（用户级）", id("confirm-install")),
        settle_run_done("用户级安装回流"),
        settle_when(
            "历史 toast 消散、仅剩用户级 toast",
            |_, window, _| visible_toasts(window).len() == 1,
        ),
        settle_toasts_placed("用户级 toast 入场收敛"),
        click_toast(0, "点击用户级 toast（应无跳转）"),
        Step::ExpectState(Box::new(move |studio: &Studio, _: &Window, _: &App| {
            assert_eq!(
                studio.project_key(),
                landed.borrow().as_deref(),
                "用户级 toast 点击后当前项目不变"
            );
            assert_eq!(studio.current_page(), PageId::Integration);
        })),
        Step::Snapshot("integration-toast-user-no-jump"),
    ]);
    steps
}

// ===== Forge CLI 发现走查（ui-usage §7 ⑤–⑦）=====

fn viewport_1280_steps() -> Vec<Step> {
    vec![
        Step::Resize { size: CLI_VIEWPORT },
        Step::ExpectState(expect_viewport(CLI_VIEWPORT)),
    ]
}

fn find_placeholder_row(window: &Window) -> Option<usize> {
    (0..8).find(|ix| {
        window
            .try_find(SharedString::from(format!(
                "integration-row-{ix}-placeholder"
            )))
            .is_some_and(|el| el.visible())
    })
}

/// ⑤⑥：解析不到 Forge CLI 时页头下横幅 + 「去设置」落到设置页首屏，再回集成页。
fn no_cli_banner_scenario() -> Scenario {
    let row = std::rc::Rc::new(std::cell::Cell::new(None));
    let row_read = std::rc::Rc::clone(&row);
    let mut steps = viewport_1280_steps();
    steps.push(Step::Act {
        describe: "预置不可执行的已保存路径，Forge CLI 定位为未找到",
        action: Box::new(|_, _, _| store_saved_path(Some(&plain_cli()))),
    });
    steps.extend(click_sidebar(PageId::Integration));
    steps.extend([
        ready(),
        settle_when("无 CLI 横幅出现", |_, window, _| {
            visible(window, "integration-no-forge-cli")
        }),
        Step::ExpectState(Box::new(|studio, window, cx| {
            expect_integration_selected(studio, window, cx);
            let banner = window
                .find(ElementId::from("integration-no-forge-cli"))
                .bounds();
            let picker = window
                .find(ElementId::from("integration-agent-picker"))
                .bounds();
            assert!(
                banner.origin.y >= picker.bottom(),
                "横幅应紧贴页头之下：banner={banner:?} picker={picker:?}"
            );
            assert_eq!(
                text_under(window, "integration-no-forge-cli-text"),
                CLI_MISSING_BANNER,
                "横幅文案"
            );
            let go = window
                .find(ElementId::from("integration-go-settings"))
                .bounds();
            assert!(
                go.origin.x >= banner.origin.x
                    && go.right() <= banner.right()
                    && go.origin.y >= banner.origin.y
                    && go.bottom() <= banner.bottom(),
                "「去设置」应落在横幅内：go={go:?} banner={banner:?}"
            );
            assert_eq!(
                window
                    .find(ElementId::from("integration-go-settings"))
                    .label(),
                Some("去设置")
            );
            let text = page_text(window);
            assert_eq!(
                text.matches("未找到 Forge CLI").count(),
                1,
                "工具栏不得重复灰字：{text}"
            );
        })),
        Step::Snapshot("banner"),
        click("搜索条目", id("integration-search-input")),
        Step::Keystrokes { text: "m c p" },
        settle_when("命令摘要以占位呈现", move |_, window, _| {
            let found = find_placeholder_row(window);
            row_read.set(found);
            found.is_some()
        }),
        Step::ExpectState(Box::new(move |_, window, _| {
            let ix = row.get().expect("占位行");
            let text = row_text(window, ix).expect("占位行文本");
            assert!(
                text.contains("<Forge CLI 路径>"),
                "行内命令摘要应为占位：{text}"
            );
        })),
        Step::Snapshot("placeholder"),
    ]);
    steps.extend(no_cli_settings_landing_steps());
    scenario("integration-no-cli-banner", steps)
}

fn no_cli_settings_landing_steps() -> Vec<Step> {
    let mut steps = vec![
        click("去设置", id("integration-go-settings")),
        settle_when("落到设置页首屏", |studio, window, _| {
            studio.current_page() == PageId::Settings
                && visible(window, "settings-forge-cli-effective")
                && window
                    .find(ElementId::from("settings-forge-cli-effective"))
                    .bounds()
                    .bottom()
                    <= window.viewport_size().height
        }),
        Step::ExpectState(Box::new(|studio, window, cx| {
            assert_eq!(studio.current_page(), PageId::Settings);
            let page = page_of(studio, PageId::Settings)
                .downcast::<forge_ui::pages::settings::SettingsPage>()
                .unwrap_or_else(|_| panic!("落地页应为设置页"));
            assert_eq!(
                page.read(cx).effective_path_label(),
                "当前生效：未找到",
                "落地页应显示当前生效为未找到"
            );
            assert!(!visible(window, "settings-forge-cli-path-error"));
            let input = window
                .find(ElementId::from("settings-forge-cli-path"))
                .bounds();
            assert!(
                input.bottom() <= window.viewport_size().height,
                "设置页首屏应含 Forge CLI 输入框"
            );
        })),
        Step::Snapshot("landed-settings"),
    ];
    steps.extend(click_sidebar(PageId::Integration));
    steps.push(settle_when(
        "回集成页横幅仍在",
        |studio, window, _| {
            studio.current_page() == PageId::Integration
                && visible(window, "integration-no-forge-cli")
        },
    ));
    steps
}

/// ⑦：MCP 登记内容过期时用户级格「待更新」琥珀 + 「更新」。
fn mcp_stale_scenario() -> Scenario {
    let row = std::rc::Rc::new(std::cell::Cell::new(None));
    let row_read = std::rc::Rc::clone(&row);
    let mut steps = viewport_1280_steps();
    steps.push(Step::Act {
        describe: "预置替身 CLI 与 Codex 过期的 forge 登记",
        action: Box::new(|_, _, _| seed_stale_mcp()),
    });
    steps.extend(click_sidebar(PageId::Integration));
    steps.push(ready());
    steps.extend(pick_agent("Codex"));
    steps.extend([
        click("搜索条目", id("integration-search-input")),
        Step::Keystrokes { text: "m c p" },
        settle_when("MCP 行可见", move |_, window, _| {
            let found = (0..8).find(|ix| {
                row_text(window, *ix)
                    .is_some_and(|text| text.contains("MCP") && text.contains("forge"))
            });
            row_read.set(found);
            found.is_some()
        }),
        Step::ExpectState(Box::new(move |_, window, _| {
            let ix = row.get().expect("MCP 行");
            let tag = window
                .try_find(ElementId::from("tag-待更新"))
                .filter(gpui_kit::test::ElementSnapshot::visible)
                .unwrap_or_else(|| {
                    panic!(
                        "MCP 行应显示「待更新」：{}",
                        row_text(window, ix).unwrap_or_default()
                    )
                });
            let entry = window
                .find(ElementId::from(SharedString::from(format!(
                    "integration-row-{ix}-entry"
                ))))
                .bounds();
            assert!(
                tag.bounds().bottom() <= entry.bottom() + px(24.)
                    && tag.bounds().origin.y >= entry.origin.y - px(24.),
                "「待更新」应在 MCP 行内：tag={:?} entry={entry:?}",
                tag.bounds()
            );
            let act = window.find(ElementId::from(SharedString::from(format!(
                "integration-row-{ix}-user-cell-act"
            ))));
            assert!(
                act.visible() && act.label() == Some("更新"),
                "用户级操作应为「更新」，实际 {:?}",
                act.label()
            );
        })),
        Step::Snapshot("stale"),
    ]);
    scenario("integration-mcp-stale", steps)
}

fn external_config_scenario() -> Scenario {
    let mut steps = vec![Step::Act {
        describe: "预置外部 Codex Hook 与 MCP",
        action: Box::new(|_, _, _| {
            let home = catalog::forge_home();
            let hooks = Agent::Codex
                .definition()
                .install
                .user
                .hooks_file
                .resolve(&home);
            std::fs::create_dir_all(hooks.parent().expect("Hook 父目录")).expect("创建目录");
            std::fs::write(
                hooks,
                r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo ext-hook"}]}]}}"#,
            )
            .expect("写入外部 Hook");
            std::fs::write(
                home.join(".codex/config.toml"),
                "[mcp_servers.ext_srv]\ncommand = \"npx\"\nargs = [\"-y\", \"srv\"]\n",
            )
            .expect("写入外部 MCP");
        }),
    }];
    steps.extend(click_sidebar(PageId::Integration));
    steps.extend(pick_agent("Codex"));
    steps.extend([
        click("搜索外部条目", id("integration-search-input")),
        Step::Keystrokes { text: "e x t" },
        Step::Snapshot("filtered-rows"),
        settle_when("外部 Hook 与 MCP 入表", |_, window, _| {
            (0..2).all(|index| row_text(window, index).is_some_and(|text| text.contains("外部")))
        }),
        Step::ExpectState(expect_viewport(size(px(1280.), px(840.)))),
        Step::ExpectState(Box::new(|_, window, _| {
            let rows = [
                row_text(window, 0).expect("外部首行"),
                row_text(window, 1).expect("外部次行"),
            ];
            assert!(
                rows.iter()
                    .any(|text| text == "Stop|Hook · 外部 · echo ext-hook"),
                "{rows:?}"
            );
            assert!(
                rows.iter().any(|text| text == "ext_srv|MCP · 外部 · npx"),
                "{rows:?}"
            );
            for index in 0..2 {
                assert!(
                    window
                        .try_find(ElementId::from(SharedString::from(format!("goto-{index}"))))
                        .is_none(),
                    "外部行无查看入口"
                );
            }
        })),
    ]);
    Scenario {
        name: "parity-external-config",
        size: size(px(1280.), px(840.)),
        steps,
        ignored: true,
    }
}

fn clear_pi_dirs() -> Step {
    Step::Act {
        describe: "清理隔离目录中的 Pi 产物",
        action: Box::new(|_, _, _| {
            let home = catalog::forge_home();
            for dir in [home.join(".pi"), home.join("project").join(".pi")] {
                if dir.exists() {
                    std::fs::remove_dir_all(&dir).expect("清理 Pi 目录");
                }
            }
        }),
    }
}

fn mcp_page_dual_scope_steps(
    agent: Agent,
    expected_format: &'static str,
    snapshot_name: &'static str,
) -> Vec<Step> {
    let display_name = agent.definition().identity.display_name;
    let ix = agent_card_ix(display_name);
    let expected_selected = format!("selected: Some(\"{display_name}\")");
    let mut steps = click_sidebar(PageId::Mcp);
    steps.extend([
        click("打开 MCP Agent 选择器", id("mcp-agent-picker")),
        settle_when(
            "MCP 下拉目标 Agent 选项可见",
            move |_, window, _| select_row_visible(window, 0, ix),
        ),
        click("MCP 页选择目标 Agent", Anchor::By(select_row(0, ix))),
        settle_when(
            "MCP 页选中目标 Agent 且正本卡收敛",
            move |studio, window, cx| {
                let selected = page_of(studio, PageId::Mcp)
                    .downcast::<forge_ui::mcp_page::McpPage>()
                    .is_ok_and(|p| format!("{:?}", p.read(cx)).contains(&expected_selected));
                !select_row_visible(window, 0, ix)
                    && selected
                    && visible(window, "mcp-card")
                    && visible(window, "mcp-copy-snippet")
                    && visible(window, "tag-项目级 · 已登记")
            },
        ),
        Step::ExpectState(Box::new(move |_, window, _| {
            assert_eq!(
                forge_ui::mcp_page::format_label(agent.definition().install.user.mcp.format),
                expected_format
            );
            assert!(
                visible(window, "tag-用户级 · 未登记")
                    && visible(window, "tag-项目级 · 已登记")
                    && visible(window, "mcp-copy-snippet"),
                "MCP 页应展示 {display_name} 的用户级未登记、项目级已登记与配置片段"
            );
        })),
        Step::Snapshot(snapshot_name),
    ]);
    steps
}

fn pi_dual_scope_scenario() -> Scenario {
    let mut steps = vec![
        Step::Resize { size: CLI_VIEWPORT },
        Step::ExpectState(expect_viewport(CLI_VIEWPORT)),
        clear_pi_dirs(),
    ];
    steps.extend(badge_fixture_steps(PageId::Integration));
    steps.extend(pick_agent("Pi"));
    steps.extend(open_install_dialog());
    steps.extend([
        Step::ExpectState(Box::new(|_, window, _| {
            let blocks = text_under(window, "overall-blocks");
            assert!(
                blocks.contains("AGENTS.md"),
                "用户级默认应提示 AGENTS.md 托管块，实际：{blocks}"
            );
        })),
        Step::Snapshot("pi-user-dialog"),
    ]);
    steps.extend(choose_project_scope());
    steps.push(settle_when(
        "项目级托管块说明更新",
        |_, window, _| text_under(window, "overall-blocks").contains("不涉及指令托管块"),
    ));
    steps.extend(confirm_and_settle(
        "Pi 项目级安装回流",
        "confirm-install",
        "执行安装",
    ));
    steps.extend([
        settle_toasts("Pi 项目级安装 toast 到场", 1),
        Step::ExpectState(Box::new(|_, _, _| {
            let home = catalog::forge_home();
            let project_pi = home.join("project").join(".pi");
            let mcp_json = project_pi.join("mcp.json");
            let forge_ts = project_pi.join("extensions").join("forge.ts");
            assert!(mcp_json.is_file(), "项目级 .pi/mcp.json 应已落盘");
            assert!(
                forge_ts.is_file(),
                "项目级 .pi/extensions/forge.ts 应已落盘"
            );
            assert!(
                !project_pi.join("AGENTS.md").exists(),
                "项目级不应创建 .pi/AGENTS.md"
            );
            assert!(
                !home
                    .join(".pi")
                    .join("agent")
                    .join("extensions")
                    .join("forge.ts")
                    .exists(),
                "用户级 forge.ts 不应被写入"
            );
            let mcp_raw = std::fs::read_to_string(&mcp_json).expect("读取 .pi/mcp.json");
            let mcp_val: serde_json::Value =
                serde_json::from_str(&mcp_raw).expect("解析 .pi/mcp.json");
            assert_eq!(
                mcp_val["mcpServers"]["forge"]["exposure"].as_str(),
                Some("direct"),
                "Pi mcp.json 应包含 exposure: direct"
            );
        })),
        Step::Snapshot("pi-project-installed"),
    ]);
    steps.extend(mcp_page_dual_scope_steps(
        Agent::Pi,
        "JSON 条目（直连暴露）",
        "pi-mcp-direct-label",
    ));
    steps.push(clear_pi_dirs());
    scenario("integration-pi-dual-scope", steps)
}

fn clear_opencode_dirs() -> Step {
    Step::Act {
        describe: "清理隔离目录中的 OpenCode 产物",
        action: Box::new(|_, _, _| {
            let home = catalog::forge_home();
            for dir in [
                home.join(".config").join("opencode"),
                home.join("project").join(".opencode"),
            ] {
                if dir.exists() {
                    std::fs::remove_dir_all(&dir).expect("清理 OpenCode 目录");
                }
            }
        }),
    }
}

fn opencode_dual_scope_scenario() -> Scenario {
    assert_eq!(
        agent_card_ix("OpenCode"),
        4,
        "OpenCode 应排在 AGENT_PICKER_ORDER 第 5 位"
    );
    let mut steps = vec![
        Step::Resize { size: CLI_VIEWPORT },
        Step::ExpectState(expect_viewport(CLI_VIEWPORT)),
        clear_opencode_dirs(),
    ];
    steps.extend(badge_fixture_steps(PageId::Integration));
    steps.extend(pick_agent("OpenCode"));
    steps.extend(open_install_dialog());
    steps.extend([
        Step::ExpectState(Box::new(|_, window, _| {
            let blocks = text_under(window, "overall-blocks");
            assert!(
                blocks.contains("AGENTS.md"),
                "用户级默认应提示 AGENTS.md 托管块，实际：{blocks}"
            );
        })),
        Step::Snapshot("opencode-user-dialog"),
    ]);
    steps.extend(choose_project_scope());
    steps.push(settle_when(
        "项目级托管块说明更新",
        |_, window, _| text_under(window, "overall-blocks").contains("不涉及指令托管块"),
    ));
    steps.extend(confirm_and_settle(
        "OpenCode 项目级安装回流",
        "confirm-install",
        "执行安装",
    ));
    steps.extend([
        settle_toasts("OpenCode 项目级安装 toast 到场", 1),
        Step::ExpectState(Box::new(|_, _, _| {
            let home = catalog::forge_home();
            let project_opencode = home.join("project").join(".opencode");
            let mcp_json = project_opencode.join("opencode.json");
            let forge_ts = project_opencode.join("plugins").join("forge.ts");
            assert!(
                mcp_json.is_file(),
                "项目级 .opencode/opencode.json 应已落盘"
            );
            assert!(
                forge_ts.is_file(),
                "项目级 .opencode/plugins/forge.ts 应已落盘"
            );
            assert!(
                !project_opencode.join("AGENTS.md").exists(),
                "项目级不应创建 .opencode/AGENTS.md"
            );
            assert!(
                !home
                    .join(".config")
                    .join("opencode")
                    .join("plugins")
                    .join("forge.ts")
                    .exists(),
                "用户级 forge.ts 不应被写入"
            );
            let mcp_raw = std::fs::read_to_string(&mcp_json).expect("读取 .opencode/opencode.json");
            let mcp_val: serde_json::Value =
                serde_json::from_str(&mcp_raw).expect("解析 .opencode/opencode.json");
            assert_eq!(
                mcp_val["mcp"]["forge"]["type"].as_str(),
                Some("local"),
                "OpenCode opencode.json 应包含 mcp.forge.type = local"
            );
            let cmd = mcp_val["mcp"]["forge"]["command"]
                .as_array()
                .expect("OpenCode mcp.forge.command 应为数组");
            assert_eq!(cmd.len(), 2, "OpenCode command 应为 2 元数组");
            assert_eq!(cmd[1].as_str(), Some("mcp"));
            assert!(
                mcp_val["mcp"]["forge"]["environment"]["FORGE_HOME"].is_null(),
                "OpenCode 配置不应写死 environment.FORGE_HOME"
            );
        })),
        Step::Snapshot("opencode-project-installed"),
    ]);
    steps.extend(mcp_page_dual_scope_steps(
        Agent::OpenCode,
        "OpenCode JSON",
        "opencode-mcp-label",
    ));
    steps.push(clear_opencode_dirs());
    scenario("integration-opencode-dual-scope", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    let mut table = scenario(
        "integration-table-narrow-wide",
        vec![
            ready(),
            Step::ExpectState(Box::new(expect_integration_selected)),
            Step::Resize {
                size: size(px(1492.), px(880.)),
            },
            Step::ExpectState(expect_viewport(size(px(1492.), px(880.)))),
            settle_stable("窄窗就绪", "goto-0"),
            Step::ExpectState(Box::new(expect_columns)),
            Step::Snapshot("table-narrow"),
            Step::Resize {
                size: size(px(1560.), px(880.)),
            },
            Step::ExpectState(expect_viewport(size(px(1560.), px(880.)))),
            settle_stable("宽窗就绪", "goto-0"),
            Step::ExpectState(Box::new(expect_columns)),
            Step::Snapshot("table-wide"),
        ],
    );
    table
        .steps
        .splice(0..0, badge_fixture_steps(PageId::Integration));
    let dialog = scenario(
        "integration-install-dialog-cancel",
        vec![
            ready(),
            click("整体安装", id("install-to-agent")),
            Step::ExpectState(expect_dialog(true)),
            settle_dialog_stable("对话框入场收敛", "dialog-cancel"),
            click("对话框取消", id("dialog-cancel")),
            settle_when("对话框关闭", |studio, _, cx| {
                integration_state(studio, cx).pending.is_none()
            }),
            Step::ExpectState(expect_dialog(false)),
            Step::Snapshot("install-dialog-cancelled"),
        ],
    );
    let scope_choice = scenario(
        "integration-install-scope-choice",
        vec![
            ready(),
            click("整体安装", id("install-to-agent")),
            Step::ExpectState(expect_dialog(true)),
            settle_dialog_stable("对话框入场收敛", "dialog-cancel"),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                for anchor in [
                    "scope-choice-row",
                    "scope-choice-user",
                    "scope-choice-project",
                ] {
                    assert!(
                        window
                            .try_find(ElementId::from(anchor))
                            .is_some_and(|el| el.visible()),
                        "Agent 集成页安装对话框落点单选锚 {anchor} 应在场且可见"
                    );
                }
            })),
            Step::Snapshot("integration-install-scope-choice"),
            click("对话框取消", id("dialog-cancel")),
            settle_when("对话框关闭", |studio, _, cx| {
                integration_state(studio, cx).pending.is_none()
            }),
            Step::ExpectState(expect_dialog(false)),
        ],
    );
    scenarios_on(PageId::Integration, vec![dialog, scope_choice])
        .into_iter()
        .chain([
            table,
            fingerprint(true),
            fingerprint(false),
            single_actions(),
            batch_retry(),
            overall_dialog(false),
            overall_dialog(true),
            install_toasts_stacked_scenario(),
            failure_and_success_toasts_scenario(),
            uninstall_toasts_scenario(),
            toast_page_switch_scenario(),
            toast_jump_scenario(),
            no_cli_banner_scenario(),
            external_config_scenario(),
            mcp_stale_scenario(),
            pi_dual_scope_scenario(),
            opencode_dual_scope_scenario(),
        ])
        .collect()
}
