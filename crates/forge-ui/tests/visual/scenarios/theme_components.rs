//! Studio 主题逐组件取色走查（按钮、输入、标签、分页、页签）。

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::support::{WALKTHROUGH_SIZE, scenario_at};

use forge_ui::common::charts::{
    DONUT_SIZE_PX, DonutChart, DonutSlice, TypeBar, TypeBarChart, type_bar_window,
};
use gpui_kit::AppContext as _;
use gpui_kit::SharedString;
use gpui_kit::component::input::InputState;
use gpui_kit::component::v_flex;
use gpui_kit::rgb;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, IntoElement, Pixels, Render, Size, Window, point,
    px,
};

use crate::harness::{
    Anchor, Rgb, Scenario, Step, click as raw_click, expect_pixel, frame, output_dir, settle_when,
    snapshot, track_bg_task,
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
                .bg(rgb(0xff_ff_ff))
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

fn check_theme_probe(
    window: &mut Window,
    cx: &mut App,
    element: &'static str,
    dx: Pixels,
    dy: Pixels,
    expected: Rgb,
) -> Result<(), String> {
    let bounds = window
        .try_find(ElementId::from(element))
        .ok_or_else(|| format!("取色探针元素 {element} 不在元素树中"))?
        .bounds();
    expect_pixel(
        window,
        cx,
        point(bounds.left() + dx, bounds.top() + dy),
        expected,
    );
    Ok(())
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
    const TAG_DANGER_BG: Rgb = (0xb9, 0x1c, 0x1c);
    const INPUT_BORDER: Rgb = (0xd4, 0xd8, 0xdf);
    // 主题 token `tab_bar.segmented.background` = #e5e7eb，实测与 token 一致。
    const SEGMENTED_BG: Rgb = (0xe5, 0xe7, 0xeb);
    const SURFACE: Rgb = (0xff, 0xff, 0xff);

    let result: Rc<RefCell<Option<Result<(), String>>>> = Rc::default();
    let run_showcase = {
        let result = Rc::clone(&result);
        Step::Act {
            describe: "逐组件开窗：取色探针 + 单组件截图",
            action: Box::new(move |_, _, cx| {
                let result = Rc::clone(&result);
                let task = cx.spawn(async move |cx| {
                    let outcome: Result<(), String> = async {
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
                            let (handle, _view) = opening
                                .await
                                .map_err(|error| format!("组件走查窗口未打开：{error}"))?;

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
                                .map_err(|error| format!("组件走查窗口首帧失败：{error}"))?;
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
                                    .map_err(|error| format!("等待组件就绪失败：{error}"))?;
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
                                    .map_err(|error| format!("入场动画后重绘失败：{error}"))?;
                            }
                            let step_result = handle
                                .update(cx, |_, window, cx| {
                                    frame(window, cx);
                                    snapshot(
                                        window,
                                        cx,
                                        &output_dir(),
                                        "theme-components",
                                        snapshot_name,
                                    );
                                    match kind {
                                        "button" => {
                                            check_theme_probe(window, cx, "theme-btn-primary", px(5.), px(4.), INK)?;
                                            check_theme_probe(window, cx, "theme-btn-ghost", px(4.), px(4.), WINDOW_BG)?;
                                            check_theme_probe(window, cx, "theme-btn-danger", px(5.), px(4.), DANGER_SOLID)?;
                                            check_theme_probe(window, cx, "theme-btn-success", px(5.), px(4.), SUCCESS_SOLID)?;
                                            check_theme_probe(window, cx, "theme-btn-warning", px(5.), px(4.), WARNING_SOLID)?;
                                        }
                                        "tag" => {
                                            check_theme_probe(window, cx, "theme-tag-neutral", px(4.), px(4.), SURFACE)?;
                                            check_theme_probe(window, cx, "theme-tag-warning", px(4.), px(4.), TAG_WARNING_BG)?;
                                            check_theme_probe(window, cx, "theme-tag-success", px(4.), px(4.), TAG_SUCCESS_BG)?;
                                            check_theme_probe(window, cx, "theme-tag-danger", px(4.), px(4.), TAG_DANGER_BG)?;
                                        }
                                        "input" => {
                                            check_theme_probe(window, cx, "theme-input", px(40.), px(30.), SURFACE)?;
                                            check_theme_probe(window, cx, "theme-input", px(40.), px(24.5), INPUT_BORDER)?;
                                        }
                                        "dialog" => {
                                            check_theme_probe(window, cx, "surface", px(100.), px(60.), SURFACE)?;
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
                                                .try_find(ElementId::from("prev"))
                                                .ok_or_else(|| "分页 prev 按钮不在元素树中".to_owned())?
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
                                                .map_err(|error| format!("悬浮提示 render_to_image 失败：{error}"))?;
                                            #[expect(
                                                clippy::cast_precision_loss,
                                                reason = "像素坐标换算比例，个位数精度足够"
                                            )]
                                            let scale = image.width() as f32
                                                / window.viewport_size().width.as_f32();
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
                                            crate::harness::probe!(
                                                ink_max_y > ink_min_y,
                                                "悬浮提示墨底未渲染"
                                            );
                                            #[expect(
                                                clippy::cast_precision_loss,
                                                reason = "像素计数转比例，个位数精度足够"
                                            )]
                                            let height_px =
                                                (ink_max_y - ink_min_y + 1) as f32 / scale;
                                            crate::harness::probe!(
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
                                            crate::harness::probe!(
                                                white_text,
                                                "悬浮提示应为白字（墨底 {ink_min_x}..{ink_max_x},{ink_min_y}..{ink_max_y}）"
                                            );
                                        }
                                        _ => {}
                                    }
                                    Ok::<(), String>(())
                                })
                                .map_err(|error| format!("组件取色更新失败：{error}"))?;
                            let _ = handle.update(cx, |_, window, _| window.remove_window());
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(50))
                                .await;
                            step_result?;
                        }
                        Ok(())
                    }
                    .await;
                    *result.borrow_mut() = Some(outcome);
                });
                track_bg_task(task);
            }),
        }
    };
    let wait_done = settle_when("全部组件取色断言收敛", {
        let result = Rc::clone(&result);
        move |_, _, _| result.borrow().is_some()
    });
    let verify = Step::ExpectState(Box::new(move |_, _, _| match result.borrow_mut().take() {
        Some(Ok(())) => {}
        Some(Err(message)) => panic!("{message}"),
        None => panic!("theme-components 后台任务未回传结果"),
    }));
    scenario_at(
        WALKTHROUGH_SIZE,
        "theme-components",
        vec![run_showcase, wait_done, verify],
    )
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        theme_components_scenario(),
        donut_scenario(),
        type_bar_scenario(),
    ]
}

const SHOWCASE_SIZE: Size<Pixels> = Size {
    width: px(640.),
    height: px(400.),
};

const BAR_CONTAINER_WIDTH: f32 = 560.0;

const DIM_AMBER_DOT: Rgb = (238, 194, 143);

struct ChartsShowcase {
    kind: &'static str,
    selected: Rc<Cell<Option<usize>>>,
    bar_click: Rc<Cell<Option<usize>>>,
    donut: Option<Entity<DonutChart>>,
    bar: Option<Entity<TypeBarChart>>,
}

fn donut_slices() -> Vec<DonutSlice> {
    use forge_ui::theme::{DOT_AMBER, DOT_GREEN, DOT_NEUTRAL, DOT_RED, dot_color};
    vec![
        DonutSlice {
            label: "待修复".into(),
            count: 4,
            color: dot_color(DOT_RED),
        },
        DonutSlice {
            label: "已修复".into(),
            count: 2,
            color: dot_color(DOT_GREEN),
        },
        DonutSlice {
            label: "无法复现".into(),
            count: 0,
            color: dot_color(DOT_AMBER),
        },
        DonutSlice {
            label: "已关闭".into(),
            count: 3,
            color: dot_color(DOT_NEUTRAL),
        },
    ]
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "合成计数是个位数小整数，usize→u32 无精度损失"
)]
fn type_bars(total: usize) -> Vec<TypeBar> {
    (0..total)
        .map(|index| TypeBar {
            name: SharedString::from(format!("类型{index:02}")),
            count: (index % 7 + 1) as u32,
        })
        .collect()
}

impl ChartsShowcase {
    fn new(kind: &'static str) -> Self {
        Self {
            kind,
            selected: Rc::new(Cell::new(None)),
            bar_click: Rc::new(Cell::new(None)),
            donut: None,
            bar: None,
        }
    }
}

impl Render for ChartsShowcase {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::InteractiveElement as _;
        use gpui_kit::ParentElement as _;
        use gpui_kit::Styled as _;
        use gpui_kit::TestSupportExt as _;
        use gpui_kit::div;

        if self.kind == "donut" {
            if self.donut.is_none() {
                let selected = Rc::clone(&self.selected);
                self.donut = Some(cx.new(|_| {
                    DonutChart::new("donut-status", donut_slices()).on_select(move |index, _, _| {
                        selected.set(Some(index));
                    })
                }));
            }
            let donut = self.donut.clone().expect("环形图已建");
            div()
                .id("donut-showcase")
                .test_support()
                .p(px(24.))
                .bg(rgb(0xff_ff_ff))
                .child(donut)
                .into_any_element()
        } else {
            if self.bar.is_none() {
                let bar_click = Rc::clone(&self.bar_click);
                let (shown, hidden) = type_bar_window(BAR_CONTAINER_WIDTH, &type_bars(25));
                self.bar = Some(cx.new(|_| {
                    TypeBarChart::new("type-bar", shown)
                        .overflow(hidden)
                        .on_bar_click(move |index, _, _| bar_click.set(Some(index)))
                }));
            }
            let bar = self.bar.clone().expect("柱图已建");
            div()
                .id("bar-showcase")
                .test_support()
                .p(px(24.))
                .bg(rgb(0xff_ff_ff))
                .child(div().w(px(BAR_CONTAINER_WIDTH)).child(bar))
                .into_any_element()
        }
    }
}

async fn open_showcase(
    cx: &mut gpui_kit::AsyncApp,
    kind: &'static str,
    configure: Box<dyn FnOnce(&mut ChartsShowcase)>,
) -> Result<gpui_kit::AnyWindowHandle, String> {
    let opening = cx.update(|cx| {
        let mut view = ChartsShowcase::new(kind);
        configure(&mut view);
        gpui_kit::open_window(
            forge_ui::studio_window_options(SHOWCASE_SIZE),
            cx,
            |window, cx| {
                let view = cx.new(|_| view);
                cx.new(|cx| gpui_kit::component::Root::new(view, window, cx))
            },
        )
    });
    let (handle, _view) = opening
        .await
        .map_err(|error| format!("组件走查窗口未打开：{error}"))?;
    handle
        .update(cx, |_, window, cx| frame(window, cx))
        .map_err(|error| format!("组件走查窗口首帧失败：{error}"))?;
    Ok(handle)
}

fn charts_scenario(
    name: &'static str,
    describe: &'static str,
    run: impl AsyncFnOnce(&mut gpui_kit::AsyncApp) -> Result<(), String> + 'static,
) -> Scenario {
    let result: Rc<RefCell<Option<Result<(), String>>>> = Rc::default();
    let run_result = Rc::clone(&result);
    let run_cell = Rc::new(RefCell::new(Some(run)));
    let act = Step::Act {
        describe,
        action: Box::new(move |_, _, cx| {
            let result = Rc::clone(&run_result);
            let run = run_cell
                .borrow_mut()
                .take()
                .expect("组件走查场景只执行一次");
            let task = cx.spawn(async move |cx| {
                let outcome = run(cx).await;
                *result.borrow_mut() = Some(outcome);
            });
            track_bg_task(task);
        }),
    };
    let wait = settle_when("组件断言收敛", {
        let result = Rc::clone(&result);
        move |_, _, _| result.borrow().is_some()
    });
    let verify = Step::ExpectState(Box::new(move |_, _, _| match result.borrow_mut().take() {
        Some(Ok(())) => {}
        Some(Err(message)) => panic!("{message}"),
        None => panic!("{name} 后台任务未回传结果"),
    }));
    scenario_at(WALKTHROUGH_SIZE, name, vec![act, wait, verify])
}

fn donut_scenario() -> Scenario {
    const DOT_RED_RGB: Rgb = (220, 38, 38);
    charts_scenario(
        "charts-donut",
        "开环形图走查窗：尺寸、零值淡显与命中回调",
        async |cx| {
            let selected = Rc::new(Cell::new(None));
            let handle = open_showcase(cx, "donut", {
                let selected = Rc::clone(&selected);
                Box::new(move |view| view.selected = selected)
            })
            .await?;
            let outcome = handle
                .update(cx, |_, window, cx| {
                    let pie = window
                        .try_find("donut-status-pie")
                        .ok_or_else(|| "donut-status-pie 不在元素树中".to_owned())?
                        .bounds();
                    if !((pie.size.width.as_f32() - DONUT_SIZE_PX).abs() < 0.5
                        && (pie.size.height.as_f32() - DONUT_SIZE_PX).abs() < 0.5)
                    {
                        return Err(format!("环形图应占 72px，实际 {pie:?}"));
                    }
                    let zero_row = window
                        .try_find("donut-status-legend-2")
                        .ok_or_else(|| "donut-status-legend-2 不在元素树中".to_owned())?
                        .bounds();
                    expect_pixel(
                        window,
                        cx,
                        point(zero_row.left() + px(10.), zero_row.center().y),
                        DIM_AMBER_DOT,
                    );
                    let first_row = window
                        .try_find("donut-status-legend-0")
                        .ok_or_else(|| "donut-status-legend-0 不在元素树中".to_owned())?
                        .bounds();
                    expect_pixel(
                        window,
                        cx,
                        point(first_row.left() + px(10.), first_row.center().y),
                        DOT_RED_RGB,
                    );
                    raw_click(
                        window,
                        &Anchor::At(point(pie.center().x + px(10.), pie.center().y - px(26.))),
                        cx,
                    );
                    if selected.get() != Some(0) {
                        return Err(format!(
                            "弧段点击应回调选中第一段（12 点钟顺时针），实测 {:?}",
                            selected.get()
                        ));
                    }
                    raw_click(window, &Anchor::At(first_row.center()), cx);
                    if selected.get() != Some(0) {
                        return Err(format!("图例行点击应回调下标 0，实测 {:?}", selected.get()));
                    }
                    let second_row = window
                        .try_find("donut-status-legend-1")
                        .ok_or_else(|| "donut-status-legend-1 不在元素树中".to_owned())?
                        .bounds();
                    raw_click(window, &Anchor::At(second_row.center()), cx);
                    if selected.get() != Some(1) {
                        return Err(format!("图例行点击应回调下标 1，实测 {:?}", selected.get()));
                    }
                    snapshot(window, cx, &output_dir(), "charts-donut", "donut-default");
                    Ok(())
                })
                .map_err(|error| format!("环形图走查更新失败：{error}"))?;
            let _ = handle.update(cx, |_, window, _| window.remove_window());
            outcome
        },
    )
}

fn type_bar_scenario() -> Scenario {
    charts_scenario(
        "charts-bar",
        "开柱图走查窗：溢出文案与柱命中回调",
        async |cx| {
            let bar_click = Rc::new(Cell::new(None));
            let handle = open_showcase(cx, "bar", {
                let bar_click = Rc::clone(&bar_click);
                Box::new(move |view| view.bar_click = bar_click)
            })
            .await?;
            let outcome = handle
                .update(cx, |_, window, cx| {
                    let overflow = window
                        .try_find("type-bar-overflow")
                        .ok_or_else(|| "25 类只显示 10 类时应出现溢出文案".to_owned())?;
                    if !(overflow.visible() && overflow.bounds().size.height > px(0.)) {
                        return Err("溢出文案应在场且可见".to_owned());
                    }
                    let plot = window
                        .try_find("type-bar-plot-area")
                        .ok_or_else(|| "type-bar-plot-area 不在元素树中".to_owned())?
                        .bounds();
                    if (plot.size.width.as_f32() - BAR_CONTAINER_WIDTH).abs() >= 0.5 {
                        return Err(format!(
                            "柱图应吃满容器宽 {BAR_CONTAINER_WIDTH}，实际 {plot:?}"
                        ));
                    }
                    let step = (BAR_CONTAINER_WIDTH - 32.0) / 10.0;
                    raw_click(
                        window,
                        &Anchor::At(point(plot.left() + px(32.0 + step * 2.5), plot.center().y)),
                        cx,
                    );
                    if bar_click.get() != Some(2) {
                        return Err(format!(
                            "柱点击应按带槽命中回调下标 2，实测 {:?}",
                            bar_click.get()
                        ));
                    }
                    snapshot(window, cx, &output_dir(), "charts-bar", "bar-overflow");
                    Ok(())
                })
                .map_err(|error| format!("柱图走查更新失败：{error}"))?;
            let _ = handle.update(cx, |_, window, _| window.remove_window());
            outcome
        },
    )
}
