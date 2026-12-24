//! 专家页走查：内置与自定义专家、Agent 切换、Markdown 预览与写入生命周期。

use super::skills::{badge_fixture_steps, expect_badge_tags, switch_to_project_scope};
use super::support::{
    STUDIO_SIZE, 
    experts_state, 
    scroll_list, 
    expect_list_bounded, 
    scenario, 
    scenarios_on,
    click, 
    select_agent,
};


use forge_ui::catalog;
use forge_ui::experts_page::{ExpertView, ExpertsPage};
use forge_ui::pages::PageId;
use forge_ui::Studio;
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{
    App, ElementId, Window,
};

use crate::harness::{
    Scenario, Step,
    id, segment, settle_stable, settle_when,
};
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

fn experts_custom_lifecycle_scenario() -> Scenario {
    scenario(
        "experts-custom-lifecycle",
        vec![
            click("新建专家按钮", id("expert-new")),
            click("新建专家名称输入框", id("expert-edit-name")),
            Step::Keystrokes { text: "e2eexpert" },
            click("保存按钮", id("expert-save")),
            settle_when("保存 toast 出现", |_, window, _| {
                window.try_find(ElementId::from("notification")).is_some()
            }),
            Step::Snapshot("custom-created-toast"),
            select_expert("e2eexpert"),
            click("自定义专家启用开关", id("expert-toggle-e2eexpert")),
            settle_when("启用 toast 出现", |_, window, _| {
                window.try_find(ElementId::from("notification")).is_some()
            }),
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
            settle_when("安装结果 toast", |_, window, _| {
                window.try_find(ElementId::from("notification")).is_some()
            }),
            Step::ExpectState(Box::new(|studio: &Studio, _: &Window, cx: &App| {
                let state = experts_state(studio, cx);
                assert!(
                    !state.busy && state.install_pick.is_none(),
                    "确认安装后对话框关闭且写径收敛"
                );
            })),
            Step::Snapshot("custom-install-toast"),
        ],
    )
}

/// 专家页两级徽标场景（test-strategy §2 Goal 3）：生效视图徽标取项目级那份，
/// 项目级视图下项目级未装而用户级已装的条目显示「用户级」。
fn badge_scope_scenario() -> Scenario {
    let mut steps = badge_fixture_steps(PageId::Experts);
    steps.extend([
        settle_when(
            "专家页按生效口径挂载收敛（Claude Code 徽标在场）",
            |_, window, _| {
                super::skills::badge_tag_visible(window, "Claude Code 已装")
            },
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
            for anchor in ["scope-choice-row", "scope-choice-user", "scope-choice-project"] {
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
        settle_when("安装对话框关闭", |_, window, _| window
            .try_find(ElementId::from("expert-install-cancel"))
            .is_none()),
    ]);
    scenario("experts-install-scope-choice", steps)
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
                Step::Snapshot("markdown-preview-frontmatter-table"),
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
            let mut steps = vec![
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
    let mut all = scenarios_on(PageId::Experts, scenarios);
    all.push(badge_scope_scenario());
    all.push(install_scope_choice_scenario());
    all
}
