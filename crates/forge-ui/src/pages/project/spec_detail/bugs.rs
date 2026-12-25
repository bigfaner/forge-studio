use super::*;

use gpui_kit::base::TestTextExt as _;

use super::helpers::named_pill;

impl SpecDetailPage {
    /// Bug 行点击：装载 Bug 详情（缓存命中不重拉），成功置待开标记。
    pub fn open_bug_target(&mut self, bug_id: &str, cx: &mut Context<Self>) {
        match open_bug(&mut self.bug_cache, &self.reader, bug_id) {
            Ok(detail) => {
                self.bug_detail = Some(detail);
                self.bug_pending_open = true;
            }
            Err(_) => self.bug_pending_open = false,
        }
        cx.notify();
    }

    /// 同弹窗换 target：前序 pill 点击装载前序详情（缓存命中不重拉）。
    fn swap_bug_target(&mut self, bug_id: &str, cx: &mut Context<Self>) {
        if let Ok(detail) = open_bug(&mut self.bug_cache, &self.reader, bug_id) {
            self.bug_detail = Some(detail);
            cx.notify();
        }
    }
}

/// Bug 状态 pill：待修复红 / 已修复绿 / 无法复现琥珀 / 已关闭灰（同 common 口径）。
#[must_use]
pub(super) fn bug_status_pill(status: &str) -> (&'static str, PillVariant) {
    match status {
        "open" => ("待修复", PillVariant::Red),
        "fixed" => ("已修复", PillVariant::Green),
        "unresolved" => ("无法复现", PillVariant::Amber),
        _ => ("已关闭", PillVariant::Gray),
    }
}

/// Bug 卡（ui-usage §3.5）：卡头「Bug」+「N 条」，仅非空渲染，置四视图卡之下。
pub(super) fn bug_card(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    bugs: &[BugCard],
) -> AnyElement {
    let rows: Vec<AnyElement> = bugs
        .iter()
        .enumerate()
        .map(|(ix, bug)| bug_row(cx, page, ix, bug))
        .collect();
    let body = v_flex().w_full().children(rows);
    section_block(
        cx,
        "Bug",
        head_count(cx, "bug-count", format!("{} 条", bugs.len())),
        body,
    )
}

/// Bug 行（ui-usage §3.5 `.dense-row`），行点击开 Bug 详情。
#[must_use]
fn bug_row(cx: &App, page: &WeakEntity<SpecDetailPage>, ix: usize, bug: &BugCard) -> AnyElement {
    let theme = cx.theme();
    let (status_label, status_variant) = bug_status_pill(&bug.bug_status);
    let bug_id = bug.id.clone();
    let page = page.clone();
    let mut meta = Vec::new();
    meta.push(format!("Bug {}", crate::common::labels::short_id(&bug.id)));
    if let Some(task) = bug
        .source_task_id
        .as_deref()
        .filter(|task| !task.is_empty())
    {
        meta.push(task.to_owned());
    }
    meta.push(crate::common::labels::actor_label(Some(&bug.reporter)));
    if let Some(pred) = bug.recurrence_of.as_deref().filter(|pred| !pred.is_empty()) {
        meta.push(format!("前序 {}", crate::common::labels::short_id(pred)));
    }
    let second = meta.join(" · ");
    let error_type = bug.error_type.clone().unwrap_or_else(|| "—".to_owned());
    h_flex()
        .id(ElementId::Name(SharedString::from(format!(
            "sd-bug-row-{bug_id}"
        ))))
        .test_support()
        .w_full()
        .cursor_pointer()
        .hover(|row| row.bg(theme.list_hover))
        .py(px(9.))
        .px(px(14.))
        .border_b_1()
        .border_color(theme.border)
        .items_center()
        .gap(px(8.))
        .on_click(move |_, _, cx| {
            page.update(cx, |page: &mut SpecDetailPage, cx| {
                page.open_bug_target(&bug_id, cx);
            })
            .ok();
        })
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(
                    h_flex().items_center().gap(px(6.)).min_w_0().child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.secondary_foreground)
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(bug.summary.clone()),
                    ),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme.muted_foreground)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .test_text(SharedString::from(second.clone()))
                        .child(second),
                ),
        )
        .child(named_pill(
            format!("sd-bug-type-{ix}"),
            cx,
            PillVariant::Gray,
            error_type,
        ))
        .child(named_pill(
            format!("sd-bug-status-{ix}"),
            cx,
            status_variant,
            status_label,
        ))
        .into_any_element()
}

/// 读模型流转史 → common HistoryCard 条目（from → to 状态 pill，操作者 + 时间）。
#[must_use]
pub(super) fn history_entries(history: &[HistoryRow]) -> Vec<HistoryEntry> {
    let status_pill = |status: &str| {
        let status_enum = spec_status_of(status);
        HistoryPill {
            variant: status_enum.map_or(PillVariant::Gray, spec_status_variant),
            label: status_enum
                .map_or(UNKNOWN_STATUS, |known| StatusLabel::from(known).label)
                .into(),
        }
    };
    history
        .iter()
        .map(|row| HistoryEntry {
            line: HistoryLine::Transition {
                from: status_pill(&row.from_status),
                to: status_pill(&row.to_status),
            },
            note: (!row.note.is_empty()).then(|| row.note.clone().into()),
            actor: crate::common::labels::actor_label(Some(&row.actor)).into(),
            time: crate::common::labels::time_label(&row.created_at).into(),
        })
        .collect()
}

/// Bug 详情弹窗：装配在 common::dialogs bug_dialog_data（跨入口唯一实现）。
pub(super) fn bug_dialog(
    page: &WeakEntity<SpecDetailPage>,
    window: &mut Window,
    cx: &mut App,
) -> Dialog {
    let Some(entity) = page.upgrade() else {
        return Dialog::new(cx);
    };
    let Some(detail) = entity.read(cx).bug_detail.clone() else {
        return Dialog::new(cx);
    };
    let (task_link, predecessor_link) = bug_dialog_links(&detail.card.row, page);
    let data = bug_dialog_data(
        &detail.card.row,
        task_link,
        predecessor_link,
        Some(commit_open_link(page)),
    );
    detail_dialog(&data, window, cx)
}

/// 「提交哈希」pill 跳缝：上抛打开提交详情请求并开提交详情弹窗。
fn commit_open_link(page: &WeakEntity<SpecDetailPage>) -> DetailLinkAction {
    let page = page.clone();
    Rc::new(move |window: &mut Window, cx: &mut App| {
        let _ = page.update(cx, |page, cx| {
            let hash = page
                .bug_detail
                .as_ref()
                .and_then(|detail| detail.card.row.commit_hash.clone());
            if let Some(hash) = hash {
                page.request_commit_detail(&hash, window, cx);
            }
        });
    }) as DetailLinkAction
}

/// 本页 Bug 弹窗两条跳缝：首发任务 → Spec 详情（同容器 slug）、
/// 前序 Bug → 同弹窗换 target（缓存命中不重拉）。
fn bug_dialog_links(
    row: &forge_project::BugRow,
    page: &WeakEntity<SpecDetailPage>,
) -> (Option<DetailLinkAction>, Option<DetailLinkAction>) {
    let task_link = row
        .source_task_id
        .clone()
        .filter(|task| !task.is_empty())
        .map(|task| {
            let slug = row.container_slug.clone().unwrap_or_default();
            let page = page.clone();
            Rc::new(move |window: &mut Window, cx: &mut App| {
                window.close_dialog(cx);
                let _ = page.update(cx, |_, cx: &mut Context<SpecDetailPage>| {
                    cx.emit(NavEvent {
                        target: NavTarget::SpecDetail {
                            slug: slug.clone(),
                            view: SpecView::AcLink,
                        },
                        selection: Some(task.clone()),
                    });
                });
            }) as DetailLinkAction
        });
    let predecessor_link = row
        .recurrence_of
        .clone()
        .filter(|pred| !pred.is_empty())
        .map(|pred| {
            let page = page.clone();
            Rc::new(move |_: &mut Window, cx: &mut App| {
                let _ = page.update(cx, |page, cx| page.swap_bug_target(&pred, cx));
            }) as DetailLinkAction
        });
    (task_link, predecessor_link)
}
