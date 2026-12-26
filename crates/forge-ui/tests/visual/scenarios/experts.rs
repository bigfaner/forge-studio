//! 专家页走查：内置与自定义专家、Agent 切换、Markdown 预览与写入生命周期。

use super::skills::{badge_fixture_steps, expect_badge_tags, switch_to_project_scope};
use super::support::{
    STUDIO_SIZE, assert_preset_label, click, expect_list_bounded, experts_state, scenario,
    scenarios_on, scroll_list, select_agent, visible_toasts,
};

use gpui_kit::component::WindowExt as _;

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
    let builtin_readonly_id = match builtin_first.as_str() {
        "architect" => "architect",
        other => panic!("首个内置专家应为 architect，实际 {other}"),
    };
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
                        "expert-install-architect",
                    ] {
                        assert!(
                            window.try_find(ElementId::from(id)).is_none(),
                            "内置专家不应渲染 {id}"
                        );
                    }
                },
            )),
            Step::Snapshot("builtin-readonly"),
        ],
    );
    let lifecycle = experts_custom_lifecycle_scenario();
    vec![builtin_readonly, lifecycle]
}

fn experts_custom_lifecycle_scenario() -> Scenario {
    let lifecycle_steps = vec![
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
        settle_stable("行内开关入场收敛", "expert-toggle-e2eexpert"),
        click("重新启用专家开关", id("expert-toggle-e2eexpert")),
        settle_when("落盘状态收敛为启用", |_, _, _| catalog_expert("e2eexpert").enabled),
    ];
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

pub(super) fn scenarios() -> Vec<Scenario> {
    let mut scenarios = vec![
        scenario(
            "experts-markdown-preview",
            vec![
                click(
                    "专家视图分段切换 → Markdown 预览",
                    segment("experts-view-seg", 1),
                ),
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
                    "专家视图分段切换 → Agent 渲染",
                    segment("experts-view-seg", 2),
                ),
                Step::ExpectState(Box::new(expect_experts)),
                Step::Snapshot("experts-agent-output"),
            ],
        ),
        scenario("experts-agent-select-switch", {
            let mut steps = vec![click(
                "专家视图分段切换 → Agent 渲染",
                segment("experts-view-seg", 2),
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
    all
}
