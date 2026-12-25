//! 标题栏取色走查：品牌徽标、关闭/最小化悬停与边框。

use super::support::scenario;


use forge_ui::Studio;
use gpui_kit::component::GlobalState;

use gpui_kit::{
    App, Pixels, Window, point, px,
};

use crate::harness::{
    Rgb, Scenario, Step,
    id,
};
const TITLE_BAR_CENTER_Y: Pixels = px(21.);
const TITLE_BAR_BACKGROUND: Rgb = (0xff, 0xff, 0xff);
const TITLE_BAR_BORDER: Rgb = (0xe6, 0xe8, 0xec);
const BRAND_BADGE_BACKGROUND: Rgb = (0x11, 0x18, 0x27);
// 主题 token `danger.background` 为饱和红（错误色变量），关闭键悬停底随之为实色红。
const CLOSE_HOVER_BACKGROUND: Rgb = (0xb9, 0x1c, 0x1c);
const MINIMIZE_HOVER_BACKGROUND: Rgb = (0xee, 0xf0, 0xf4);

pub(super) fn scenarios() -> Vec<Scenario> {
    let full = scenario(
        "shell-titlebar",
        vec![
            Step::Snapshot("titlebar-full"),
            Step::ProbePixel {
                at: point(px(300.), TITLE_BAR_CENTER_Y),
                expected: TITLE_BAR_BACKGROUND,
            },
            Step::ProbePixel {
                at: point(px(14.), TITLE_BAR_CENTER_Y),
                expected: BRAND_BADGE_BACKGROUND,
            },
            Step::ProbePixel {
                at: point(px(600.), px(41.3)),
                expected: TITLE_BAR_BORDER,
            },
        ],
    );
    let hover = scenario(
        "shell-titlebar-controls-hover",
        vec![
            Step::Snapshot("controls-default"),
            Step::Hover {
                control: "最小化窗口按钮",
                at: id("minimize"),
            },
            Step::ProbePixel {
                at: point(px(1092.), px(8.)),
                expected: MINIMIZE_HOVER_BACKGROUND,
            },
            Step::Snapshot("controls-hover-minimize"),
            Step::Hover {
                control: "关闭窗口按钮",
                at: id("close"),
            },
            Step::Snapshot("controls-hover-close"),
            Step::ProbePixel {
                at: point(px(1162.), px(8.)),
                expected: CLOSE_HOVER_BACKGROUND,
            },
        ],
    );
    let drag = scenario(
        "shell-titlebar-drag",
        vec![
            Step::ExpectState(Box::new(|_: &Studio, _: &Window, cx: &App| {
                assert!(
                    !GlobalState::is_text_selection_suppressed(cx),
                    "标题栏按下前文本选择不应被抑制"
                );
            })),
            Step::TitleBarPress {
                control: "标题栏拖动区",
                at: point(px(300.), TITLE_BAR_CENTER_Y),
            },
            Step::ExpectState(Box::new(|_: &Studio, _: &Window, cx: &App| {
                assert!(
                    GlobalState::is_text_selection_suppressed(cx),
                    "标题栏按下应抑制文本选择（拖动语义）"
                );
            })),
            Step::Snapshot("titlebar-after-press"),
        ],
    );
    vec![full, hover, drag]
}
