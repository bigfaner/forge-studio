//! 专家页走查：内置与自定义专家、Agent 切换、Markdown 预览与写入生命周期。

use super::support::{
    STUDIO_SIZE, agent_card_ix, assert_preset_label, click, expect_list_bounded, experts_state,
    scenario, scenarios_on, scroll_list, select_agent, visible_toasts,
};

use gpui_kit::component::WindowExt as _;

use forge_ui::Studio;
use forge_ui::catalog;
use forge_ui::experts_page::{ExpertView, ExpertsPage};
use forge_ui::pages::PageId;
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{App, ElementId, Window, point, px};

use crate::harness::{
    Anchor, Scenario, Step, id, sample_when, segment, settle_stable, settle_when,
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

fn expect_experts_agent_switched_to_codex(studio: &Studio, _window: &Window, cx: &App) {
    let state = experts_state(studio, cx);
    assert_eq!(state.view, ExpertView::AgentRender);
    assert_eq!(
        state.preview_agent_ix,
        agent_card_ix("Codex"),
        "下拉确认 Codex 后 preview_agent_ix 应指向 Codex 的 Agent 卡下标"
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
        scenario("experts-scrollbar-overlay", {
            #[expect(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "像素坐标按渲染比例折算（恒正），截断只影响采样点不影响判据")]
           fn sample_thumb(window: &mut Window) -> bool {
                let list = window.find(ElementId::from("expert-list")).bounds();
                let image = window
                    .render_to_image()
                    .expect("滚动条取证渲染失败");
                let scale = image.width() as f32 / window.viewport_size().width.as_f32();
                let sample = |x: gpui_kit::Pixels, y: gpui_kit::Pixels| {
                    let x = ((x.as_f32() * scale) as u32).min(image.width() - 1);
                    let y = ((y.as_f32() * scale) as u32).min(image.height() - 1);
                    image.get_pixel(x, y).0
                };
                let y = list.origin.y + list.size.height - px(10.);
                let card = sample(list.origin.x + list.size.width - px(30.), y);
                [2., 3., 4., 5., 6.]
                    .into_iter()
                    .map(|inset| {
                        let thumb = sample(list.origin.x + list.size.width - px(inset), y);
                        (0..3)
                            .map(|channel| {
                                i32::from(thumb[channel]).abs_diff(i32::from(card[channel]))
                            })
                            .sum::<u32>()
                    })
                    .max()
                    .unwrap_or(0)
                    > 12
            }
            vec![
                Step::ExpectState(Box::new(|_, window, _| {
                    let list = window.find(ElementId::from("expert-list")).bounds();
                    let card = window
                        .find(ElementId::from("entry-card-active-0"))
                        .bounds();
                    assert!(
                        card.origin.x + card.size.width >= list.origin.x + list.size.width - px(2.),
                        "条目卡应铺到列表右缘（滚动条叠在卡上）：card={card:?} list={list:?}"
                    );
                })),
                Step::Scroll {
                    control: "专家列表滚到底",
                    at: Anchor::By(ElementId::from("expert-list")),
                    delta: point(px(0.), px(-1000.)),
                },
                sample_when("滚动到底后滚动条滑块绘制在末张条目卡之上", |window, _| {
                    sample_thumb(window)
                }),
                Step::Snapshot("experts-scrollbar-overlay"),
            ]
        }),
        scenario("experts-agent-select-switch", {
            let codex_ix = catalog::agent_picker_options()
                .iter()
                .position(|opt| opt.display_name == "Codex")
                .expect("Agent 选择器应含 Codex");
            let mut steps = vec![click(
                "专家视图分段切换 → Agent 渲染",
                segment("experts-view-seg", 2),
            )];
            steps.extend(select_agent("experts-agent-select", codex_ix));
            steps.extend(vec![
                Step::ExpectState(Box::new(expect_experts_agent_switched_to_codex)),
                Step::Snapshot("experts-agent-switched"),
            ]);
            steps
        }),
    ];
    scenarios.extend(experts_write_scenarios());
    scenarios_on(PageId::Experts, scenarios)
}
