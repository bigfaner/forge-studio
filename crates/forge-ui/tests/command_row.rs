//! command_row 布局与复制完整性断言。
//!
//! 窄卡内长命令：复制按钮 bounds 必须完整落在卡片内（flex_shrink_0 + 文本
//! flex_1 省略），点击复制落剪贴板的是完整命令；悬停 tooltip 全文属像素类，
//! 走 hooks 走查场景出截图证据。

use forge_ui::apply_studio_theme;
use forge_ui::common::widgets;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, InteractiveElement as _, ParentElement as _, Render, Styled as _,
    TestSupportExt as _, WindowOptions, div, px, size,
};

const LONG_COMMAND: &str = "forge hook run pre-tool-use --session 8f0c2b1a-4d5e-4f6a-9b7c-1e2d3a4b5c6d --workspace Z:\\project\\dsh\\forge-studio --event PreToolUse --matcher Bash";

struct CommandRowProbe;

impl Render for CommandRowProbe {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        div()
            .size_full()
            .p(px(16.))
            .child(
                div()
                    .id("probe-card")
                    .test_support()
                    .w(px(320.))
                    .child(widgets::command_row(
                        cx,
                        "执行命令",
                        "probe-copy",
                        LONG_COMMAND,
                        false,
                    )),
            )
    }
}

#[expect(
    clippy::expect_used,
    reason = "装配断言失败应立即 panic 暴露，而非静默降级"
)]
fn open_probe_window(cx: &mut gpui_kit::TestAppContext) -> gpui_kit::AnyWindowHandle {
    let opening = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            let probe = cx.new(|_| CommandRowProbe);
            cx.new(|cx| Root::new(probe, window, cx))
        })
    });
    let (window, _) = cx
        .foreground_executor()
        .block_test(opening)
        .expect("探针窗口应打开");
    window
}

#[gpui_kit::test]
fn copy_button_stays_inside_card_with_long_command(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        apply_studio_theme(cx);
        cx.set_reduce_motion(true);
    });
    let window = open_probe_window(cx);
    let mut cx = gpui_kit::VisualTestContext::from_window(window, cx);
    cx.simulate_accessibility_activation();
    cx.simulate_resize(size(px(480.), px(240.)));
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();

    let (card, value, button) = cx.update(|window, _| {
        (
            window
                .try_find(gpui_kit::ElementId::from("probe-card"))
                .expect("探针卡应在场")
                .bounds(),
            window
                .try_find(gpui_kit::ElementId::from("probe-copy-value"))
                .expect("命令值应在场")
                .bounds(),
            window
                .try_find(gpui_kit::ElementId::from("probe-copy"))
                .expect("复制按钮应在场")
                .bounds(),
        )
    });
    assert!(
        button.origin.x >= card.origin.x
            && button.origin.y >= card.origin.y
            && button.origin.x + button.size.width <= card.origin.x + card.size.width
            && button.origin.y + button.size.height <= card.origin.y + card.size.height,
        "复制按钮必须完整落在卡片内：按钮 {button:?} 卡 {card:?}"
    );
    assert!(
        value.origin.x + value.size.width <= button.origin.x + px(1.),
        "命令值应在复制按钮左缘收口（省略让位），值右缘 {:?} 按钮左缘 {:?}",
        value.origin.x + value.size.width,
        button.origin.x
    );

    cx.update(|window, cx| window.click(gpui_kit::ElementId::from("probe-copy"), cx));
    cx.run_until_parked();
    let copied = cx.update(|_, cx| {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .expect("点击复制后剪贴板应可读")
    });
    assert_eq!(
        copied, LONG_COMMAND,
        "复制结果必须是完整命令，不得随显示截断"
    );
}
