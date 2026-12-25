//! Studio 开窗 tooltip 宿主装配断言。`gpui_kit::open_window` 自动包 `gpui_base::Root`，
//! `gpui_component::init → root::init` 将 WindowState 插件注册进 Root，组件 tooltip 据此宿主。
//! 两层断言：① 生产同构开窗（显式再包一层 component::Root）后窗口携带 WindowState 宿主
//! （以 `Root::read` 的 ROOT_MISSING panic 作存在性探针）；② 悬停带 tooltip 的 Button 后
//! tooltip 文本真实进入渲染树——装配缺陷在此暴露，纯存在性断言不构成假绿风险。

use std::panic::{AssertUnwindSafe, catch_unwind};

use gpui_kit::component::Root;
use gpui_kit::component::button::Button;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, IntoElement, Modifiers, ParentElement as _, Render,
    SharedString, Styled, WindowOptions, div, point, px, size,
};

struct TooltipHost;

impl Render for TooltipHost {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        div().size_full().justify_center().child(
            Button::new("probe-btn")
                .label("探针")
                .tooltip(SharedString::from("探针 tooltip 文本")),
        )
    }
}

fn probe_window_has_root_state(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let _ = Root::read(window, cx);
    }))
    .is_ok()
}

#[expect(
    clippy::expect_used,
    reason = "装配断言失败应立即 panic 暴露，而非静默降级"
)]
fn open_probe_window(cx: &mut gpui_kit::TestAppContext) -> AnyWindowHandle {
    let opening = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| TooltipHost)
        })
    });
    let (window, _) = cx
        .foreground_executor()
        .block_test(opening)
        .expect("探针窗口应打开");
    window
}

#[gpui_kit::test]
fn studio_production_shape_carries_tooltip_host(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        forge_ui::apply_studio_theme(cx);
    });
    let opening = cx.update(|cx| {
        gpui_kit::open_window(
            forge_ui::studio_window_options(forge_ui::DEFAULT_WINDOW_SIZE),
            cx,
            |window, cx| {
                let studio = cx.new(|cx| forge_ui::Studio::new(window, cx));
                cx.new(|cx| Root::new(studio, window, cx))
            },
        )
    });
    let (window, _) = cx
        .foreground_executor()
        .block_test(opening)
        .expect("生产同构窗口应打开");
    cx.update_window(window, |_, window, cx| {
        assert!(
            probe_window_has_root_state(window, cx),
            "生产开窗形态必须携带 WindowState（tooltip overlay 宿主）"
        );
    })
    .expect("窗口存活");
}

#[gpui_kit::test]
fn hover_button_renders_tooltip_in_window(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        forge_ui::apply_studio_theme(cx);
        cx.set_reduce_motion(true);
    });
    let window = open_probe_window(cx);
    let mut cx = gpui_kit::VisualTestContext::from_window(window, cx);
    cx.simulate_accessibility_activation();
    cx.simulate_resize(size(px(400.), px(200.)));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let center = match cx.debug_bounds("probe-btn") {
        Some(bounds) => bounds.center(),
        None => point(px(200.), px(100.)),
    };
    cx.simulate_mouse_move(center, None, Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let json = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("激活无障碍后应有 a11y tree");
    assert!(
        json.contains("探针 tooltip 文本"),
        "悬停后 tooltip 必须真实渲染（装配缺陷在此暴露）"
    );
}
