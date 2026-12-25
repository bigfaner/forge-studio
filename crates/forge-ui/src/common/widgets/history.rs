//! 修订记录卡（ui-usage §3.3）：透视 / 里程碑 / 规格详情三页复用。
//! 行 = from 状态 pill → to 状态 pill（复核行为 review · passed/failed pill），
//! 下一行备注，右侧操作者 pill + 时间（等宽）。数据已由页面模块转换完毕，
//! 状态 pill 的词与色由调用方给（`PillVariant`），此处不接内核类型。

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, TestSupportExt as _, div, px,
};

use super::{PillVariant, head_count, pill_preset, section_block};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryVerdict {
    Passed,
    Failed,
}

#[derive(Clone, Debug)]
pub struct HistoryPill {
    pub variant: PillVariant,
    pub label: SharedString,
}

#[derive(Clone, Debug)]
pub enum HistoryLine {
    Transition { from: HistoryPill, to: HistoryPill },
    Review { verdict: HistoryVerdict },
}

#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub line: HistoryLine,
    pub note: Option<SharedString>,
    pub actor: SharedString,
    pub time: SharedString,
}

/// 一条记录行：左 pills（+备注行），右操作者 pill + 时间。
#[must_use]
fn anchored(id: SharedString, tag: gpui_kit::component::tag::Tag) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .flex_shrink_0()
        .child(tag)
        .into_any_element()
}

#[must_use]
fn history_row(cx: &App, ix: usize, entry: &HistoryEntry, last: bool) -> AnyElement {
    let mono = cx.theme().mono_font_family.clone();
    let tx2 = cx.theme().secondary_foreground;
    let tx4 = gpui_kit::rgb(crate::theme::TX_PLACEHOLDER);
    let pills = match &entry.line {
        HistoryLine::Transition { from, to } => h_flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(anchored(
                SharedString::from(format!("history-from-{ix}")),
                pill_preset(from.variant).tag().child(from.label.clone()),
            ))
            .child(div().text_size(px(12.5)).text_color(tx4).child("→"))
            .child(anchored(
                SharedString::from(format!("history-to-{ix}")),
                pill_preset(to.variant).tag().child(to.label.clone()),
            )),
        HistoryLine::Review { verdict } => {
            let (variant, word) = match verdict {
                HistoryVerdict::Passed => (PillVariant::Green, "passed"),
                HistoryVerdict::Failed => (PillVariant::Red, "failed"),
            };
            h_flex().items_center().child(anchored(
                SharedString::from(format!("history-verdict-{ix}")),
                pill_preset(variant)
                    .tag()
                    .child(SharedString::from(format!("review · {word}"))),
            ))
        }
    };
    let mut main = v_flex().min_w_0().gap(px(4.)).child(pills);
    if let Some(note) = &entry.note {
        main = main.child(
            div()
                .id(SharedString::from(format!("history-note-{ix}")))
                .test_support()
                .text_size(px(12.))
                .text_color(tx2)
                .child(note.clone()),
        );
    }
    h_flex()
        .id(SharedString::from(format!("history-row-{ix}")))
        .test_support()
        .w_full()
        .items_start()
        .justify_between()
        .gap(px(12.))
        .py(px(9.))
        .px(px(14.))
        .when(!last, |row| {
            row.border_b_1().border_color(cx.theme().border)
        })
        .child(main)
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(8.))
                .child(
                    div().font_family(mono.clone()).child(anchored(
                        SharedString::from(format!("history-actor-{ix}")),
                        pill_preset(PillVariant::Gray)
                            .tag()
                            .child(entry.actor.clone()),
                    )),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("history-time-{ix}")))
                        .test_support()
                        .font_family(mono)
                        .text_size(px(11.5))
                        .text_color(tx4)
                        .child(entry.time.clone()),
                ),
        )
        .into_any_element()
}

/// 修订记录卡：`section_block`「修订记录」+「N 条」计数；空态「现状句——指引」
///（ui-usage 空态表：复核或流转后出现，无界面可点下一步，不下发死按钮）。
#[must_use]
pub fn history_card(cx: &App, entries: &[HistoryEntry]) -> AnyElement {
    let body: AnyElement = if entries.is_empty() {
        // 空态（ui-usage 空态表机械判据：至少一个可点入口）：现状句 + 说明入口。
        crate::common::widgets::empty_next(
            cx,
            "history-empty-line",
            "暂无修订记录",
            Some(
                crate::common::widgets::next_step_button("history-empty-how", "记录怎么产生")
                    .on_click(|_, window, cx| {
                        window.push_notification(
                            Notification::info(
                                "修订记录由复核与流转写入——在对话里让 agent 复核或流转规格即可",
                            ),
                            cx,
                        );
                    })
                    .into_any_element(),
            ),
        )
    } else {
        v_flex()
            .w_full()
            .children(
                entries
                    .iter()
                    .enumerate()
                    .map(|(ix, entry)| history_row(cx, ix, entry, ix + 1 == entries.len())),
            )
            .into_any_element()
    };
    section_block(
        cx,
        "修订记录",
        head_count(cx, "history-count", format!("{} 条", entries.len())),
        body,
    )
}
