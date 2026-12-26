//! Agent 集成页走查：卡片选中、运行状态与 toast 通知、跳转。

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use forge_agents::install::{InstallRequest, run as install_run};
use forge_agents::{Agent, CapabilityKind, Scope};
use forge_compose::open_forge_db;
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use forge_ui::catalog;
use forge_ui::integration_page::RunAction;
use forge_ui::pages::ViewScope;
use forge_ui::pages::PageId;
use forge_ui::Studio;
use gpui_kit::component::WindowExt as _;
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{
    App, ElementId, SharedString, Window, px, size,
};

use super::skills::{BADGE_PROJ_KEY, badge_fixture_steps};
use super::support::{
    agent_card_ix,
    click_sidebar,
    click_toast,
    expect_dialog,
    expect_no_report_line,
    expect_toast_count,
    expect_toasts_disjoint,
    expect_viewport,
    integration_state,
    reload_studio,
    scenario,
    scenarios_on,
    select_project_steps,
    settle_dialog_stable,
    settle_toasts,
    settle_toasts_placed,
    hover_toast_stack,
    visible_toasts,
    click,
};

use crate::harness::{Anchor, Scenario, Step, id, settle_stable, settle_when};
fn expect_integration_selected(studio: &Studio, _window: &Window, cx: &App) {
    let state = integration_state(studio, cx);
    assert_eq!(studio.current_page(), PageId::Integration);
    assert_eq!(
        state.selected_agent.as_deref(),
        Some(catalog::agent_display_names()[0])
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

struct SeedClock;

impl Clock for SeedClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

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
    let ws_id = format!("{id}-ws-main");
    open_forge_db(&home, &SeedClock)
        .expect("种子开库")
        .lock()
        .expect("连接锁")
        .execute(
            "INSERT OR IGNORE INTO project_workspaces (project_id, workspace_id, ws_path, member_role, bound_at, created_at)
             VALUES (?1, ?2, ?3, 'main', '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [
                id,
                ws_id.as_str(),
                home.join(ws_dir).to_string_lossy().as_ref(),
            ],
        )
        .expect("预置夹具项目主工作区行");
}

/// 经生产写径 `install::run` 补装一个 Agent（卸载场景的前置落盘）。
fn fixture_agent_install(agent: Agent, scope: Scope) {
    let home = catalog::forge_home();
    let exe = std::env::current_exe().expect("当前测试进程可执行路径");
    let request = InstallRequest {
        scope,
        uninstall: false,
        home_root: &home,
        project_root: &home.join("project"),
        exe: &exe,
        runner: &RefuseRunner,
        claude_command: None,
        now_utc: Utc::now(),
        eager_tool_names: &forge_mcp::TOOL_NAMES,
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

fn agent_card_steps(name: &'static str) -> Vec<Step> {
    let ix = agent_card_ix(name);
    vec![
        click(
            "Agent 卡",
            Anchor::By(ElementId::Name(SharedString::from(format!(
                "entry-card-{ix}"
            )))),
        ),
        settle_when("Agent 选中收敛", move |studio, _, cx| {
            integration_state(studio, cx).selected_agent.as_deref() == Some(name)
        }),
    ]
}

fn open_install_dialog() -> Vec<Step> {
    vec![
        click("安装到此 Agent", id("install-to-agent")),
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
    steps.extend(agent_card_steps("Codex"));
    steps.extend(open_install_dialog());
    steps.extend(choose_project_scope());
    steps.extend(confirm_and_settle("Codex 项目级安装回流", "confirm-install", "执行安装"));
    steps.push(settle_toasts("Codex toast 到场", 1));
    steps.extend(agent_card_steps("Antigravity"));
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
    steps.extend(agent_card_steps("Claude Code"));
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
            seed_extra_project(FAIL_PROJ_KEY, "toast-fail-proj", "toast 失败夹具项目", "project-fail");
            std::fs::create_dir_all(sabotage_seed.parent().expect("有父目录"))
                .expect("创建 .claude 目录");
            std::fs::write(&sabotage_seed, "占位").expect("预置落点 sabotage 文件");
        }),
    }];
    steps.push(reload_studio());
    steps.push(settle_when("项目清单收敛（含失败夹具项目）", move |studio, _, _| {
        studio
            .projects()
            .iter()
            .any(|row| row.key == FAIL_PROJ_KEY)
    }));
    steps.extend(select_project_steps("proj-row-walk-toast-fail", FAIL_PROJ_KEY));
    steps.extend(click_sidebar(PageId::Integration));
    steps.push(settle_stable("集成页挂载收敛", "install-to-agent"));
    steps.extend(agent_card_steps("Claude Code"));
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
    steps.extend(agent_card_steps("Antigravity"));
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
        let dir = locked_skill_file().parent().expect("有父目录").to_path_buf();
        let mut perm = std::fs::metadata(&dir).expect("取父目录元数据").permissions();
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
    steps.extend(agent_card_steps("Antigravity"));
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
                let mut perm = std::fs::metadata(dir).expect("取父目录元数据").permissions();
                perm.set_readonly(true);
                std::fs::set_permissions(dir, perm).expect("收紧父目录权限");
            }
        }),
    });
    steps.extend([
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
            seed_extra_project(JUMP_PROJ_KEY, "toast-jump-proj", "toast 跳转项目", "project-jump");
        }),
    }];
    steps.extend(badge_fixture_steps(PageId::Integration));
    steps.push(settle_stable("集成页挂载收敛", "install-to-agent"));
    steps.extend(agent_card_steps("Antigravity"));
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
        |label| label.contains("徽标口径走查项目"),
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
                assert_eq!(
                    studio.view_scope(),
                    ViewScope::Project,
                    "点击跳转 toast 后口径为项目级"
                );
            })
        }),
        Step::Snapshot("integration-toast-jump"),
    ]);
    steps.extend(toast_no_jump_steps(picked));
    scenario("integration-toast-jump", steps)
}

/// 负分支：跳转落定后用户级安装 toast 不携带切换提示——点击后项目、页面均不变。
fn toast_no_jump_steps(
    landed: std::rc::Rc<std::cell::RefCell<Option<String>>>,
) -> Vec<Step> {
    let mut steps = open_install_dialog();
    steps.extend([
        click("落点单选切到用户级", id("scope-choice-user")),
        settle_target_scope("落点用户级", Scope::User),
        click("执行安装（用户级）", id("confirm-install")),
        settle_run_done("用户级安装回流"),
        settle_when("历史 toast 消散、仅剩用户级 toast", |_, window, _| {
            visible_toasts(window).len() == 1
        }),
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

pub(super) fn scenarios() -> Vec<Scenario> {
    let table = scenario(
        "integration-table-narrow-wide",
        vec![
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
            click("安装到此 Agent", id("install-to-agent")),
            Step::ExpectState(expect_dialog(true)),
            Step::Snapshot("install-dialog"),
            settle_dialog_stable("对话框入场收敛", "dialog-cancel"),
            click("对话框取消", id("dialog-cancel")),
            settle_when("对话框关闭", |studio, _, cx| {
                integration_state(studio, cx).pending.is_none()
            }),
            Step::ExpectState(expect_dialog(false)),
        ],
    );
    let scope_choice = scenario(
        "integration-install-scope-choice",
        vec![
            click("安装到此 Agent", id("install-to-agent")),
            Step::ExpectState(expect_dialog(true)),
            settle_dialog_stable("对话框入场收敛", "dialog-cancel"),
            Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
                for anchor in ["scope-choice-row", "scope-choice-user", "scope-choice-project"] {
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
    scenarios_on(PageId::Integration, vec![table, dialog, scope_choice])
    .into_iter()
    .chain([
        install_toasts_stacked_scenario(),
        failure_and_success_toasts_scenario(),
        uninstall_toasts_scenario(),
        toast_page_switch_scenario(),
        toast_jump_scenario(),
    ])
    .collect()
}
