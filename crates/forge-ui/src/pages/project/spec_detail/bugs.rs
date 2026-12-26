use super::*;

impl SpecDetailPage {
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

    fn swap_bug_target(&mut self, bug_id: &str, cx: &mut Context<Self>) {
        if let Ok(detail) = open_bug(&mut self.bug_cache, &self.reader, bug_id) {
            self.bug_detail = Some(detail);
            cx.notify();
        }
    }
}

#[cfg(test)]
#[must_use]
pub(super) fn bug_status_pill(status: &str) -> (&'static str, PillVariant) {
    let displayed = crate::common::labels::bug_status_pill(status);
    (displayed.label, displayed.variant)
}

/// Bug 卡（ui-usage §3.5）：卡头「Bug」+「N 条」，仅非空渲染，置四视图卡之下。
pub(super) fn bug_card(
    cx: &mut App,
    page: &WeakEntity<SpecDetailPage>,
    bugs: &[BugCard],
    predecessors: &HashMap<String, BugPredecessor>,
) -> AnyElement {
    if let Some(first) = bugs.first() {
        let hashes = bugs
            .iter()
            .filter_map(|bug| bug.commit_hash.clone())
            .collect::<Vec<_>>();
        crate::common::commit_cache::CommitMetaCache::prewarm(&first.project_key, hashes, cx);
    }
    let rows: Vec<AnyElement> = bugs
        .iter()
        .enumerate()
        .map(|(ix, bug)| bug_row(cx, page, ix, bug, bugs, predecessors, ix + 1 == bugs.len()))
        .collect();
    let body = v_flex().w_full().children(rows);
    section_block(
        cx,
        "Bug",
        head_count(cx, "bug-count", format!("{} 条", bugs.len())),
        body,
    )
}

#[must_use]
fn bug_row(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    ix: usize,
    bug: &BugCard,
    bugs: &[BugCard],
    predecessors: &HashMap<String, BugPredecessor>,
    last: bool,
) -> AnyElement {
    let predecessor = bug
        .recurrence_of
        .as_deref()
        .filter(|pred| !pred.is_empty())
        .map(|pred_id| {
            if let Some(known) = predecessors.get(pred_id) {
                widgets::BugPredecessorView {
                    id: pred_id,
                    status: Some(known.status.as_str()),
                    branch: known.branch.as_deref(),
                    summary: Some(known.summary.as_str()),
                }
            } else if let Some(known) = bugs.iter().find(|item| item.id == pred_id) {
                widgets::BugPredecessorView {
                    id: pred_id,
                    status: Some(known.bug_status.as_str()),
                    branch: known.branch.as_deref(),
                    summary: Some(known.summary.as_str()),
                }
            } else {
                widgets::BugPredecessorView {
                    id: pred_id,
                    status: None,
                    branch: None,
                    summary: None,
                }
            }
        });

    let bug_id = bug.id.clone();
    let page_click = page.clone();
    let on_click = Box::new(move |_: &mut Window, cx: &mut App| {
        page_click
            .update(cx, |page: &mut SpecDetailPage, cx| {
                page.open_bug_target(&bug_id, cx);
            })
            .ok();
    });

    let on_predecessor_click = bug
        .recurrence_of
        .as_deref()
        .filter(|pred| !pred.is_empty())
        .map(|pred_id| {
            let pred_id = pred_id.to_owned();
            let page_pred = page.clone();
            Box::new(move |_: &mut Window, cx: &mut App| {
                page_pred
                    .update(cx, |page: &mut SpecDetailPage, cx| {
                        page.open_bug_target(&pred_id, cx);
                    })
                    .ok();
            }) as Box<dyn Fn(&mut Window, &mut App) + 'static>
        });

    let on_commit_click = bug
        .commit_hash
        .as_deref()
        .filter(|h| !h.is_empty())
        .map(|hash| {
            let hash = hash.to_owned();
            let page_commit = page.clone();
            Box::new(move |window: &mut Window, cx: &mut App| {
                page_commit
                    .update(cx, |page: &mut SpecDetailPage, cx| {
                        page.request_commit_detail(&hash, window, cx);
                    })
                    .ok();
            }) as Box<dyn Fn(&mut Window, &mut App) + 'static>
        });

    widgets::bug_row(
        cx,
        widgets::BugRowView {
            row_id: SharedString::from(format!("sd-bug-row-{}", bug.id)),
            project_key: &bug.project_key,
            id: &bug.id,
            summary: &bug.summary,
            status: &bug.bug_status,
            error_type: bug.error_type.as_deref(),
            error_type_id: Some(SharedString::from(format!("sd-bug-type-{ix}"))),
            status_id: Some(SharedString::from(format!("sd-bug-status-{ix}"))),
            branch: bug.branch.as_deref(),
            commit_hash: bug.commit_hash.as_deref(),
            commit_pill_id: SharedString::from(format!("sd-bug-commit-{}", bug.id)),
            created_at: &bug.created_at,
            reporter: &bug.reporter,
            predecessor,
            last,
            on_click: Some(on_click),
            on_predecessor_click,
            on_commit_click,
        },
    )
}

#[must_use]
pub(super) fn history_entries(history: &[HistoryRow]) -> Vec<HistoryEntry> {
    crate::common::status::history_entries(history)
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
    let project_key = entity.read(cx).project_key.clone();
    let task_label = crate::studio_read::source_task_label(
        &project_key,
        detail.card.row.source_task_id.as_deref(),
    );
    let (task_link, predecessor_link) = bug_dialog_links(&detail.card.row, page);
    let data = bug_dialog_data(
        &detail.card.row,
        &project_key,
        task_label,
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
