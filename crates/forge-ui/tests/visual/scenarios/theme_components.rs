//! Studio 主题逐组件取色走查（按钮、输入、标签、分页、页签）。

use super::support::{scenario_at, WALKTHROUGH_SIZE};

use gpui_kit::AppContext as _;
use gpui_kit::component::input::InputState;
use gpui_kit::component::v_flex;
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, IntoElement, Pixels, Render, Size, Window, point, px,
};

use crate::harness::{
    Rgb, Scenario, Step, expect_pixel, frame, output_dir, settle_when, snapshot,
};
struct ThemeShowcase {
    kind: &'static str,
    input: Option<Entity<InputState>>,
}

impl ThemeShowcase {
    fn new(kind: &'static str) -> Self {
        Self { kind, input: None }
    }
}

impl Render for ThemeShowcase {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::InteractiveElement as _;
        use gpui_kit::IntoElement as _;
        use gpui_kit::ParentElement as _;
        use gpui_kit::Styled as _;
        use gpui_kit::TestSupportExt as _;
        use gpui_kit::component::button::{Button, ButtonVariants as _};
        use gpui_kit::component::h_flex;
        use gpui_kit::component::input::{Input, InputState};
        use gpui_kit::component::pagination::Pagination;
        use gpui_kit::component::tab::{Tab, TabBar};
        use gpui_kit::component::tag::Tag;
        use gpui_kit::div;

        let tag_anchor = |id: &'static str, tag: AnyElement| {
            div().id(id).test_support().flex_shrink_0().child(tag)
        };

        match self.kind {
            "button" => h_flex()
                .p(px(24.))
                .gap(px(12.))
                .child(Button::new("theme-btn-primary").primary().label("主按钮"))
                .child(Button::new("theme-btn-ghost").ghost().label("幽灵"))
                .child(Button::new("theme-btn-danger").danger().label("危险"))
                .child(Button::new("theme-btn-success").success().label("成功"))
                .child(Button::new("theme-btn-warning").warning().label("警示"))
                .into_any_element(),
            "tag" => h_flex()
                .p(px(24.))
                .gap(px(12.))
                .bg(gpui_kit::rgb(0xff_ff_ff))
                .child(tag_anchor(
                    "theme-tag-neutral",
                    Tag::secondary().outline().child("中性").into_any_element(),
                ))
                .child(tag_anchor(
                    "theme-tag-warning",
                    Tag::warning().child("琥珀").into_any_element(),
                ))
                .child(tag_anchor(
                    "theme-tag-success",
                    Tag::success().child("绿").into_any_element(),
                ))
                .child(tag_anchor(
                    "theme-tag-danger",
                    Tag::danger().child("红").into_any_element(),
                ))
                .into_any_element(),
            "input" => {
                if self.input.is_none() {
                    self.input =
                        Some(cx.new(|cx| InputState::new(window, cx).placeholder("占位文本")));
                }
                let state = self.input.clone().expect("输入框 state 已建");
                div()
                    .id("theme-input")
                    .test_support()
                    .p(px(24.))
                    .child(Input::new(&state))
                    .into_any_element()
            }
            "tabbar" => h_flex()
                .p(px(24.))
                .child(
                    TabBar::new("theme-tabbar")
                        .segmented()
                        .selected_index(0)
                        .child(Tab::new().label("第一段"))
                        .child(Tab::new().label("第二段")),
                )
                .into_any_element(),
            "pagination" => h_flex()
                .p(px(24.))
                .child(
                    Pagination::new("theme-pagination")
                        .current_page(3)
                        .total_pages(9)
                        .compact(),
                )
                .into_any_element(),
            _ => {
                let tooltip = forge_ui::theme::ink_tooltip()(
                    gpui_kit::component::tooltip::Tooltip::new("墨底白字悬浮提示"),
                );
                let tip = cx.new(|_| tooltip);
                h_flex().p(px(24.)).child(tip).into_any_element()
            }
        }
    }
}

const THEME_SHOWCASE_SIZE: Size<Pixels> = Size {
    width: px(560.),
    height: px(240.),
};

fn theme_probe(
    window: &mut Window,
    cx: &mut App,
    element: &'static str,
    dx: Pixels,
    dy: Pixels,
    expected: Rgb,
) {
    let bounds = window
        .try_find(ElementId::from(element))
        .unwrap_or_else(|| panic!("取色探针元素 {element} 不在元素树中"))
        .bounds();
    expect_pixel(
        window,
        cx,
        point(bounds.left() + dx, bounds.top() + dy),
        expected,
    );
}

#[expect(clippy::too_many_lines, reason = "七组组件的取色断言依次展开")]
fn theme_components_scenario() -> Scenario {
    const WINDOW_BG: Rgb = (0xf6, 0xf7, 0xf9);
    const INK: Rgb = (0x11, 0x18, 0x27);
    const DANGER_SOLID: Rgb = (0xdc, 0x26, 0x26);
    const SUCCESS_SOLID: Rgb = (0x16, 0xa3, 0x4a);
    const WARNING_SOLID: Rgb = (0xd9, 0x77, 0x06);
    const TAG_WARNING_BG: Rgb = (0xff, 0xfb, 0xeb);
    const TAG_SUCCESS_BG: Rgb = (0xf0, 0xfd, 0xf4);
    const TAG_DANGER_BG: Rgb = (0xfe, 0xf2, 0xf2);
    const INPUT_BORDER: Rgb = (0xd4, 0xd8, 0xdf);
    const SEGMENTED_BG: Rgb = (0xf3, 0xf4, 0xf6);
    const SURFACE: Rgb = (0xff, 0xff, 0xff);

    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    let run_showcase = {
        let done = std::rc::Rc::clone(&done);
        Step::Act {
            describe: "逐组件开窗：取色探针 + 单组件截图",
            action: Box::new(move |_, _, cx| {
                let done = std::rc::Rc::clone(&done);
                cx.spawn(async move |cx| {
                    for (kind, snapshot_name) in [
                        ("button", "theme-button"),
                        ("tag", "theme-tag"),
                        ("input", "theme-input"),
                        ("dialog", "theme-dialog"),
                        ("tabbar", "theme-tabbar"),
                        ("pagination", "theme-pagination"),
                        ("tooltip", "theme-tooltip"),
                    ] {
                        let opening = cx.update(|cx| {
                            gpui_kit::open_window(
                                forge_ui::studio_window_options(THEME_SHOWCASE_SIZE),
                                cx,
                                |window, cx| {
                                    let view = cx.new(|_| ThemeShowcase::new(kind));
                                    cx.new(|cx| {
                                        gpui_kit::component::Root::new(view, window, cx)
                                    })
                                },
                            )
                        });
                        let (handle, _view) = opening.await.expect("组件走查窗口未打开");

                        let is_dialog = kind == "dialog";
                        handle
                            .update(cx, |_, window, cx| {
                                frame(window, cx);
                                if is_dialog {
                                    use gpui_kit::ParentElement as _;
                                    use gpui_kit::Styled as _;
                                    use gpui_kit::component::WindowExt as _;
                                    window.open_dialog(cx, |dialog, _, _| {
                                        dialog.title("状态流转").w(px(460.)).child(
                                            v_flex().p_4().child("只读弹窗内容"),
                                        )
                                    });
                                }
                            })
                            .expect("组件走查窗口首帧失败");
                        for _ in 0..20 {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(50))
                                .await;
                            let ready = handle
                                .update(cx, |_, window, cx| {
                                    frame(window, cx);
                                    if is_dialog {
                                        use gpui_kit::component::WindowExt as _;
                                        window.has_active_dialog(cx)
                                    } else {
                                        true
                                    }
                                })
                                .expect("等待组件就绪失败");
                            if ready {
                                break;
                            }
                        }

                        if is_dialog {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(400))
                                .await;
                            handle
                                .update(cx, |_, window, cx| frame(window, cx))
                                .expect("入场动画后重绘失败");
                        }
                        handle
                            .update(cx, |_, window, cx| {
                                frame(window, cx);
                                snapshot(                                    window,
                                    cx,
                                    &output_dir(),
                                    "theme-components",
                                    snapshot_name,
                                );
                                match kind {
                                    "button" => {
                                        theme_probe(window, cx, "theme-btn-primary", px(5.), px(4.), INK);
                                        theme_probe(window, cx, "theme-btn-ghost", px(4.), px(4.), WINDOW_BG);
                                        theme_probe(window, cx, "theme-btn-danger", px(5.), px(4.), DANGER_SOLID);
                                        theme_probe(window, cx, "theme-btn-success", px(5.), px(4.), SUCCESS_SOLID);
                                        theme_probe(window, cx, "theme-btn-warning", px(5.), px(4.), WARNING_SOLID);
                                    }
                                    "tag" => {
                                        theme_probe(window, cx, "theme-tag-neutral", px(4.), px(4.), SURFACE);
                                        theme_probe(window, cx, "theme-tag-warning", px(4.), px(4.), TAG_WARNING_BG);
                                        theme_probe(window, cx, "theme-tag-success", px(4.), px(4.), TAG_SUCCESS_BG);
                                        theme_probe(window, cx, "theme-tag-danger", px(4.), px(4.), TAG_DANGER_BG);
                                    }
                                    "input" => {
                                        theme_probe(window, cx, "theme-input", px(40.), px(30.), SURFACE);
                                        theme_probe(window, cx, "theme-input", px(40.), px(24.5), INPUT_BORDER);
                                    }
                                    "dialog" => {
                                        theme_probe(window, cx, "surface", px(100.), px(60.), SURFACE);
                                    }
                                    "tabbar" => {
                                        let tab0 = window
                                            .within(ElementId::from("theme-tabbar"))
                                            .find(ElementId::Integer(0))
                                            .bounds();
                                        let tab1 = window
                                            .within(ElementId::from("theme-tabbar"))
                                            .find(ElementId::Integer(1))
                                            .bounds();
                                        expect_pixel(
                                            window,
                                            cx,
                                            point(tab0.left() + px(5.), tab0.center().y),
                                            SURFACE,
                                        );
                                        expect_pixel(
                                            window,
                                            cx,
                                            point(tab1.center().x, tab1.center().y),
                                            SEGMENTED_BG,
                                        );
                                    }
                                    "pagination" => {
                                        let prev = window
                                            .find(ElementId::from("prev"))
                                            .bounds();
                                        expect_pixel(
                                            window,
                                            cx,
                                            point(prev.left() + px(3.), prev.top() + px(3.)),
                                            WINDOW_BG,
                                        );
                                    }
                                    "tooltip" => {
                                        let image = window
                                            .render_to_image()
                                            .expect("悬浮提示 render_to_image 失败");
                                        #[expect(
                                            clippy::cast_precision_loss,
                                            reason = "像素坐标换算比例，个位数精度足够"
                                        )]
                                        let scale =
                                            image.width() as f32 / window.viewport_size().width.as_f32();
                                        let mut ink_min_y = u32::MAX;
                                        let mut ink_max_y = 0;
                                        let mut ink_min_x = u32::MAX;
                                        let mut ink_max_x = 0;
                                        for y in 0..image.height() {
                                            for x in 0..image.width() {
                                                let [r, g, b, _] = image.get_pixel(x, y).0;
                                                if i32::from(r).abs_diff(17) <= 12
                                                    && i32::from(g).abs_diff(24) <= 12
                                                    && i32::from(b).abs_diff(39) <= 12
                                                {
                                                    ink_min_x = ink_min_x.min(x);
                                                    ink_max_x = ink_max_x.max(x);
                                                    ink_min_y = ink_min_y.min(y);
                                                    ink_max_y = ink_max_y.max(y);
                                                }
                                            }
                                        }
                                        assert!(
                                            ink_max_y > ink_min_y,
                                            "悬浮提示墨底未渲染"
                                        );
                                        #[expect(
                                            clippy::cast_precision_loss,
                                            reason = "像素计数转比例，个位数精度足够"
                                        )]
                                        let height_px =
                                            (ink_max_y - ink_min_y + 1) as f32 / scale;
                                        assert!(
                                            (12. ..=26.).contains(&height_px),
                                            "墨底白字 12px 提示高度应紧凑，实际 {height_px}"
                                        );
                                        let mut white_text = false;
                                        let pad = 4;
                                        for y in ink_min_y + pad..ink_max_y.saturating_sub(pad) {
                                            for x in ink_min_x + pad..ink_max_x.saturating_sub(pad)
                                            {
                                                let [r, g, b, _] = image.get_pixel(x, y).0;
                                                if r > 230 && g > 230 && b > 230 {
                                                    white_text = true;
                                                }
                                            }
                                        }
                                        assert!(
                                            white_text,
                                            "悬浮提示应为白字（墨底 {ink_min_x}..{ink_max_x},{ink_min_y}..{ink_max_y}）"
                                        );
                                    }
                                    _ => {}
                                }
                            })
                            .expect("组件取色断言失败");
                        handle
                            .update(cx, |_, window, _| window.remove_window())
                            .expect("关闭组件走查窗口失败");
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(50))
                            .await;
                    }
                    done.set(true);
                })
                .detach();
            }),
        }
    };
    let wait_done = settle_when("全部组件取色断言收敛", move |_, _, _| done.get());
    scenario_at(WALKTHROUGH_SIZE, "theme-components", vec![run_showcase, wait_done])
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        theme_components_scenario(),
    ]
}
