use super::*;

pub(super) fn push_task_dialog_frame(cx: &mut App, page: &WeakEntity<SpecDetailPage>) {
    let reopen_page = page.clone();
    crate::common::dialog_stack::push_frame(cx, move |window, cx| {
        let reopen_page = reopen_page.clone();
        window.open_dialog(cx, move |_, _, cx| {
            let close_page = reopen_page.clone();
            task_dialog_of_page(&reopen_page, cx).on_close(move |_, _, cx| {
                crate::common::dialog_stack::clear_if_not_popping(cx);
                close_page
                    .update(cx, |page: &mut SpecDetailPage, _| {
                        page.task_dialog_target = None;
                        page.task_dialog_loaded = None;
                    })
                    .ok();
            })
        });
    });
}

/// 内核状态 → 状态机边键（与 `TransitionEdge.id` 尾缀一致）。
#[must_use]
fn to_key(status: SpecStatus) -> &'static str {
    match status {
        SpecStatus::Draft => "draft",
        SpecStatus::AwaitingApproval => "awaiting-approval",
        SpecStatus::Approved => "approved",
        SpecStatus::InProgress => "in-progress",
        SpecStatus::AwaitingAcceptance => "awaiting-acceptance",
        SpecStatus::Completed => "completed",
        SpecStatus::Discarded => "discarded",
    }
}

/// 边键 → 内核状态（确认回调解析落点）。
#[must_use]
fn status_of_key(key: &str) -> Option<SpecStatus> {
    match key {
        "draft" => Some(SpecStatus::Draft),
        "awaiting-approval" => Some(SpecStatus::AwaitingApproval),
        "approved" => Some(SpecStatus::Approved),
        "in-progress" => Some(SpecStatus::InProgress),
        "awaiting-acceptance" => Some(SpecStatus::AwaitingAcceptance),
        "completed" => Some(SpecStatus::Completed),
        "discarded" => Some(SpecStatus::Discarded),
        _ => None,
    }
}

impl SpecDetailPage {
    /// 任务流转弹窗（ui-usage §3.2）：边表 = 本页写缝（人工面转中断一条边），确认经组合根写缝落内核写径。
    pub(super) fn open_task_transition_dialog(
        &self,
        task_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(card) = self.task_dialog.current() else {
            return;
        };
        if card.query.task.task_id != task_id {
            return;
        }
        let status = card.query.task.task_status;
        let task_id = task_id.to_owned();
        let label = format!("{}#{}", card.query.container_slug, card.query.task.local_id);
        let write = self.write.clone();
        let project_key = self.project_key.clone();
        let page = cx.entity().downgrade();
        let close_page = page.clone();
        let dialog_label = label.clone();
        let data = crate::pages::project::dialog_data::task_transition_dialog(
            &dialog_label,
            status,
            Rc::new(move |edge, note, window, cx| {
                let Some(write) = write.as_ref() else {
                    return;
                };
                let Some(to) = edge
                    .id
                    .strip_prefix("task-transition-")
                    .and_then(widgets::task_status_of)
                else {
                    return;
                };
                let write = Arc::clone(write);
                let project_key = project_key.clone();
                let task_id = task_id.clone();
                let label = label.clone();
                let note = note.to_owned();
                let page = page.clone();
                let target_label = crate::common::labels::task_status_label(to.as_str()).label;
                crate::common::dialog_stack::clear_in(cx);
                window.close_dialog(cx);
                let task = cx.background_spawn(async move {
                    write.transition_task(&project_key, &task_id, to, &note)
                });
                window
                    .spawn(cx, async move |cx| {
                        let result = task.await;
                        let _ = page.update_in(cx, |page: &mut SpecDetailPage, window, cx| {
                            page.settle_task_transition(result, &label, target_label, window, cx);
                        });
                    })
                    .detach();
            }),
        );
        if window.has_active_dialog(cx) {
            window.close_dialog(cx);
            push_task_dialog_frame(cx, &close_page);
        }
        let state = TransitionDialogState::new(data, window, cx);
        window.open_dialog(cx, move |_, window, cx| {
            let close_page = close_page.clone();
            transition_dialog(&state, window, cx).on_close(move |_, _, cx| {
                crate::common::dialog_stack::clear_if_not_popping(cx);
                close_page
                    .update(cx, |page: &mut SpecDetailPage, _| {
                        page.transition_target = None;
                        page.transition_shown = None;
                    })
                    .ok();
            })
        });
    }

    fn settle_task_transition(
        &mut self,
        result: Result<(), WriteFailure>,
        label: &str,
        target_label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                window.push_notification(
                    Notification::success(format!("已流转 {label} → {target_label}")),
                    cx,
                );
                cx.emit(ShellStatus::Pending);
                self.task_dialog.invalidate();
                self.task_dialog_target = None;
                self.task_dialog_loaded = None;
                self.transition_target = None;
                self.transition_shown = None;
                self.reload(cx);
            }
            Err(failure) => window
                .push_notification(Notification::error(format!("状态流转失败：{failure}")), cx),
        }
    }

    /// 页头按钮 → 状态流转弹窗：边表取内核 `SPEC_MACHINE`（显示 = 实际可切换边），
    /// 预选对应边；确认经组合根写缝落内核流转，不直写库。
    pub(super) fn open_transition_dialog(
        &self,
        intent: TransitionIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(card) = self.spec.as_ref() else {
            return;
        };
        let Some(status) = spec_status_of(&card.head.status) else {
            return;
        };
        let slug = card.head.slug.clone();
        // 本页写缝只有打回（in_progress，须填说明）与验收通过（completed）两条边；
        // 废弃边不经本弹窗（无 UI 写缝，显示 = 实际可执行），按钮语义即预选边。
        if !matches!(
            intent.target(),
            SpecStatus::InProgress | SpecStatus::Completed
        ) {
            return;
        }
        let edges: Vec<TransitionEdge> = SPEC_MACHINE
            .available_transitions(status)
            .into_iter()
            .filter(|(to, _)| matches!(to, SpecStatus::InProgress | SpecStatus::Completed))
            .map(|(to, meta)| TransitionEdge {
                id: SharedString::from(format!("sd-transition-{}", to_key(to))),
                from_label: status.label().into(),
                from_variant: spec_status_variant(status),
                to_label: to.label().into(),
                to_variant: spec_status_variant(to),
                verdict: if meta.note_required {
                    TransitionEdgeVerdict::NoteRequired
                } else {
                    TransitionEdgeVerdict::Switchable
                },
                description: if meta.note_required {
                    "须填说明（记入审计台账）。".into()
                } else {
                    "可切换。".into()
                },
                blocked_reason: None,
            })
            .collect();
        let preselect = edges
            .iter()
            .position(|edge| edge.id.ends_with(to_key(intent.target())));
        let write = self.write.clone();
        let project_key = self.project_key.clone();
        let page = cx.entity().downgrade();
        let dialog_slug = slug.clone();
        let data = crate::pages::project::dialog_data::spec_transition_dialog(
            &dialog_slug,
            status,
            edges,
            Rc::new(move |edge, note, window, cx| {
                let Some(write) = write.as_ref() else {
                    return;
                };
                let Some(to) = edge
                    .id
                    .strip_prefix("sd-transition-")
                    .and_then(status_of_key)
                else {
                    return;
                };
                let write = Arc::clone(write);
                let project_key = project_key.clone();
                let task_slug = slug.clone();
                let toast_slug = slug.clone();
                let note = note.to_owned();
                let page = page.clone();
                window.close_dialog(cx);
                let task = cx.background_spawn(async move {
                    match to {
                        SpecStatus::Completed => {
                            write.accept_spec(&project_key, &task_slug).map(|()| to)
                        }
                        SpecStatus::InProgress => write
                            .reject_spec(&project_key, &task_slug, &note)
                            .map(|()| to),
                        _ => Err(WriteFailure {
                            code: "ERR_STUDIO_EDGE_UNSUPPORTED".to_owned(),
                            detail: "本页写缝不含该边".to_owned(),
                        }),
                    }
                });
                window
                    .spawn(cx, async move |cx| {
                        let result = task.await;
                        let _ = page.update_in(cx, |page: &mut SpecDetailPage, window, cx| {
                            page.settle_spec_transition(result, &toast_slug, window, cx);
                        });
                    })
                    .detach();
            }),
        );
        let state = TransitionDialogState::new(data, window, cx);
        if let Some(ix) = preselect {
            state.update(cx, |state, cx| state.select(ix, cx));
        }
        window.open_dialog(cx, move |_, window, cx| {
            transition_dialog(&state, window, cx)
        });
    }

    fn settle_spec_transition(
        &mut self,
        result: Result<SpecStatus, WriteFailure>,
        slug: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(to) => {
                window.push_notification(
                    Notification::success(format!("已流转 {slug} → {}", to.label())),
                    cx,
                );
                cx.emit(ShellStatus::Pending);
                self.reload(cx);
            }
            Err(failure) => window
                .push_notification(Notification::error(format!("状态流转失败：{failure}")), cx),
        }
    }
}
