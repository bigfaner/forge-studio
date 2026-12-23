//! ListCap / Pager 列表分页组件走查。

use super::support::scenario;


use gpui_kit::AppContext as _;
use forge_ui::common::pager::PagerState;
use forge_ui::common::widgets;
use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{
    AnyElement, App, AsyncApp, Context, ElementId, Entity, IntoElement, Pixels, Render,
    SharedString, Size, Window, px,
};

use crate::harness::{
    Scenario, Step, frame,
    id, output_dir, settle_when, snapshot,
};
const LIST_CAP_SIZE: Size<Pixels> = Size {
    width: px(700.),
    height: px(820.),
};

type PagePick = Box<dyn Fn(&usize, &mut Window, &mut App)>;

struct ListCapShowcase {
    pager: PagerState,
    last_offset: u64,
}

struct CapCard {
    title: &'static str,
    count: &'static str,
    cap_id: &'static str,
    pager_id: &'static str,
    total: u64,
}

fn cap_row(n: u64) -> AnyElement {
    use gpui_kit::{
        InteractiveElement as _, ParentElement as _, Styled as _, TestSupportExt as _, div, px,
    };
    div()
        .id(SharedString::from(format!("cap-row-{n:02}")))
        .test_support()
        .w_full()
        .px(px(14.))
        .py(px(9.))
        .border_b_1()
        .child(format!("条目 {:02}", n + 1))
        .into_any_element()
}

impl CapCard {
    fn rows(&self, pager: &PagerState) -> Vec<AnyElement> {
        let w = forge_ui::common::pager::window(pager);
        let page_size = u64::try_from(pager.size).unwrap_or(u64::MAX);
        (w.offset..(w.offset + page_size).min(self.total))
            .map(cap_row)
            .collect()
    }

    fn render(&self, cx: &App, pager: &PagerState, on_page: PagePick) -> AnyElement {
        use gpui_kit::ParentElement as _;
        use gpui_kit::component::v_flex;

        widgets::section_block(
            cx,
            self.title,
            widgets::head_count(cx, format!("{}-count", self.cap_id), self.count)
                .into_any_element(),
            v_flex()
                .child(forge_ui::common::pager::list_cap(
                    self.cap_id,
                    self.rows(pager),
                ))
                .children(forge_ui::common::pager::pager_bar(
                    cx,
                    self.pager_id,
                    pager,
                    on_page,
                )),
        )
        .into_any_element()
    }
}

impl Render for ListCapShowcase {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_kit::component::ActiveTheme as _;
        use gpui_kit::component::v_flex;
        use gpui_kit::{ParentElement as _, Styled as _};

        let view = cx.entity();
        let pick_page: PagePick = Box::new(move |page, _, cx| {
            view.update(cx, |showcase, cx| {
                showcase.pager = showcase.pager.with_page(*page);
                showcase.last_offset = forge_ui::common::pager::window(&showcase.pager).offset;
                cx.notify();
            });
        });
        let multi = CapCard {
            title: "多页列表",
            count: "共 15 条",
            cap_id: "cap-one",
            pager_id: "pager-cap",
            total: 15,
        };
        let single = CapCard {
            title: "单页列表",
            count: "共 5 条",
            cap_id: "cap-two",
            pager_id: "pager-cap2",
            total: 5,
        };

        v_flex()
            .gap(px(20.))
            .p(px(24.))
            .bg(cx.theme().background)
            .child(multi.render(cx, &self.pager, pick_page))
            .child(single.render(cx, &PagerState::new(single.total), Box::new(|_, _, _| {})))
    }
}

fn cap_bounds(window: &Window, element: &'static str) -> gpui_kit::Bounds<Pixels> {
    window
        .try_find(ElementId::from(element))
        .unwrap_or_else(|| panic!("{element} 不在元素树中"))
        .bounds()
}

fn assert_list_cap_layout(window: &mut Window, cx: &mut App) {
    frame(window, cx);
    let cap_one = cap_bounds(window, "cap-one");
    let height = cap_one.size.height.as_f32();
    assert!(
        height > 100. && height <= 392.5,
        "两页列表容器应在 392px 内滚动，实测 {height}"
    );
    let pager_label = window
        .try_find(ElementId::from("pager-cap-label"))
        .expect("多页数据应渲染「第 i / n 页」分页条");
    assert!(
        window
            .try_find(ElementId::from("pager-cap2-label"))
            .is_none(),
        "单页数据不应渲染分页条"
    );
    assert!(
        pager_label.bounds().center().y > cap_one.center().y,
        "分页条应在列表容器下方"
    );
    snapshot(window, cx, &output_dir(), "list-cap", "list-cap");
}

fn assert_pager_page(
    window: &mut Window,
    view: &Entity<ListCapShowcase>,
    cx: &mut App,
    page: usize,
    offset: u64,
    // 翻回已截过图的页面时画面与既有截图字节相同，传 None 只留状态断言。
    shot: Option<&'static str>,
) {
    frame(window, cx);
    assert_eq!(view.read(cx).pager.page, page, "应在第 {page} 页");
    assert_eq!(
        view.read(cx).last_offset,
        offset,
        "第 {page} 页 offset 应为 {offset}"
    );
    if let Some(shot) = shot {
        snapshot(window, cx, &output_dir(), "list-cap", shot);
    }
}

async fn open_list_cap_window(
    view: &Entity<ListCapShowcase>,
    cx: &mut AsyncApp,
) -> gpui_kit::AnyWindowHandle {
    let opening = cx.update(|cx| {
        let root_view = view.clone();
        gpui_kit::open_window(
            forge_ui::studio_window_options(LIST_CAP_SIZE),
            cx,
            move |window, cx| cx.new(|cx| gpui_kit::component::Root::new(root_view, window, cx)),
        )
    });
    opening.await.expect("list-cap 走查窗口未打开").0
}

async fn run_list_cap(cx: &mut AsyncApp) {
    let view = cx.update(|cx| {
        cx.new(|_| ListCapShowcase {
            pager: PagerState::new(15),
            last_offset: 0,
        })
    });
    let handle = open_list_cap_window(&view, cx).await;
    handle
        .update(cx, |_, window, cx| frame(window, cx))
        .expect("list-cap 首帧失败");
    cx.background_executor()
        .timer(std::time::Duration::from_millis(100))
        .await;

    handle
        .update(cx, |_, window, cx| assert_list_cap_layout(window, cx))
        .expect("list-cap 布局断言失败");

    handle
        .update(cx, |_, window, cx| {
            crate::harness::click(window, &id("next"), cx);
        })
        .expect("点击下一页失败");
    handle
        .update(cx, |_, window, cx| {
            assert_pager_page(window, &view, cx, 2, 10, Some("list-cap-page2"));
        })
        .expect("下一页状态断言失败");

    handle
        .update(cx, |_, window, cx| {
            crate::harness::click(window, &id("next"), cx);
            frame(window, cx);
            assert_eq!(
                view.read(cx).last_offset,
                10,
                "末页下一页禁用，offset 不应再变化"
            );
            crate::harness::click(window, &id("prev"), cx);
        })
        .expect("末页禁用断言失败");
    handle
        .update(cx, |_, window, cx| {
            assert_pager_page(window, &view, cx, 1, 0, None);
        })
        .expect("上一页状态断言失败");

    handle
        .update(cx, |_, window, _| window.remove_window())
        .expect("关闭 list-cap 走查窗口失败");
    cx.background_executor()
        .timer(std::time::Duration::from_millis(50))
        .await;
}

fn list_cap_scenario() -> Scenario {
    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    let run_showcase = {
        let done = std::rc::Rc::clone(&done);
        Step::Act {
            describe: "ListCap 走查：容器高度、分页在场/缺席、首末禁用与 offset 断言",
            action: Box::new(move |_, _, cx| {
                let done = std::rc::Rc::clone(&done);
                cx.spawn(async move |cx| {
                    run_list_cap(cx).await;
                    done.set(true);
                })
                .detach();
            }),
        }
    };
    let wait_done = settle_when("list-cap 断言收敛", move |_, _, _| done.get());
    scenario("list-cap", vec![run_showcase, wait_done])
}

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        list_cap_scenario(),
    ]
}
