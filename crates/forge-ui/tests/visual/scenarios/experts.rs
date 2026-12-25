//! 专家页走查：内置与自定义专家、Agent 切换、Markdown 预览与写入生命周期。

use super::support::{
    STUDIO_SIZE, 
    assert_preset_label,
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
    App, ElementId, Window, point, px,
};

use crate::harness::{
    Anchor, Scenario, Step,
    id, segment, settle_when,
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

#[expect(clippy::too_many_lines, reason = "自定义专家创建-安装-开关-编辑生命周期一体成形，拆分会散落顺序依赖")]
fn experts_custom_lifecycle_scenario() -> Scenario {
    let expected_reports = std::rc::Rc::new(std::cell::RefCell::new(None));
    scenario(
        "experts-custom-lifecycle",
        vec![
            click("新建专家按钮", id("expert-new")),
            click("新建专家名称输入框", id("expert-edit-name")),
            Step::Keystrokes { text: "e2eexpert" },
            click("保存按钮", id("expert-save")),
            settle_when("保存 toast 出现", |_, window, _| {
                !window.find_all(ElementId::from("notification")).is_empty()
            }),
            Step::ExpectState(Box::new(|studio: &Studio, window: &Window, cx: &App| {
                assert!(
                    experts_state(studio, cx).reports.is_empty(),
                    "保存结果应走 toast，不落报告行"
                );
                assert!(
                    !window.find_all(ElementId::from("notification")).is_empty(),
                    "保存动作应有 toast 在场（文案由 saved_message 单测钉住）"
                );
            })),
            Step::Snapshot("custom-created-toast"),
            // 关掉堆叠 toast（点各自右上角关闭钮），避免遮住编辑工具条按钮。
            Step::Act {
                describe: "逐个关闭在场 toast",
                action: Box::new(|_, window, cx| {
                    for toast in window.find_all(ElementId::from("notification")) {
                        let bounds = toast.bounds();
                        let at = point(bounds.right() - px(14.), bounds.origin.y + px(10.));
                        crate::harness::click(window, &Anchor::At(at), cx);
                    }
                }),
            },
            select_expert("e2eexpert"),
            // toast 退场动画期间其 occlude 命中盒仍盖住详情头按钮，
            settle_when("toast 清空退净", |_, window, _| {
                window.find_all(ElementId::from("notification")).is_empty()
            }),
            click("自定义专家安装按钮", id("expert-install-e2eexpert")),
            Step::Snapshot("custom-install-dialog"),
            click("勾选首个 Agent", id("expert-install-opt-0")),
            Step::ExpectState(Box::new({
                let expected_reports = std::rc::Rc::clone(&expected_reports);
                move |studio: &Studio, _: &Window, cx: &App| {
                    let picked = experts_state(studio, cx)
                        .install_pick
                        .as_ref()
                        .expect("确认前应保持多选态")
                        .selected
                        .len();
                    expected_reports.borrow_mut().replace(picked);
                }
            })),
            click("确认安装", id("expert-install-confirm")),
            settle_when("安装完成（busy 收敛）", |studio, _, cx| {
                !experts_state(studio, cx).busy
            }),
            settle_when("安装报告行数收敛为勾选 Agent 数", {
                let expected_reports = std::rc::Rc::clone(&expected_reports);
                move |studio, _, cx| {
                    let state = experts_state(studio, cx);
                    !state.reports.is_empty()
                        && state.reports.len() == expected_reports.borrow().unwrap_or(0)
                }
            }),
            Step::ExpectState(Box::new({
                let expected_reports = std::rc::Rc::clone(&expected_reports);
                move |studio: &Studio, _: &Window, cx: &App| {
                    let agents = catalog::agent_display_names();
                    let reports = &experts_state(studio, cx).reports;
                    assert_eq!(
                        reports.len(),
                        expected_reports.borrow().expect("已记录勾选 Agent 数"),
                        "报告行数应等于勾选 Agent 数"
                    );
                    for line in reports {
                        assert!(
                            agents.iter().any(|a| line.text.starts_with(*a)),
                            "报告行应以 Agent 名开头，实际：{}",
                            line.text
                        );
                        assert!(line.ok, "安装应成功：{}", line.text);
                    }
                }
            })),
            Step::Snapshot("custom-install-report"),
            // 新建专家排在列表尾部，先滚动入视口再点开关（滚动容器外点击无效）。
            Step::Scroll {
                control: "专家条目列表",
                at: Anchor::By(ElementId::from("expert-list")),
                delta: point(px(0.), px(-2200.)),
            },
            click("自定义专家启用开关", id("expert-toggle-e2eexpert")),
            settle_when("落盘状态收敛为禁用", |_, _, _| {
                !catalog_expert("e2eexpert").enabled
            }),
            Step::ExpectState(Box::new({
                let expected_reports = std::rc::Rc::clone(&expected_reports);
                move |studio: &Studio, window: &Window, cx: &App| {
                let expected = expected_reports.borrow().expect("已记录安装报告行数");
                assert_eq!(
                    experts_state(studio, cx).reports.len(),
                    expected,
                    "切换开关不应追加报告行"
                );
                assert!(
                    !window.find_all(ElementId::from("notification")).is_empty(),
                    "禁用动作应有 toast 在场（文案由 enabled_message 单测钉住）"
                );
                assert_preset_label(window, "expert-status-e2eexpert", "已禁用");
                }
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
        ],
    )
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
    scenarios_on(PageId::Experts, scenarios)
}
