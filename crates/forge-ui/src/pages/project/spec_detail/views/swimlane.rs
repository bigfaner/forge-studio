use super::super::*;

use super::view_body;

const SWIM_LANE_TITLES: [&str; 4] = ["待开始", "进行中", "阻塞", "已完成"];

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

/// 泳道视图（ui-usage §3.4）：容器间距 8、padding 12×14，列容器灰底圆角 7
/// 内边距 8、列头名称 + 计数；卡片 = 简版 NodeCard（9×11、圆角 8：id 等宽 +
/// 标题，无状态 pill、无专家 / 提交行），点击写任务详情弹窗目标（2.8 实现）。
/// 列窗口：各列默认渲染前 `limit` 张卡，超出时窗口头「展开更多」逐批放量
/// （wire::NODE_BATCH / expanded_limit，同 DAG 列窗口口径）。
pub(in super::super) fn swimlane_body(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    lanes: Option<&[Vec<TaskCard>; 4]>,
    limit: usize,
) -> AnyElement {
    let theme = cx.theme();
    let Some(lanes) = lanes else {
        return view_body(cx, SpecView::Swimlane);
    };
    let columns = lanes.iter().enumerate().map(|(lane_index, lane)| {
        let page = page.clone();
        v_flex()
            .id(ElementId::from(SharedString::from(format!(
                "sd-swim-col-{lane_index}"
            ))))
            .test_support()
            .flex_1()
            .min_w_0()
            .bg(theme.muted)
            .rounded(px(7.))
            .p(px(8.))
            .gap(px(8.))
            .child(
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
                            .child(lane.len().to_string()),
                    ),
            )
            .children(
                lane.iter()
                    .take(limit)
                    .map(|task| swim_card(task, &page, theme)),
            )
    });
    let total: usize = lanes.iter().map(Vec::len).sum();
    let shown: usize = lanes.iter().map(|lane| lane.len().min(limit)).sum();
    let mut body = h_flex()
        .id("sd-view-swimlane")
        .test_support()
        .w_full()
        .flex_col()
        .gap(px(8.))
        .py(px(12.))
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
                            let page = page.clone();
                            move |_, _, cx| {
                                page.update(cx, SpecDetailPage::expand_swimlane).ok();
                            }
                        }),
                ),
        );
    }
    body.into_any_element()
}

/// 简版 NodeCard：id 等宽 + 标题，无状态 pill、无专家 / 提交行（ui-usage §3.4）。
fn swim_card(
    task: &TaskCard,
    page: &WeakEntity<SpecDetailPage>,
    theme: &gpui_kit::component::theme::Theme,
) -> impl IntoElement {
    let element_id = ElementId::from(SharedString::from(format!(
        "sd-swim-card-{}",
        task.local_id
    )));
    let task_id = task.id.clone();
    let page = page.clone();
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
            page.update(cx, |page: &mut SpecDetailPage, cx| {
                if page.task_dialog_target.as_deref() != Some(task_id.as_str()) {
                    page.task_dialog_target = Some(task_id.clone());
                    cx.notify();
                }
            })
            .ok();
        })
        .child(
            div()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.))
                .text_color(theme.muted_foreground)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(task.local_id.clone()),
        )
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.foreground)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(task.title.clone()),
        )
}
