//! 专家页走查：内置与自定义专家、Agent 切换、Markdown 预览与写入生命周期。

use super::skills::{
    agent_word_tag, badge_fixture_steps, disable_custom_fixture, expect_badge_tags,
    feedback_project_steps, install_custom_fixture, switch_to_project_scope,
};
use super::support::{
    STUDIO_SIZE, assert_preset_label, click, click_scope_segment, expect_list_bounded,
    expect_no_report_line, expect_toast_count, expect_toasts_disjoint, expert_catalog_source,
    experts_state, hover_toast_stack, scenario, scenarios_on, scroll_list, select_agent,
    settle_toasts, settle_toasts_placed, visible_toasts,
};

use gpui_kit::component::WindowExt as _;

use std::path::Path;

use forge_agents::Scope;
use forge_agents::capabilities::{self, CapabilityKind};
use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::experts_page::{ExpertView, ExpertsPage};
use forge_ui::pages::PageId;
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{App, ElementId, Window};

use crate::harness::{Scenario, Step, id, segment, settle_stable, settle_when};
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

fn catalog_expert(name: &str) -> catalog::Entry {
    catalog::experts()
        .into_iter()
        .find(|entry| entry.name == name)
        .unwrap_or_else(|| panic!("专家 {name} 应出现在列表"))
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

/// 勾选回流收敛三步：记录勾选前选中集 → 点选 → 选中集相对勾选前变化
/// （条件读真实选中状态，非恒真）。
fn toggle_pick_steps(button_id: &'static str) -> Vec<Step> {
    let before = std::rc::Rc::new(std::cell::RefCell::new(Vec::<usize>::new()));
    vec![
        Step::Act {
            describe: "记录勾选前选中集",
            action: {
                let before = std::rc::Rc::clone(&before);
                Box::new(move |studio, _, cx| {
                    let picked = experts_state(studio.read(cx), cx)
                        .install_pick
                        .as_ref()
                        .map_or_else(Vec::new, |pick| {
                            pick.selected.iter().copied().collect::<Vec<_>>()
                        });
                    *before.borrow_mut() = picked;
                })
            },
        },
        click("勾选首个 Agent", id(button_id)),
        settle_when("勾选回流收敛（选中集相对勾选前变化）", move |studio, _, cx| {
            experts_state(studio, cx)
                .install_pick
                .as_ref()
                .map(|pick| pick.selected.iter().copied().collect::<Vec<_>>())
                != Some(before.borrow().clone())
        }),
    ]
}

fn experts_custom_lifecycle_scenario() -> Scenario {
    let mut lifecycle_steps = vec![
        click("新建专家按钮", id("expert-new")),
        click("新建专家名称输入框", id("expert-edit-name")),
        Step::Keystrokes { text: "e2eexpert" },
        click("保存按钮", id("expert-save")),
        settle_when("保存 toast 出现", |_, window, _| {
            window.try_find(ElementId::from("notification")).is_some()
        }),
        Step::Snapshot("custom-created-toast"),
        select_expert("e2eexpert"),
        // 列表 19 行，e2eexpert 折叠线下且滚轮对该滚动容器不生效（实测
        // SCROLLDBG bounds 恒定）——经页头搜索过滤收敛到目标行再点行内开关。
        click("页头搜索专家输入框", id("experts-search-input")),
        Step::Keystrokes { text: "e2eexpert" },
        settle_when("搜索过滤收敛（目标行行内开关入场）", |_, window, _| {
            window
                .try_find(ElementId::from("expert-toggle-e2eexpert"))
                .is_some_and(|el| el.visible())
        }),
        Step::Act {
            describe: "切换启用前清理旧 toast",
            action: Box::new(|_, window, cx| {
                window.clear_notifications(cx);
            }),
        },
        settle_when("旧 toast 清场后不在场", |_, window, _| {
            visible_toasts(window).is_empty()
        }),
        click("自定义专家启用开关", id("expert-toggle-e2eexpert")),
        settle_when("启用 toast 出现", |_, window, _| {
            window.try_find(ElementId::from("notification")).is_some()
        }),
        settle_when("落盘状态收敛为禁用", |_, _, _| {
            !catalog_expert("e2eexpert").enabled
        }),
        Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
            assert_preset_label(window, "expert-status-e2eexpert", "已禁用");
        })),
        Step::Snapshot("custom-toggle-toast"),
        // 在场 toast 会挡住后续行内/详情按钮点击（integration-uninstall-toasts 同判例）：
        // 经公开清场入口收场后再继续行点击。
        Step::Act {
            describe: "toggle toast 收场：读通知注册表后经公开清场入口解除遮挡",
            action: Box::new(|_, window, cx| {
                assert_eq!(
                    window.notifications(cx).len(),
                    visible_toasts(window).len(),
                    "toggle toast 注册表应与在场 toast 一致（自动隐藏由产品侧定时器承担）"
                );
                window.clear_notifications(cx);
            }),
        },
        settle_when("toast 清场后不在场", |_, window, _| {
            visible_toasts(window).is_empty()
        }),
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
        settle_when("编辑态退出收敛", |studio, _, cx| {
            experts_state(studio, cx).edit.is_none()
        }),
        // 前段开关已把专家禁用，安装按钮按设计 disabled（detail.rs 安装禁用禁用条目）：
        // 重启用后再开安装对话框（单击翻转写径，落盘收敛判成）。
        settle_stable("行内开关入场收敛", "expert-toggle-e2eexpert"),
        click("重新启用专家开关", id("expert-toggle-e2eexpert")),
        settle_when("落盘状态收敛为启用", |_, _, _| catalog_expert("e2eexpert").enabled),
        settle_stable("详情头安装按钮入场收敛", "expert-install-e2eexpert"),
        super::support::click_until(
            "打开安装对话框",
            "expert-install-e2eexpert",
            |studio, cx| experts_state(studio, cx).install_pick.is_some(),
        ),
        settle_stable("安装对话框入场收敛（确认键在场且稳定）", "expert-install-confirm"),
        Step::Snapshot("custom-install-dialog"),
    ];
    lifecycle_steps.extend(toggle_pick_steps("expert-install-opt-0"));
    lifecycle_steps.extend([
        click("确认安装", id("expert-install-confirm")),
        settle_when("安装写径回流（busy 清且对话框关闭）", |studio, _, cx| {
            let state = experts_state(studio, cx);
            !state.busy && state.install_pick.is_none()
        }),
        Step::Snapshot("custom-install-toast"),
    ]);
    scenario("experts-custom-lifecycle", lifecycle_steps)
}

/// 专家页两级徽标场景（test-strategy §2 Goal 3）：生效视图徽标取项目级那份，
/// 项目级视图下项目级未装而用户级已装的条目显示「用户级」。
fn badge_scope_scenario() -> Scenario {
    let mut steps = badge_fixture_steps(PageId::Experts);
    steps.extend([
        settle_when(
            "专家页按生效口径挂载收敛（Claude Code 徽标在场）",
            |_, window, _| super::skills::badge_tag_visible(window, "Claude Code 已装"),
        ),
        Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
            expect_badge_tags(
                window,
                &["Claude Code 已装", "Antigravity 已装"],
                "专家页生效视图",
            );
        })),
        Step::Snapshot("experts-badge-effective"),
    ]);
    steps.extend(switch_to_project_scope());
    steps.extend([
        Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
            expect_badge_tags(
                window,
                &["Claude Code 已装", "user-scope"],
                "专家页项目级视图",
            );
        })),
        Step::Snapshot("experts-badge-project"),
    ]);
    scenario("experts-badge-two-level-scope", steps)
}

/// 专家页安装对话框落点单选锚点在场（三页不共享代表页，防共用件漏接）。
fn install_scope_choice_scenario() -> Scenario {
    let mut steps = badge_fixture_steps(PageId::Experts);
    steps.extend([
        settle_when(
            "专家页生效视图收敛（Claude Code 徽标在场）",
            |_, window, _| super::skills::badge_tag_visible(window, "Claude Code 已装"),
        ),
        click("内置专家安装按钮", id("expert-install-architect")),
        settle_when("安装对话框打开", |studio, _, cx| {
            experts_state(studio, cx).install_pick.is_some()
        }),
        settle_stable("对话框入场收敛", "expert-install-cancel"),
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
                    "专家页安装对话框落点单选锚 {anchor} 应在场且可见"
                );
            }
        })),
        Step::Snapshot("experts-install-scope-choice"),
        click("安装对话框取消", id("expert-install-cancel")),
        settle_when("安装对话框关闭", |_, window, _| {
            window
                .try_find(ElementId::from("expert-install-cancel"))
                .is_none()
        }),
    ]);
    scenario("experts-install-scope-choice", steps)
}

// ===== 专家页按落点安装与卸载的界面反馈走查（test-strategy §2 Goal 5 ui 八条）=====

/// 反馈场景共用专家名：全新自定义条目，安装前后状态只由本场景写径决定。
const FEEDBACK_EXPERT: &str = "feedbackexpert";

/// 经生产写径预置自定义专家正本（create_expert + save_expert，源文取内置专家
/// 正本改名，保证逐 Agent 渲染校验可过）。批内幂等（b16970a 判例）：正本已存在
/// 即跳过创建，源文仍经 save_expert 覆写对齐。
fn preset_expert_canonical(home: &Path, name: &str, source: &str) {
    let file = home
        .join("capabilities")
        .join("experts")
        .join(format!("{name}.md"));
    if !file.exists() {
        capabilities::create_expert(home, name).expect("创建专家正本");
    }
    capabilities::save_expert(home, name, source).expect("写入专家正本");
}

fn preset_feedback_expert() -> Step {
    Step::Act {
        describe: "预置反馈场景专家正本",
        action: Box::new(|_, _, _| {
            let home = catalog::forge_home();
            let source =
                catalog::with_frontmatter_name(expert_catalog_source("architect"), FEEDBACK_EXPERT);
            preset_expert_canonical(&home, FEEDBACK_EXPERT, &source);
        }),
    }
}

/// 两级都装并禁用的夹具专家（先用户级再项目级，卸载确认框提示句的前提）。
fn feedback_expert_two_level_act() -> Step {
    Step::Act {
        describe: "预置两级都装并禁用的夹具专家（先用户级后项目级，经生产写径）",
        action: Box::new(|_, _, _| {
            install_custom_fixture(CapabilityKind::Expert, FEEDBACK_EXPERT, Scope::User);
            install_custom_fixture(CapabilityKind::Expert, FEEDBACK_EXPERT, Scope::Project);
            disable_custom_fixture(CapabilityKind::Expert, FEEDBACK_EXPERT);
        }),
    }
}

fn select_feedback_expert() -> Vec<Step> {
    vec![
        settle_stable("条目列表挂载收敛", "expert-list"),
        select_expert(FEEDBACK_EXPERT),
        settle_when("反馈夹具专家选中收敛", |studio, _, cx| {
            experts_state(studio, cx).selected.as_deref() == Some(FEEDBACK_EXPERT)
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

fn expect_expert_pick(
    describe: &'static str,
    scope: Scope,
    project_key: Option<&'static str>,
) -> Step {
    Step::ExpectState(Box::new(move |studio: &Studio, _: &Window, cx: &App| {
        let pick = experts_state(studio, cx)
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

/// 专家页项目级安装反馈（Goal 5 AC2）：落点选项目级执行安装后，当前项目
/// 口径下徽标变为已装。安装前「Codex 已装」不在场是「变为」的负锚。
fn install_project_feedback_scenario() -> Scenario {
    let install_id = leak_expert_install_id(FEEDBACK_EXPERT);
    let mut steps = vec![preset_feedback_expert()];
    steps.extend(feedback_project_steps(PageId::Experts));
    steps.extend(select_feedback_expert());
    steps.extend([
        Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
            assert!(
                !agent_word_tag(window, "已装"),
                "安装前当前项目口径下该专家不应显示已装徽标"
            );
        })),
        click("详情头安装按钮", id(install_id)),
        settle_when("安装对话框打开", |studio, _, cx| {
            experts_state(studio, cx).install_pick.is_some()
        }),
        settle_stable("对话框入场收敛", "expert-install-confirm"),
        click("落点单选切到项目级", id("scope-choice-project")),
        expect_expert_pick(
            "落点选项目级且项目为夹具项目",
            Scope::Project,
            Some(super::skills::BADGE_PROJ_KEY),
        ),
        click("确认安装", id("expert-install-confirm")),
        settle_when("安装写径回流（busy 清）", |studio, _, cx| {
            !experts_state(studio, cx).busy
        }),
        settle_when(
            "项目级安装后当前项目口径徽标变为已装",
            |_, window, _| agent_word_tag(window, "已装"),
        ),
        Step::Snapshot("experts-install-project-badge-installed"),
    ]);
    scenario("experts-install-project-feedback", steps)
}

/// 专家页用户级视图卸载反馈（Goal 5 AC4）：待卸载 → 未装。
fn uninstall_user_feedback_scenario() -> Scenario {
    let install_id = leak_expert_install_id(FEEDBACK_EXPERT);
    let mut steps = vec![
        preset_feedback_expert(),
        Step::Act {
            describe: "用户级安装并禁用（经生产写径）",
            action: Box::new(|_, _, _| {
                install_custom_fixture(CapabilityKind::Expert, FEEDBACK_EXPERT, Scope::User);
                disable_custom_fixture(CapabilityKind::Expert, FEEDBACK_EXPERT);
            }),
        },
    ];
    steps.extend(feedback_project_steps(PageId::Experts));
    steps.extend([
        click_scope_segment("口径切到用户级", 1),
        settle_when("壳口径切到用户级", |studio, _, _| {
            studio.view_scope() == forge_ui::pages::ViewScope::User
        }),
    ]);
    steps.extend(select_feedback_expert());
    steps.extend([settle_when(
        "禁用已装条目显示待卸载徽标",
        |_, window, _| agent_word_tag(window, "待卸载"),
    )]);
    steps.extend(open_uninstall_dialog(
        install_id,
        "expert-install-uninstall",
    ));
    steps.extend([
        click("确认卸载", id("expert-install-uninstall")),
        settle_when("卸载写径回流（busy 清）", |studio, _, cx| {
            !experts_state(studio, cx).busy
        }),
        settle_when("用户级口径徽标变为未装", |_, window, _| {
            agent_word_tag(window, "未装")
        }),
        // 卸载写径回流后整页重扫是异步的：徽标清空收敛先行，断言在同帧复核。
        settle_when(
            "卸载重扫收敛（待卸载徽标清空）",
            |_, window, _| !agent_word_tag(window, "待卸载"),
        ),
        Step::ExpectState(Box::new(|_: &Studio, window: &Window, _: &App| {
            assert!(!agent_word_tag(window, "待卸载"), "卸载后待卸载徽标应消失");
        })),
        Step::Snapshot("experts-uninstall-user-badge-missing"),
    ]);
    scenario("experts-uninstall-user-feedback", steps)
}

/// 专家页项目级视图卸载反馈（Goal 5 AC6）：已装 → 「用户级」。
fn uninstall_project_feedback_scenario() -> Scenario {
    let install_id = leak_expert_install_id(FEEDBACK_EXPERT);
    let mut steps = vec![preset_feedback_expert(), feedback_expert_two_level_act()];
    steps.extend(feedback_project_steps(PageId::Experts));
    steps.extend(super::skills::switch_project_scope_steps("expert-list"));
    steps.extend(select_feedback_expert());
    steps.extend([settle_when(
        "项目级口径显示待卸载徽标（项目级那份已装但条目被禁用）",
        |_, window, _| agent_word_tag(window, "待卸载"),
    )]);
    steps.extend(open_uninstall_dialog(
        install_id,
        "expert-install-uninstall",
    ));
    steps.extend([
        click("确认卸载", id("expert-install-uninstall")),
        settle_when("卸载写径回流（busy 清）", |studio, _, cx| {
            !experts_state(studio, cx).busy
        }),
        settle_when(
            "项目级口径徽标变为「用户级」",
            |_, window, _| super::skills::badge_tag_visible(window, "user-scope"),
        ),
        // 卸载写径回流后整页重扫是异步的：徽标清空收敛先行，断言在同帧复核。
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
        Step::Snapshot("experts-uninstall-project-badge-user-scope"),
    ]);
    scenario("experts-uninstall-project-feedback", steps)
}

/// 专家页生效视图两级卸载确认框提示句（Goal 5 AC8）。提示句是普通 div 文本，
/// 不进 texts() 录制面（skills.rs 三通道实测注释同）；改用「生效视图对话框
/// 比项目级视图高出一行提示」的确认键纵向位移做可红断言，句子本身由同帧
/// 截图目视取证。
fn uninstall_note_scenario() -> Scenario {
    let install_id = leak_expert_install_id(FEEDBACK_EXPERT);
    let base_y = std::rc::Rc::new(std::cell::Cell::new(0.0_f32));
    let note_y = std::rc::Rc::new(std::cell::Cell::new(0.0_f32));
    let mut steps = vec![preset_feedback_expert(), feedback_expert_two_level_act()];
    steps.extend(feedback_project_steps(PageId::Experts));
    steps.extend(super::skills::switch_project_scope_steps("expert-list"));
    steps.extend(select_feedback_expert());
    steps.extend([settle_when(
        "项目级口径显示待卸载徽标",
        |_, window, _| agent_word_tag(window, "待卸载"),
    )]);
    steps.extend(open_uninstall_dialog(
        install_id,
        "expert-install-uninstall",
    ));
    steps.push(Step::Act {
        describe: "记录项目级视图卸载对话框确认键纵向位置（无提示句基准）",
        action: {
            let cell = std::rc::Rc::clone(&base_y);
            Box::new(move |_, window, _| {
                cell.set(
                    window
                        .find(ElementId::from("expert-install-uninstall"))
                        .bounds()
                        .top()
                        .as_f32(),
                );
            })
        },
    });
    steps.push(click("安装对话框取消", id("expert-install-cancel")));
    steps.push(settle_when("安装对话框关闭", |_, window, _| {
        window
            .try_find(ElementId::from("expert-install-cancel"))
            .is_none()
    }));
    steps.extend([
        click_scope_segment("口径切到生效", 0),
        settle_when("壳口径切到生效", |studio, _, _| {
            studio.view_scope() == forge_ui::pages::ViewScope::Effective
        }),
    ]);
    steps.extend(select_feedback_expert());
    steps.extend([settle_when(
        "两级都装的禁用条目显示待卸载徽标",
        |_, window, _| agent_word_tag(window, "待卸载"),
    )]);
    steps.extend(open_uninstall_dialog(
        install_id,
        "expert-install-uninstall",
    ));
    steps.push(Step::Act {
        describe: "记录生效视图卸载对话框确认键纵向位置（含提示句一行）",
        action: {
            let cell = std::rc::Rc::clone(&note_y);
            Box::new(move |_, window, _| {
                cell.set(
                    window
                        .find(ElementId::from("expert-install-uninstall"))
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
        Step::Snapshot("experts-uninstall-effective-note"),
        click("确认卸载", id("expert-install-uninstall")),
        settle_when(
            "卸载写径回流（busy 清且对话框关闭）",
            |studio, _, cx| {
                let state = experts_state(studio, cx);
                !state.busy && state.install_pick.is_none()
            },
        ),
    ]);
    scenario("experts-uninstall-effective-note", steps)
}

// ===== 专家页安装成功 toast 与页内报告行移除走查（ui-usage §5，Goal 6）=====

/// toast 场景专用专家名：全新条目零既有安装，默认勾选与条数判定不受他场景盘上状态影响。
const TOAST_EXPERT: &str = "toastexpert";

/// 经生产写径预置自定义专家正本（capabilities::create_expert + save_expert），
/// 源文取内置专家正本改名，保证逐 Agent 渲染校验可过。
fn preset_toast_expert() -> Step {
    Step::Act {
        describe: "预置 toast 场景专家正本",
        action: Box::new(|_, _, _| {
            let home = catalog::forge_home();
            let source =
                catalog::with_frontmatter_name(expert_catalog_source("architect"), TOAST_EXPERT);
            preset_expert_canonical(&home, TOAST_EXPERT, &source);
        }),
    }
}

fn leak_expert_install_id(name: &str) -> &'static str {
    Box::leak(format!("expert-install-{name}").into_boxed_str())
}

/// 专家页安装成功：逐 Agent 一条 toast、条数恰等于 Agent 数、堆叠互不遮挡、
/// 无页内报告行。逐字文案由同帧截图目视取证（Notification.message 无观察缝）。
fn install_toast_scenario() -> Scenario {
    let agent_count = catalog::agent_display_names().len();
    let mut steps = vec![preset_toast_expert()];
    steps.extend(super::support::click_sidebar(PageId::Experts));
    steps.extend([
        settle_stable("专家页挂载收敛", "expert-list"),
        select_expert(TOAST_EXPERT),
        settle_when("目标专家选中收敛", |studio, _, cx| {
            experts_state(studio, cx).selected.as_deref() == Some(TOAST_EXPERT)
        }),
        click("详情头安装按钮", id(leak_expert_install_id(TOAST_EXPERT))),
        settle_when("安装对话框打开", |studio, _, cx| {
            experts_state(studio, cx).install_pick.is_some()
        }),
        settle_stable("对话框入场收敛", "expert-install-confirm"),
        click("确认安装", id("expert-install-confirm")),
        settle_toasts("逐 Agent toast 到场", agent_count),
        expect_toast_count("一次安装每 Agent 恰一条 toast", agent_count),
        settle_toasts_placed("toast 堆叠入场收敛"),
        hover_toast_stack("悬停展开 toast 栈"),
        settle_toasts_placed("toast 栈展开收敛"),
        expect_toasts_disjoint("多条 toast 堆叠"),
        expect_no_report_line("expert-report", "专家页安装后"),
        Step::Snapshot("experts-install-toast-stacked"),
    ]);
    scenario("experts-install-toast-stacked", steps)
}

pub(super) fn scenarios() -> Vec<Scenario> {
    let mut scenarios = vec![
        scenario(
            "experts-markdown-preview",
            vec![
                Step::ExpectState(Box::new(expect_experts_markdown_preview)),
                scroll_list("expert-list"),
                scroll_list("expert-list"),
                Step::Snapshot("markdown-preview-list-scrolled"),
                expect_list_bounded("expert-list", STUDIO_SIZE.height),
            ],
        ),
        scenario(
            "experts-agent-output-panel",
            vec![
                click(
                    "专家视图分段切换 → Agent 产物",
                    segment("experts-view-seg", 1),
                ),
                Step::ExpectState(Box::new(expect_experts)),
                Step::Snapshot("experts-agent-output"),
            ],
        ),
        scenario("experts-agent-select-switch", {
            let mut steps = vec![click(
                "专家视图分段切换 → Agent 产物",
                segment("experts-view-seg", 1),
            )];
            steps.extend(select_agent("experts-agent-select", 1));
            steps.extend(vec![
                Step::ExpectState(Box::new(expect_experts_agent_switched)),
                Step::Snapshot("experts-agent-switched"),
            ]);
            steps
        }),
    ];
    scenarios.extend(experts_write_scenarios());
    let mut all = scenarios_on(PageId::Experts, scenarios);
    all.push(badge_scope_scenario());
    all.push(install_scope_choice_scenario());
    all.push(install_project_feedback_scenario());
    all.push(uninstall_user_feedback_scenario());
    all.push(uninstall_project_feedback_scenario());
    all.push(uninstall_note_scenario());
    all.push(install_toast_scenario());
    all
}
