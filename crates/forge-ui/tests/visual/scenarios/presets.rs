//! 预设告警条 fixture 走查。

use std::cell::RefCell;
use std::rc::Rc;

use super::support::{assert_preset_label, scenario};

use forge_ui::common::widgets;
use gpui_kit::AppContext as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Context, ElementId, IntoElement, Render, Window, px, size};

use crate::harness::{Scenario, Step, settle_when, track_bg_task};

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
    let fixture: Rc<RefCell<Option<gpui_kit::AnyWindowHandle>>> = Rc::default();
    let opened: Rc<RefCell<Option<Result<gpui_kit::AnyWindowHandle, String>>>> = Rc::default();
    let open = {
        let opened = Rc::clone(&opened);
        Step::Act {
            describe: "打开预设夹具窗口并绘制首帧",
            action: Box::new(move |_, _, cx| {
                let opened = Rc::clone(&opened);
                let task = cx.spawn(async move |cx| {
                    let result = async {
                        let opening = cx.update(|cx| {
                            gpui_kit::open_window(
                                forge_ui::studio_window_options(size(px(480.), px(360.))),
                                cx,
                                |_, cx| cx.new(|_| PresetFixtures),
                            )
                        });
                        let (handle, _view) = opening
                            .await
                            .map_err(|error| format!("打开夹具窗口失败：{error}"))?;
                        handle
                            .update(cx, |_, window, cx| {
                                window.refresh();
                                window.draw(cx).clear(cx);
                            })
                            .map_err(|error| format!("夹具窗口首帧绘制失败：{error}"))?;
                        Ok(handle)
                    }
                    .await;
                    *opened.borrow_mut() = Some(result);
                });
                track_bg_task(task);
            }),
        }
    };
    let wait_open = settle_when("夹具窗口打开收敛", {
        let opened = Rc::clone(&opened);
        move |_, _, _| opened.borrow().is_some()
    });
    let assert_present = {
        let opened = Rc::clone(&opened);
        let fixture = Rc::clone(&fixture);
        Step::Act {
            describe: "断言预设元素树在场与可访问标签",
            action: Box::new(move |_, _, cx| {
                let handle = match opened.borrow_mut().take() {
                    Some(Ok(handle)) => handle,
                    Some(Err(message)) => panic!("{message}"),
                    None => panic!("夹具窗口后台任务未回传结果"),
                };
                handle
                    .update(cx, |_, window, _| {
                        assert_preset_present(window, "fixture-warning");
                        assert_preset_present(window, "fixture-danger");
                        assert_preset_present(window, "empty-state");
                        assert_preset_label(window, "warning-alert", "读盘失败：配置文件损坏");
                        assert_preset_label(window, "danger-alert", "保存失败：路径非法");
                        assert_preset_label(window, "empty-state", "暂无条目：尚无可展示的数据");
                    })
                    .expect("夹具窗口断言失败");
                *fixture.borrow_mut() = Some(handle);
            }),
        }
    };
    let close = {
        let fixture = Rc::clone(&fixture);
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
            open,
            wait_open,
            assert_present,
            Step::Snapshot("presets-fixtures"),
            close,
        ],
    )
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![presets_fixture_scenario()]
}
