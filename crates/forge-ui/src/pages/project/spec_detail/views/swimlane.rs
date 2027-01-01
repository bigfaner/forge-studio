use super::super::*;

use super::view_body;
use gpui_kit::Pixels;

const SWIM_LANE_TITLES: [&str; 4] = ["待办", "进行中", "阻塞 / 中断", "已完成"];
const SWIM_MIN_WIDTH: Pixels = px(880.);

impl SpecDetailPage {
    /// 泳道「展开更多」：点一次逐批放量一批（上限 = 最长列）。
    pub fn expand_swimlane(&mut self, cx: &mut Context<Self>) {
        let longest = self.projection.as_ref().map_or(0, |projection| {
            projection.swimlane.iter().map(Vec::len).max().unwrap_or(0)
        });
        let next = expanded_limit(self.swim_limit, longest);
        if next != self.swim_limit {
            self.swim_limit = next;
            cx.notify();
        }
    }
}

fn swim_lane_header(
    lane_index: usize,
    lane_len: usize,
    theme: &gpui_kit::component::theme::Theme,
) -> impl IntoElement {
    h_flex()
        .id(ElementId::from(SharedString::from(format!(
            "sd-swim-col-h-{lane_index}"
        ))))
        .test_support()
        .items_center()
        .justify_between()
        .px(px(2.))
        .child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(SWIM_LANE_TITLES[lane_index]),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(theme.muted_foreground)
                .child(lane_len.to_string()),
        )
}

/// 泳道列头行：常驻滚动区上方（吸顶）——列头不随 sd-canvas 滚出视口。
/// 四列 flex_1 等分，与滚动区卡列同口径。
pub(in super::super) fn swimlane_heads(
    cx: &App,
    lanes: Option<&[Vec<Task>; 4]>,
) -> Option<AnyElement> {
    let lanes = lanes?;
    let theme = cx.theme();
    let heads = h_flex()
        .id("sd-view-swim-heads")
        .test_support()
        .w_full()
        .items_start()
        .gap(px(8.))
        .children(lanes.iter().enumerate().map(|(lane_index, lane)| {
            let empty = lane.is_empty();
            let shell = v_flex()
                .id(ElementId::from(SharedString::from(format!(
                    "sd-swim-col-{lane_index}"
                ))))
                .test_support();
            let shell = shell.flex_1().flex_basis(px(0.)).min_w_0();
            let shell = if empty {
                shell.px(px(8.)).pt(px(8.)).pb(px(6.))
            } else {
                shell
                    .bg(theme.muted)
                    .rounded_t(px(7.))
                    .px(px(8.))
                    .pt(px(8.))
                    .pb(px(6.))
            };
            shell.child(swim_lane_header(lane_index, lane.len(), theme))
        }));
    Some(
        div()
            .w_full()
            .px(px(16.))
            .child(
                div()
                    .w_full()
                    .bg(theme.popover)
                    .border_x_1()
                    .border_color(theme.border)
                    .px(px(14.))
                    .pt(px(10.))
                    .child(heads),
            )
            .into_any_element(),
    )
}

/// 泳道横向滚动框：卡片头、列头行与垂直滚动区同处一个横向滚动容器，窄屏整体横滚、列头仍吸顶。
pub(in super::super) fn swimlane_frame(
    card_head: impl IntoElement,
    heads: Option<AnyElement>,
    canvas: impl IntoElement,
) -> AnyElement {
    div()
        .id("sd-swim-frame")
        .test_support()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .overflow_x_scrollbar()
        .child(
            v_flex()
                .w_full()
                .h_full()
                .min_w(SWIM_MIN_WIDTH)
                .child(card_head)
                .children(heads)
                .child(canvas),
        )
        .into_any_element()
}

/// 泳道视图（ui-usage §3.4）：四列灰底卡容器，卡片 = 连线任务卡同源组件
/// （wire_card），列窗口同 DAG 口径（NODE_BATCH / expanded_limit）。
/// 列头在 swimlane_heads 吸顶行；空泳道滚动区只占定宽位，头部一行在吸顶行。
pub(in super::super) fn swimlane_body(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    lanes: Option<&[Vec<Task>; 4]>,
    limit: usize,
) -> AnyElement {
    swimlane_body_inner(cx, Some(page), lanes, limit)
}

fn swimlane_body_inner(
    cx: &App,
    page: Option<&WeakEntity<SpecDetailPage>>,
    lanes: Option<&[Vec<Task>; 4]>,
    limit: usize,
) -> AnyElement {
    let theme = cx.theme();
    let Some(lanes) = lanes else {
        return view_body(cx, SpecView::Swimlane);
    };
    let columns = lanes.iter().enumerate().map(|(lane_index, lane)| {
        let page = page.cloned();
        v_flex()
            .id(ElementId::from(SharedString::from(format!(
                "sd-swim-body-col-{lane_index}"
            ))))
            .test_support()
            .flex_1()
            .flex_basis(px(0.))
            .min_w_0()
            .bg(theme.muted)
            .rounded_b(px(7.))
            .px(px(8.))
            .when(!lane.is_empty(), |column| column.pt(px(2.)).pb(px(8.)))
            .gap(px(8.))
            .children(
                lane.iter()
                    .take(limit)
                    .map(|task| swim_card(task, page.as_ref(), theme)),
            )
            .into_any_element()
    });
    let total: usize = lanes.iter().map(Vec::len).sum();
    let shown: usize = lanes.iter().map(|lane| lane.len().min(limit)).sum();
    let mut body = h_flex()
        .id("sd-view-swimlane")
        .test_support()
        .w_full()
        .flex_col()
        .gap(px(8.))
        .pt(px(0.))
        .pb(px(12.))
        .px(px(14.))
        .child(
            h_flex()
                .w_full()
                .items_start()
                .gap(px(8.))
                .children(columns),
        );
    if total > shown {
        body = body.child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme.muted_foreground)
                        .child(format!("共 {total} 张卡，已显示 {shown}")),
                )
                .child(
                    Button::new("sd-swim-more")
                        .ghost()
                        .xsmall()
                        .label(format!("展开更多（还有 {} 个）", total - shown))
                        .on_click({
                            let page = page.cloned();
                            move |_, _, cx| {
                                if let Some(page) = &page {
                                    page.update(cx, SpecDetailPage::expand_swimlane).ok();
                                }
                            }
                        }),
                ),
        );
    }
    body.into_any_element()
}

/// 泳道任务卡：与 AC 连线任务卡共用 wire_card 行装配（ui-shape §0.2），
/// 首行 local_id + 标题、次行专家 + 状态胶囊；点击写任务详情弹窗目标。
fn swim_card(
    task: &Task,
    page: Option<&WeakEntity<SpecDetailPage>>,
    theme: &gpui_kit::component::theme::Theme,
) -> impl IntoElement {
    let element_id = ElementId::from(SharedString::from(format!(
        "sd-swim-card-{}",
        task.local_id
    )));
    let task_id = task.id.clone();
    let page = page.cloned();
    let status = crate::common::labels::task_status_label(&task.status);
    div()
        .id(element_id)
        .test_support()
        .w_full()
        .cursor_pointer()
        .overflow_hidden()
        .rounded(px(8.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .px(px(11.))
        .py(px(9.))
        .on_click(move |_, _, cx| {
            if let Some(page) = &page {
                page.update(cx, |page: &mut SpecDetailPage, cx| {
                    if page.task_dialog_target.as_deref() != Some(task_id.as_str()) {
                        page.task_dialog_target = Some(task_id.clone());
                        cx.notify();
                    }
                })
                .ok();
            }
        })
        .children(wire_task_card_rows(
            &WireTaskCardFace {
                id_prefix: &format!("sd-swim-card-{}", task.local_id),
                label: &task.local_id,
                title: &task.title,
                meta: task.expert.as_deref(),
                pill: Some((status.variant, status.label)),
            },
            theme,
        ))
}

#[cfg(test)]
mod tests {
    use gpui_kit::test::TestWindowExt as _;

    use super::*;

    struct SwimProbe([Vec<Task>; 4]);

    impl Render for SwimProbe {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let theme = cx.theme();
            let card_head = div().px(px(16.)).mt(px(12.)).child(div().h(px(36.)));
            let canvas = v_flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .px(px(16.))
                .pb(px(14.))
                .child(
                    v_flex()
                        .w_full()
                        .flex_shrink_0()
                        .bg(theme.popover)
                        .border_b_1()
                        .border_x_1()
                        .border_color(theme.border)
                        .rounded_b(theme.radius_lg)
                        .overflow_hidden()
                        .child(swimlane_body_inner(cx, None, Some(&self.0), 20)),
                )
                .overflow_y_scrollbar();
            v_flex().size_full().child(swimlane_frame(
                card_head,
                swimlane_heads(cx, Some(&self.0)),
                canvas,
            ))
        }
    }

    #[gpui_kit::test]
    fn swimlane_header_and_body_columns_have_identical_bounds(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let completed: Vec<Task> = (1..=13)
            .map(|ix| Task {
                id: format!("t-{ix}"),
                slug: "sd".to_owned(),
                local_id: format!("1.{ix}"),
                title: "实现 McpFormat::OpenCodeJson 读写、JSONC 兼容与 mcp_page 穷举适配"
                    .to_owned(),
                status: "completed".to_owned(),
                expert: Some("feature-builder".to_owned()),
                deps: Vec::new(),
                waiting_on_me: Vec::new(),
            })
            .collect();
        let lanes = [Vec::new(), Vec::new(), Vec::new(), completed];
        let window_cx = cx.add_window(|window, cx| {
            let view = cx.new(|_| SwimProbe(lanes.clone()));
            gpui_kit::component::Root::new(view, window, cx)
        });
        cx.update_window(window_cx.into(), |_, window, cx| {
            window.render_frame(cx);
            for col in 0..4 {
                let head = window
                    .try_find(ElementId::from(SharedString::from(format!(
                        "sd-swim-col-{col}"
                    ))))
                    .expect("swim head col")
                    .bounds();
                let body = window
                    .try_find(ElementId::from(SharedString::from(format!(
                        "sd-swim-body-col-{col}"
                    ))))
                    .expect("swim body col")
                    .bounds();
                assert!(
                    (head.origin.x - body.origin.x).abs() < px(0.5)
                        && (head.size.width - body.size.width).abs() < px(0.5),
                    "col {col} mismatch: head={head:?} vs body={body:?}"
                );
            }
        })
        .expect("verify swimlane column bounds");
    }
}
