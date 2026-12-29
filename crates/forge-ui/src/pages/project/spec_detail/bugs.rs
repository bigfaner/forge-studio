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

    pub(super) fn open_bug_transition_dialog(
        &self,
        bug_id: &str,
        summary: &str,
        current_status: forge_project::BugStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let write = self.write.clone();
        let project_key = self.project_key.clone();
        let bug_id = bug_id.to_owned();
        let page = cx.entity().downgrade();
        let data = crate::common::dialogs::BugTransitionDialogData {
            summary: SharedString::from(summary.to_owned()),
            current_status,
            on_confirm: Rc::new(move |choice, window, cx| {
                crate::common::dialog_stack::clear_in(cx);
                window.close_dialog(cx);
                let Some(write) = write.as_ref() else {
                    return;
                };
                let write = Arc::clone(write);
                let project_key = project_key.clone();
                let bug_id = bug_id.clone();
                let page = page.clone();
                let outcome = match choice {
                    crate::common::dialogs::BugTransitionChoice::Fixed {
                        commit_hash,
                        fix_approach,
                    } => crate::studio_read::BugTransitionOutcome::Fixed {
                        commit_hash,
                        fix_approach,
                    },
                    crate::common::dialogs::BugTransitionChoice::Unresolved { reason } => {
                        crate::studio_read::BugTransitionOutcome::Unresolved { reason }
                    }
                    crate::common::dialogs::BugTransitionChoice::Closed {
                        kind,
                        reason,
                        duplicate_of,
                    } => crate::studio_read::BugTransitionOutcome::Closed {
                        kind,
                        reason,
                        duplicate_of,
                    },
                };
                let task_bug_id = bug_id.clone();
                let task = cx.background_spawn(async move {
                    write.resolve_bug(&project_key, &task_bug_id, outcome)
                });
                window
                    .spawn(cx, async move |cx| {
                        let result = task.await;
                        let _ = page.update_in(cx, |page: &mut SpecDetailPage, window, cx| {
                            page.settle_bug_transition(result, &bug_id, window, cx);
                        });
                    })
                    .detach();
            }),
        };
        let state = crate::common::dialogs::BugTransitionDialogState::new(data, window, cx);
        window.open_dialog(cx, move |_, window, cx| {
            crate::common::dialogs::bug_transition_dialog(&state, window, cx)
        });
    }

    fn settle_bug_transition(
        &mut self,
        result: Result<(), WriteFailure>,
        bug_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                window.push_notification(Notification::success("已更新 Bug 状态"), cx);
                cx.emit(ShellStatus::Pending);
                self.bug_cache.invalidate(&bug_id.to_owned());
                self.bug_detail = None;
                self.reload(cx);
            }
            Err(failure) => {
                window
                    .push_notification(Notification::error(format!("Bug 流转失败：{failure}")), cx);
            }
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

    let on_status_click = bug_status_click(page, bug);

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
            copy_text: Some(widgets::format_bug_card_copy_text(bug)),
            last,
            on_click: Some(on_click),
            on_predecessor_click,
            on_commit_click,
            on_status_click,
        },
    )
}

fn bug_status_click(
    page: &WeakEntity<SpecDetailPage>,
    bug: &BugCard,
) -> Option<widgets::BugRowAction> {
    (bug.bug_status == "open").then(|| {
        let bug_id = bug.id.clone();
        let summary = bug.summary.clone();
        let page_status = page.clone();
        Box::new(move |window: &mut Window, cx: &mut App| {
            crate::common::dialog_stack::clear_in(cx);
            page_status
                .update(cx, |page: &mut SpecDetailPage, cx| {
                    page.open_bug_transition_dialog(
                        &bug_id,
                        &summary,
                        forge_project::BugStatus::Open,
                        window,
                        cx,
                    );
                })
                .ok();
        }) as widgets::BugRowAction
    })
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
    let status_action = (detail.card.row.bug_status == forge_project::BugStatus::Open).then(|| {
        let page_status = page.clone();
        let bug_id = detail.card.row.id.clone();
        let summary = detail.card.row.summary.clone();
        Rc::new(move |window: &mut Window, cx: &mut App| {
            if window.has_active_dialog(cx) {
                window.close_dialog(cx);
            }
            let reopen_page = page_status.clone();
            crate::common::dialog_stack::push_frame(cx, move |window, cx| {
                let reopen_page = reopen_page.clone();
                window.open_dialog(cx, move |_, window, cx| {
                    bug_dialog(&reopen_page, window, cx)
                });
            });
            let _ = page_status.update(cx, |page: &mut SpecDetailPage, cx| {
                page.open_bug_transition_dialog(
                    &bug_id,
                    &summary,
                    forge_project::BugStatus::Open,
                    window,
                    cx,
                );
            });
        }) as Rc<dyn Fn(&mut Window, &mut App) + 'static>
    });
    crate::common::dialogs::detail_dialog_with_status_action(
        &data,
        status_action.as_ref(),
        window,
        cx,
    )
    .on_close(|_, _, cx| crate::common::dialog_stack::clear_if_not_popping(cx))
}

/// 「提交哈希」pill 跳缝：上抛打开提交详情请求并开提交详情弹窗。
fn commit_open_link(page: &WeakEntity<SpecDetailPage>) -> DetailLinkAction {
    let page = page.clone();
    Rc::new(move |window: &mut Window, cx: &mut App| {
        if window.has_active_dialog(cx) {
            window.close_dialog(cx);
        }
        let reopen_page = page.clone();
        crate::common::dialog_stack::push_frame(cx, move |window, cx| {
            let reopen_page = reopen_page.clone();
            window.open_dialog(cx, move |_, window, cx| {
                bug_dialog(&reopen_page, window, cx)
            });
        });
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
