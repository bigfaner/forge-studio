//! 预设告警条 fixture 走查。

use super::support::{assert_preset_label, scenario};


use gpui_kit::AppContext as _;
use forge_ui::common::widgets;
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{
    Context, ElementId, IntoElement, Render, Window, px, size,
};

use crate::harness::{
    Scenario, Step, settle_when,
};
struct PresetFixtures;

fn assert_preset_present(window: &Window, id: &'static str) {
    window
        .try_find(ElementId::from(id))
        .unwrap_or_else(|| panic!("预设 {id} 应在元素树中在场"));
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
        vec![
            open_and_assert,
            wait_assertion,
            Step::Snapshot("presets-fixtures"),
            close,
        ],
    )
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        presets_fixture_scenario(),
    ]
}
