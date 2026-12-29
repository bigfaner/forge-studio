//! 右栏工人态 L4（ui-usage §1.3）：`dispatch_events · 专家` 头 + `× 关闭`、
//! 键值（状态 / 任务 / 会话号 / 开始时间）与「事件流」列表（工具名 + 时间 /
//! stream=… / 详情块）。数据来自 3.2 的 `worker_detail` 装配，本模块只装饰。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, TestSupportExt as _, WeakEntity, div, px,
};

use forge_dispatch::studio_read::WorkerCard;

use crate::common::widgets::pill;
use crate::pages::project::config::ins_box;
use crate::pages::project::overview::{OverviewEvent, OverviewPage, active_status_variant};
use crate::pages::project::overview_data::WorkerDetailView;

fn kv_value(cx: &App, value: impl Into<SharedString>) -> AnyElement {
    let theme = cx.theme();
    div()
        .min_w_0()
        .text_ellipsis()
        .whitespace_nowrap()
        .font_family(theme.mono_font_family.clone())
        .text_size(px(12.))
        .child(value.into())
        .into_any_element()
}

fn trace_row(cx: &App, ix: usize, tool: &str, at: &str, stream: &str, detail: &str) -> AnyElement {
    let theme = cx.theme();
    div()
        .id(ElementId::Name(SharedString::from(format!(
            "ov-wi-trace-{ix}"
        ))))
        .test_support()
        .w_full()
        .flex_col()
        .py(px(6.))
        .border_b_1()
        .border_color(theme.border)
        .text_size(px(12.))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .font_family(theme.mono_font_family.clone())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(tool.to_owned()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(px(11.))
                        .text_color(theme.muted_foreground)
                        .child(crate::common::labels::time_label(at)),
                ),
        )
        .child(
            div()
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.))
                .text_color(theme.muted_foreground)
                .child(format!("stream={stream}")),
        )
        .child(
            div()
                .mt(px(4.))
                .py(px(6.))
                .px(px(8.))
                .rounded(theme.radius)
                .bg(theme.background)
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.))
                .text_color(theme.muted_foreground)
                .child(detail.to_owned()),
        )
        .into_any_element()
}

/// 工人态整列：头部专家标签来自工人分段行集（会话号对行），键值与事件流来自
/// `worker_detail` 读面；detail 未就绪显示「载入中」。
pub fn worker_inspector(
    cx: &App,
    page: &WeakEntity<OverviewPage>,
    expert: &str,
    detail: Option<&WorkerDetailView>,
) -> AnyElement {
    let theme = cx.theme();
    let head = worker_head(cx, page, expert);
    let Some(detail) = detail else {
        return div()
            .id("ov-wi")
            .test_support()
            .w_full()
            .flex_col()
            .child(head)
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(theme.muted_foreground)
                    .child("载入中"),
            )
            .into_any_element();
    };
    div()
        .id("ov-wi")
        .test_support()
        .w_full()
        .flex_col()
        .child(head)
        .child(kv_box(cx, detail))
        .child(events_box(cx, detail))
        .into_any_element()
}

fn worker_head(cx: &App, page: &WeakEntity<OverviewPage>, expert: &str) -> AnyElement {
    let theme = cx.theme();
    let close = gpui_kit::component::button::Button::new("ov-wi-close")
        .xsmall()
        .ghost()
        .label("× 关闭")
        .on_click({
            let page = page.clone();
            move |_: &ClickEvent, window, cx: &mut App| {
                page.update(cx, |page, cx| {
                    page.handle_event(&OverviewEvent::CloseWorker, window, cx);
                })
                .ok();
            }
        });
    div()
        .w_full()
        .pb(px(9.))
        .mb(px(10.))
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(format!("dispatch_events · {expert}")),
                )
                .child(close),
        )
        .into_any_element()
}

fn kv_box(cx: &App, detail: &WorkerDetailView) -> AnyElement {
    let theme = cx.theme();
    ins_box(
        cx,
        "ov-wi-kv",
        "调度运行态",
        None,
        [
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .py(px(4.))
                .border_b_1()
                .border_color(theme.border)
                .text_size(px(12.))
                .child(div().text_color(theme.muted_foreground).child("状态"))
                .child(div().child(pill(
                    cx,
                    active_status_variant(&detail.status),
                    detail.status.clone(),
                )))
                .into_any_element(),
            kv_value_box(cx, "任务", kv_value(cx, detail.task_id.clone())),
            kv_value_box(cx, "会话号", kv_value(cx, detail.session_id.clone())),
            kv_value_box(
                cx,
                "开始时间",
                kv_value(cx, crate::common::labels::time_label(&detail.started_at)),
            ),
        ],
    )
}

fn events_box(cx: &App, detail: &WorkerDetailView) -> AnyElement {
    let theme = cx.theme();
    let event_rows: Vec<AnyElement> = if detail.events.is_empty() {
        vec![
            div()
                .w_full()
                .py(px(2.))
                .text_size(px(11.5))
                .text_color(theme.muted_foreground)
                .child("暂无事件")
                .into_any_element(),
        ]
    } else {
        detail
            .events
            .iter()
            .enumerate()
            .map(|(ix, event)| {
                trace_row(cx, ix, &event.tool, &event.at, &event.stream, &event.detail)
            })
            .collect()
    };
    ins_box(cx, "ov-wi-events", "事件流", None, event_rows)
}

fn kv_value_box(cx: &App, key: &str, value: AnyElement) -> AnyElement {
    let theme = cx.theme();
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.))
        .py(px(4.))
        .border_b_1()
        .border_color(theme.border)
        .text_size(px(12.))
        .child(
            div()
                .text_color(theme.muted_foreground)
                .child(key.to_owned()),
        )
        .child(value)
        .into_any_element()
}

/// 会话号 → 专家显示名：工人分段行集内按会话查行（读面无独立专家读缝，不猜）。
#[must_use]
pub fn expert_label_of(workers: &[WorkerCard], session_id: &str) -> String {
    workers
        .iter()
        .find(|worker| worker.session_id == session_id)
        .map_or_else(String::new, |worker| worker.expert.clone())
}
