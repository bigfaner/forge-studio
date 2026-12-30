use std::path::Path;

use gpui_kit::base::TestTextExt as _;

use super::*;

use super::docs::{doc_path_of, doc_size_label, doc_updated_label, evidence_sequence};
use super::helpers::{folder_opener, named_pill};
use super::views::view_body;
use crate::studio_read::decision_doc_root_in;

impl SpecDetailPage {
    pub fn open_task_detail(&mut self, task_id: String, cx: &mut Context<Self>) {
        if self.task_dialog_target.as_deref() != Some(task_id.as_str()) {
            self.task_dialog_target = Some(task_id);
            cx.notify();
        }
    }

    /// 提交 pill 点击：上抛「打开提交详情」请求并开提交详情弹窗（§8 状态机在弹窗实体）。
    pub fn request_commit_detail(
        &mut self,
        commit_hash: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_open_request = Some(commit_hash.to_owned());
        let reader = Arc::clone(&self.reader);
        let project_key = self.project_key.clone();
        self.commit_host.open_with_loader(
            commit_hash,
            move || crate::studio_read::commit_read_deps_with_reader(&reader, &project_key),
            window,
            cx,
        );
        cx.notify();
    }

    /// 证据 chip 点击 → 文档序列弹窗：序列 = 该 AC 全任务产物并集（视频 → 截图 → 日志/报告），从点中项开始。
    pub fn open_evidence_docs(
        &mut self,
        goal_index: usize,
        ac_index: usize,
        artifact: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(card) = self.spec.clone() else {
            return;
        };
        let forge_root = self.forge_root.clone();
        let project_key = self.project_key.clone();
        let artifact = artifact.to_owned();
        let task =
            cx.background_executor()
                .spawn_with_priority(gpui_kit::Priority::High, async move {
                    let root = decision_doc_root_in(&forge_root, &project_key);
                    let (files, rationale) =
                        build_evidence_doc_files(&root, &card, goal_index, ac_index);
                    let clicked = doc_path_of(&root, &artifact);
                    (files, clicked, rationale)
                });
        cx.spawn(async move |page, cx| {
            let (mut files, clicked, rationale) = task.await;
            if files.is_empty() {
                return;
            }
            let start = files
                .iter()
                .position(|file| file.path == clicked)
                .unwrap_or(0);
            let _ = page.update_in(cx, |page, window, cx| {
                let state = DocSequenceState::new(
                    std::mem::take(&mut files),
                    folder_opener(),
                    crate::studio_read::decode_image_file,
                    cx,
                );
                state.update(cx, |docs, cx| {
                    docs.start_at(start, cx);
                    docs.set_worker_rationale(rationale.map(SharedString::from), cx);
                });
                page.evidence_docs = Some(state.clone());
                window.open_dialog(cx, move |_, window, cx| {
                    doc_sequence_dialog(&state, window, cx)
                });
            });
        })
        .detach();
    }
}

/// AC 证据视图：按 Goal 分块，块头 `G{n} · 标题` + 绿 pill `n/m AC`；
/// 每条 AC 一行（状态点 + AC-x.y 等宽 + 文案），下方按任务分组多行 `.ac-ev`
/// （任务 / 提交 / 门禁 / 证据）；源码变更归同行提交 pill。
pub(super) fn evidence_body(
    cx: &mut App,
    page: &WeakEntity<SpecDetailPage>,
    card: Option<&SpecDetailCard>,
) -> AnyElement {
    let Some(card) = card else {
        return view_body(cx, SpecView::Evidence);
    };
    prewarm_evidence_commits(page, card, cx);
    let mut blocks: Vec<AnyElement> = card
        .goals
        .iter()
        .enumerate()
        .map(|(goal_index, goal)| goal_block(cx, page, goal_index, goal, card))
        .collect();
    if !card.standalone_evidence.is_empty() {
        blocks.push(standalone_evidence_block(cx, page, card));
    }
    if blocks.is_empty() {
        let event_page = page.clone();
        return widgets::empty_next(
            cx,
            "sd-evidence-empty",
            "该规格还没有证据",
            Some(
                widgets::next_step_button("sd-evidence-to-aclink", "查看 AC 连线区了解任务进度")
                    .on_click(move |_, window, cx: &mut App| {
                        event_page
                            .update(cx, |page: &mut SpecDetailPage, cx| {
                                page.handle_event(
                                    &SpecDetailEvent::SetView(SpecView::AcLink),
                                    window,
                                    cx,
                                );
                            })
                            .ok();
                    })
                    .into_any_element(),
            ),
        )
        .into_any_element();
    }
    v_flex()
        .id("sd-view-evidence")
        .test_support()
        .w_full()
        .flex_col()
        .gap(px(14.))
        .py(px(4.))
        .px(px(14.))
        .children(blocks)
        .into_any_element()
}

fn prewarm_evidence_commits(
    page: &WeakEntity<SpecDetailPage>,
    card: &SpecDetailCard,
    cx: &mut App,
) {
    let hashes = card
        .goals
        .iter()
        .flat_map(|goal| goal.acs.iter())
        .flat_map(|ac| ac.tasks.iter())
        .chain(card.standalone_evidence.iter())
        .filter_map(|reference| reference.commit.clone())
        .collect::<Vec<_>>();
    if hashes.is_empty() {
        return;
    }
    if let Some(first) = card.bugs.first() {
        crate::common::commit_cache::CommitMetaCache::prewarm(&first.project_key, hashes, cx);
        return;
    }
    let page_prewarm = page.clone();
    cx.spawn(async move |cx| {
        cx.update(|cx| {
            let Some(entity) = page_prewarm.upgrade() else {
                return;
            };
            let project_key = entity.read(cx).project_key.clone();
            crate::common::commit_cache::CommitMetaCache::prewarm(&project_key, hashes, cx);
        });
    })
    .detach();
}

fn standalone_evidence_block(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    card: &SpecDetailCard,
) -> AnyElement {
    let rows = card
        .standalone_evidence
        .iter()
        .enumerate()
        .filter_map(|(index, reference)| {
            let task = card
                .tasks
                .iter()
                .find(|task| task.id == reference.task_id)?;
            let mut item = v_flex()
                .id(ElementId::Name(SharedString::from(format!(
                    "sd-ev-standalone-item-{index}"
                ))))
                .test_support()
                .w_full()
                .gap(px(4.))
                .child(
                    div()
                        .pl(px(16.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(format!("{} · {}", task.local_id, task.title)),
                )
                .child(evidence_row(
                    cx,
                    page,
                    (usize::MAX, index),
                    index,
                    reference,
                    task,
                ));
            if let Some(rationale) = reference
                .evidence
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                item = item.child(ac_rationale_row(cx, usize::MAX, index, rationale));
            }
            Some(item.into_any_element())
        })
        .collect::<Vec<_>>();
    v_flex()
        .id("sd-ev-standalone")
        .test_support()
        .w_full()
        .flex_col()
        .gap(px(10.))
        .child(
            h_flex()
                .id("sd-ev-standalone-head")
                .test_support()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("独立取证与欠账清偿"),
                )
                .child(named_pill(
                    "sd-ev-standalone-count".to_owned(),
                    cx,
                    PillVariant::Green,
                    format!("{} 项", card.standalone_evidence.len()),
                )),
        )
        .children(rows)
        .into_any_element()
}

/// Goal 分块（ui-usage §3.2 `.goal-blk`）。
fn goal_block(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    goal_index: usize,
    goal: &GoalNode,
    card: &SpecDetailCard,
) -> AnyElement {
    let met = goal.acs.iter().filter(|ac| ac.status == "met").count();
    let total = goal.acs.len();
    v_flex()
        .id(ElementId::Name(SharedString::from(format!(
            "sd-ev-goal-{goal_index}"
        ))))
        .test_support()
        .w_full()
        .flex_col()
        .gap(px(10.))
        .child(
            h_flex()
                .id(ElementId::Name(SharedString::from(format!(
                    "sd-ev-goal-head-{goal_index}"
                ))))
                .test_support()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("G{} · {}", goal_index + 1, goal.title)),
                )
                .child(named_pill(
                    format!("sd-ev-goal-ac-{goal_index}"),
                    cx,
                    PillVariant::Green,
                    format!("{met}/{total} AC"),
                )),
        )
        .children(
            goal.acs
                .iter()
                .enumerate()
                .map(|(ac_index, ac)| ac_block(cx, page, goal_index, ac_index, ac, card)),
        )
        .into_any_element()
}

/// AC 行 + Worker 完成依据行（有依据才渲染）+ 下方按任务分组的证据行。
fn ac_block(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    goal_index: usize,
    ac_index: usize,
    ac: &AcEvidence,
    card: &SpecDetailCard,
) -> AnyElement {
    let theme = cx.theme();
    let dot = AcStatus::of(&ac.status).map_or(DOT_NEUTRAL, AcStatus::dot);
    let rationale = ac_worker_rationale(ac);
    let rows: Vec<AnyElement> = ac
        .tasks
        .iter()
        .enumerate()
        .filter_map(|(task_index, reference)| {
            card.tasks
                .iter()
                .find(|task| task.id == reference.task_id)
                .map(|task| {
                    evidence_row(
                        cx,
                        page,
                        (goal_index, ac_index),
                        task_index,
                        reference,
                        task,
                    )
                })
        })
        .collect();
    let mut block = v_flex()
        .id(ElementId::Name(SharedString::from(format!(
            "sd-ev-ac-{goal_index}-{ac_index}"
        ))))
        .test_support()
        .w_full()
        .flex_col()
        .gap(px(4.))
        .child(
            h_flex()
                .id(ElementId::Name(SharedString::from(format!(
                    "sd-ev-acrow-{goal_index}-{ac_index}"
                ))))
                .test_support()
                .w_full()
                .items_start()
                .child(
                    div().w(px(16.)).flex_shrink_0().child(
                        div()
                            .id(ElementId::Name(SharedString::from(format!(
                                "sd-ev-dot-{goal_index}-{ac_index}"
                            ))))
                            .test_support()
                            .size(px(7.))
                            .rounded_full()
                            .bg(dot_color(dot)),
                    ),
                )
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        // 编号与状态点与正文首行顶对齐（top 差 < 1）。
                        .items_start()
                        .gap(px(8.))
                        .child(
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "sd-ev-num-{goal_index}-{ac_index}"
                                ))))
                                .test_support()
                                .flex_shrink_0()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(px(12.))
                                .child(ac_label(goal_index, ac_index)),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(SharedString::from(format!(
                                    "sd-ev-text-{goal_index}-{ac_index}"
                                ))))
                                .test_support()
                                .text_size(px(12.))
                                .text_color(theme.secondary_foreground)
                                .overflow_hidden()
                                .child(ac.text.clone()),
                        ),
                ),
        );
    if let Some(rationale) = rationale {
        block = block.child(ac_rationale_row(cx, goal_index, ac_index, &rationale));
    }
    block.children(rows).into_any_element()
}

fn ac_rationale_row(cx: &App, goal_index: usize, ac_index: usize, rationale: &str) -> AnyElement {
    let text = SharedString::from(rationale.to_owned());
    h_flex()
        .id(ElementId::Name(SharedString::from(format!(
            "sd-ev-rationale-{goal_index}-{ac_index}"
        ))))
        .test_support()
        .w_full()
        .pl(px(16.))
        .gap(px(6.))
        .items_start()
        .child(row_label(
            cx,
            format!("sd-ev-lbl-rationale-{goal_index}-{ac_index}"),
            "依据",
        ))
        .child(
            div()
                .id(ElementId::Name(SharedString::from(format!(
                    "sd-ev-rationale-text-{goal_index}-{ac_index}"
                ))))
                .test_support()
                .test_text(text.clone())
                .flex_1()
                .min_w_0()
                .text_size(px(12.))
                .text_color(cx.theme().secondary_foreground)
                .child(text),
        )
        .into_any_element()
}

/// 证据行：任务 pill + 提交哈希 pill + 门禁 pill（通过 / 未通过）+ 证据 chip + 欠账 pill，
/// 四类元素显式带「任务 / 提交 / 门禁 / 证据」标签。
fn evidence_row(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    ac_pos: (usize, usize),
    task_index: usize,
    reference: &AcTaskRef,
    task: &TaskCard,
) -> AnyElement {
    let (goal_index, ac_index) = ac_pos;
    let row_key = format!("{goal_index}-{ac_index}-{task_index}");
    let page_click = page.clone();
    let task_id = task.id.clone();
    let mut row = h_flex()
        .id(ElementId::Name(SharedString::from(format!(
            "sd-ev-row-{row_key}"
        ))))
        .test_support()
        .pl(px(16.))
        .gap(px(6.))
        .flex_wrap()
        .items_center()
        .child(row_label(cx, format!("sd-ev-lbl-task-{row_key}"), "任务"))
        .child(
            Button::new(SharedString::from(format!("sd-ev-task-{row_key}")))
                .xsmall()
                .ghost()
                .child(pill(
                    cx,
                    task_status_variant(&task.status),
                    task.local_id.clone(),
                ))
                .on_click(move |_, _, cx| {
                    page_click
                        .update(cx, |page: &mut SpecDetailPage, cx| {
                            page.open_task_detail(task_id.clone(), cx);
                        })
                        .ok();
                }),
        );
    if let Some(commit) = reference
        .commit
        .as_deref()
        .filter(|commit| !commit.is_empty())
    {
        let commit = commit.to_owned();
        let page_commit = page.clone();
        let page_tip = page.clone();
        row = row
            .child(row_label(cx, format!("sd-ev-lbl-commit-{row_key}"), "提交"))
            .child(commit_pill(
                format!("sd-ev-commit-{row_key}"),
                cx,
                move |cx| {
                    page_tip.upgrade().map_or_default(|entity| {
                        SharedString::from(entity.read(cx).project_key.clone())
                    })
                },
                commit.clone(),
                move |window, cx| {
                    page_commit
                        .update(cx, |page: &mut SpecDetailPage, cx| {
                            page.request_commit_detail(&commit, window, cx);
                        })
                        .ok();
                },
            ));
    }
    if let Some((variant, text)) = gate_pill(reference.gate.as_deref()) {
        row = row
            .child(row_label(cx, format!("sd-ev-lbl-gate-{row_key}"), "门禁"))
            .child(named_pill(
                format!("sd-ev-gate-{row_key}"),
                cx,
                variant,
                text,
            ));
    }
    let ordered = ordered_artifacts(&reference.artifacts);
    let split = split_at_source(&ordered);
    let evidence_artifacts = &ordered[..split];
    if !evidence_artifacts.is_empty() {
        row = row.child(row_label(cx, format!("sd-ev-lbl-ev-{row_key}"), "证据"));
    }
    for (artifact_index, artifact) in evidence_artifacts.iter().copied().enumerate() {
        row = row.child(artifact_chip_button(
            cx,
            page,
            ac_pos,
            &row_key,
            artifact_index,
            artifact,
        ));
    }
    if let Some(debt) = reference.debt.as_deref().filter(|debt| !debt.is_empty()) {
        row = row.child(named_pill(
            format!("sd-ev-debt-{row_key}"),
            cx,
            PillVariant::Amber,
            format!("欠账 {debt}"),
        ));
    }
    row.into_any_element()
}

/// 证据 chip 按钮：点击 → 文档序列弹窗，序列从点中项开始。
fn artifact_chip_button(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    ac_pos: (usize, usize),
    row_key: &str,
    chip_index: usize,
    artifact: &str,
) -> AnyElement {
    let page_click = page.clone();
    let artifact_owned = artifact.to_owned();
    Button::new(SharedString::from(format!(
        "sd-ev-chip-{row_key}-{chip_index}"
    )))
    .xsmall()
    .ghost()
    .child(chip_file(cx, file_label_of(artifact)))
    .on_click(move |_, window, cx| {
        page_click
            .update(cx, |page: &mut SpecDetailPage, cx| {
                page.open_evidence_docs(ac_pos.0, ac_pos.1, &artifact_owned, window, cx);
            })
            .ok();
    })
    .into_any_element()
}

/// 证据行元素身份标签（ui-usage §8.2 定稿文案）：中性小字，置于元素左侧。
fn row_label(cx: &App, id: String, text: &'static str) -> impl IntoElement {
    div()
        .id(ElementId::Name(SharedString::from(id)))
        .test_support()
        .aria_label(SharedString::from(text))
        .flex_shrink_0()
        .text_size(px(12.))
        .text_color(cx.theme().secondary_foreground)
        .child(text)
}

/// 产物路径 → chip 文本（取文件名，取不到回退原路径）。
#[must_use]
fn file_label_of(artifact: &str) -> String {
    Path::new(artifact).file_name().map_or_else(
        || artifact.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// 证据产物分组（chip 排序口径）：视频 → 截图 → 日志/报告 → 源码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ArtifactGroup {
    Video,
    Image,
    LogDoc,
    Source,
}

#[must_use]
fn is_video_artifact(artifact: &str) -> bool {
    Path::new(artifact)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("mp4")
                || ext.eq_ignore_ascii_case("webm")
                || ext.eq_ignore_ascii_case("mov")
        })
}

/// 按扩展名分组：视频 → 图片 → `.log` / `.md` 日志/报告，其余算源码。
#[must_use]
fn artifact_group(artifact: &str) -> ArtifactGroup {
    if is_video_artifact(artifact) {
        return ArtifactGroup::Video;
    }
    if is_image_artifact(artifact) {
        return ArtifactGroup::Image;
    }
    let source_or_doc = Path::new(artifact)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("log") || ext.eq_ignore_ascii_case("md"));
    if source_or_doc {
        ArtifactGroup::LogDoc
    } else {
        ArtifactGroup::Source
    }
}

/// 源码组起点：首个源码产物的下标（无源码组时 = 全长）。
#[must_use]
fn split_at_source(ordered: &[&str]) -> usize {
    ordered
        .iter()
        .position(|artifact| artifact_group(artifact) == ArtifactGroup::Source)
        .unwrap_or(ordered.len())
}

/// 证据 chip 展示序：视频 → 截图 → 日志/报告 → 源码（同组内保持读面原序，稳定排序）。
#[must_use]
pub(super) fn ordered_artifacts(artifacts: &[String]) -> Vec<&str> {
    let mut ordered: Vec<(&str, ArtifactGroup)> = artifacts
        .iter()
        .map(|artifact| (artifact.as_str(), artifact_group(artifact)))
        .collect();
    ordered.sort_by_key(|(_, group)| *group);
    ordered.into_iter().map(|(artifact, _)| artifact).collect()
}

#[must_use]
fn ac_worker_rationale(ac: &AcEvidence) -> Option<String> {
    let mut items = Vec::new();
    for reference in &ac.tasks {
        let Some(text) = reference
            .evidence
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if !items.contains(&text) {
            items.push(text);
        }
    }
    (!items.is_empty()).then(|| items.join("；"))
}

fn doc_kind_label(artifact: &str) -> &'static str {
    let is_log = Path::new(artifact)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("log"));
    if is_log { "日志" } else { "报告" }
}

fn load_video_doc_file(root: &Path, rel_path: &str, related: &[SharedString]) -> DocFile {
    let path = doc_path_of(root, rel_path);
    let name = path.file_name().map_or_else(
        || rel_path.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let updated = doc_updated_label(&path).unwrap_or_else(|| "—".to_owned());
    let size = doc_size_label(&path);
    DocFile {
        name: SharedString::from(name),
        path,
        markdown: SharedString::new(""),
        kind: SharedString::from("视频"),
        updated: SharedString::from(updated),
        size: SharedString::from(size),
        related: related.to_vec(),
    }
}

fn build_evidence_doc_files(
    root: &Path,
    card: &SpecDetailCard,
    goal_index: usize,
    ac_index: usize,
) -> (Vec<DocFile>, Option<String>) {
    if goal_index == usize::MAX {
        let Some(reference) = card.standalone_evidence.get(ac_index) else {
            return (Vec::new(), None);
        };
        let label = card
            .tasks
            .iter()
            .find(|task| task.id == reference.task_id)
            .map_or_else(
                || reference.task_id.clone(),
                |task| format!("{} · {}", task.local_id, task.title),
            );
        let related = vec![SharedString::from(format!("独立取证 {label}"))];
        let ordered = ordered_artifacts(&reference.artifacts);
        let split = split_at_source(&ordered);
        let files = ordered[..split]
            .iter()
            .map(|artifact| {
                if is_video_artifact(artifact) {
                    load_video_doc_file(root, artifact, &related)
                } else if is_image_artifact(artifact) {
                    crate::studio_read::load_image_doc_file(root, artifact, &related)
                } else {
                    crate::studio_read::load_doc_file(
                        root,
                        artifact,
                        doc_kind_label(artifact),
                        &related,
                    )
                }
            })
            .collect();
        let rationale = reference
            .evidence
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        return (files, rationale);
    }
    let Some(ac) = card
        .goals
        .get(goal_index)
        .and_then(|goal| goal.acs.get(ac_index))
    else {
        return (Vec::new(), None);
    };
    let task_ids: Vec<String> = ac
        .tasks
        .iter()
        .filter_map(|reference| {
            card.tasks
                .iter()
                .find(|task| task.id == reference.task_id)
                .map(|task| task.local_id.clone())
        })
        .collect();
    let mut related = vec![SharedString::from(format!(
        "关联 AC {}",
        ac_label(goal_index, ac_index)
    ))];
    if !task_ids.is_empty() {
        related.push(SharedString::from(format!(
            "关联任务 {}",
            task_ids.join("、")
        )));
    }
    let sequence = evidence_sequence(card, goal_index, ac_index);
    let ordered = ordered_artifacts(&sequence);
    let split = split_at_source(&ordered);
    let files = ordered[..split]
        .iter()
        .map(|artifact| {
            if is_video_artifact(artifact) {
                load_video_doc_file(root, artifact, &related)
            } else if is_image_artifact(artifact) {
                crate::studio_read::load_image_doc_file(root, artifact, &related)
            } else {
                crate::studio_read::load_doc_file(
                    root,
                    artifact,
                    doc_kind_label(artifact),
                    &related,
                )
            }
        })
        .collect();
    (files, ac_worker_rationale(ac))
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_dispatch::studio_read::{
        AcEvidence, AcTaskRef, CheckpointMetrics, DocRef, GoalNode, Inspector, SpecDetailCard,
        SpecDetailHead, SpecKpi, TaskCard,
    };

    fn sample_card() -> SpecDetailCard {
        SpecDetailCard {
            head: SpecDetailHead {
                slug: "demo-spec".to_owned(),
                title: "示例".to_owned(),
                roadmap_slug: None,
                milestone_title: None,
                status: "in_progress".to_owned(),
                tiers: vec!["ui".to_owned()],
            },
            kpi: SpecKpi {
                tasks_total: 1,
                tasks_done: 1,
                in_progress: 0,
                blocked: 0,
                ac_met: 1,
                ac_total: 2,
            },
            goals: vec![GoalNode {
                id: "g1".to_owned(),
                title: "目标一".to_owned(),
                acs: vec![
                    AcEvidence {
                        id: "ac1".to_owned(),
                        text: "有依据的 AC".to_owned(),
                        status: "met".to_owned(),
                        tasks: vec![AcTaskRef {
                            task_id: "t1".to_owned(),
                            commit: None,
                            gate: Some("test:1".to_owned()),
                            artifacts: vec![
                                "src/lib.rs".to_owned(),
                                "evidence/run.log".to_owned(),
                                "evidence/shot.png".to_owned(),
                                "evidence/walkthrough.mp4".to_owned(),
                            ],
                            debt: None,
                            evidence: Some("真机走查录屏与单测均通过".to_owned()),
                            settlement_seq: 1,
                        }],
                    },
                    AcEvidence {
                        id: "ac2".to_owned(),
                        text: "无依据的 AC".to_owned(),
                        status: "unmet".to_owned(),
                        tasks: vec![AcTaskRef {
                            task_id: "t1".to_owned(),
                            commit: None,
                            gate: None,
                            artifacts: Vec::new(),
                            debt: None,
                            evidence: Some("   ".to_owned()),
                            settlement_seq: 2,
                        }],
                    },
                ],
            }],
            standalone_evidence: Vec::new(),
            tasks: vec![TaskCard {
                id: "t1".to_owned(),
                slug: "demo-spec".to_owned(),
                local_id: "1.1".to_owned(),
                title: "任务一".to_owned(),
                status: "completed".to_owned(),
                expert: None,
                deps: Vec::new(),
                waiting_on_me: Vec::new(),
            }],
            bugs: Vec::new(),
            history: Vec::new(),
            inspector: Inspector {
                checkpoints: CheckpointMetrics {
                    total: 0,
                    completed: 0,
                    snapshots: None,
                },
                docs: Vec::<DocRef>::new(),
            },
        }
    }

    #[test]
    fn ordered_artifacts_sorts_video_then_image_then_log_doc_then_source() {
        let artifacts = vec![
            "src/main.rs".to_owned(),
            "evidence/run.log".to_owned(),
            "evidence/shot.png".to_owned(),
            "evidence/clip.mov".to_owned(),
            "evidence/report.md".to_owned(),
            "evidence/demo.WEBM".to_owned(),
            "evidence/walkthrough.mp4".to_owned(),
        ];
        let ordered = ordered_artifacts(&artifacts);
        assert_eq!(
            ordered,
            vec![
                "evidence/clip.mov",
                "evidence/demo.WEBM",
                "evidence/walkthrough.mp4",
                "evidence/shot.png",
                "evidence/run.log",
                "evidence/report.md",
                "src/main.rs",
            ]
        );
    }

    #[test]
    fn ac_worker_rationale_skips_empty_and_deduplicates() {
        let card = sample_card();
        assert_eq!(
            ac_worker_rationale(&card.goals[0].acs[0]).as_deref(),
            Some("真机走查录屏与单测均通过")
        );
        assert_eq!(ac_worker_rationale(&card.goals[0].acs[1]), None);
    }

    #[test]
    fn build_evidence_doc_files_orders_video_first_and_returns_rationale() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ev_dir = dir.path().join("evidence");
        std::fs::create_dir_all(&ev_dir).expect("mkdir");
        std::fs::write(ev_dir.join("walkthrough.mp4"), b"mp4").expect("write mp4");
        std::fs::write(ev_dir.join("run.log"), b"ok").expect("write log");

        let (files, rationale) = build_evidence_doc_files(dir.path(), &sample_card(), 0, 0);
        assert_eq!(rationale.as_deref(), Some("真机走查录屏与单测均通过"));
        let kinds: Vec<&str> = files.iter().map(|f| f.kind.as_ref()).collect();
        assert_eq!(kinds, vec!["视频", "图片", "日志"]);
    }

    #[gpui_kit::test]
    fn ac_block_renders_rationale_row_only_when_non_empty(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{Context, Render, VisualTestContext};

        struct Host(SpecDetailCard);
        impl Render for Host {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let mut container = v_flex().w_full().gap(px(4.));
                for (ac_index, ac) in self.0.goals[0].acs.iter().enumerate() {
                    if let Some(rationale) = ac_worker_rationale(ac) {
                        container = container.child(ac_rationale_row(cx, 0, ac_index, &rationale));
                    }
                }
                container
            }
        }

        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let card = sample_card();
        let window = cx.add_window(|_, _| Host(card));
        let mut vcx = VisualTestContext::from_window(*window, cx);
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from("sd-ev-rationale-0-0"))
                .expect("有依据的 AC 应渲染依据行");
            let _ = window
                .try_find(ElementId::from("sd-ev-lbl-rationale-0-0"))
                .expect("应渲染「依据」标签");
            let rationale_text = gpui_kit::base::test_support::texts(window)
                .into_iter()
                .find(|t| t.path().last() == Some(&ElementId::from("sd-ev-rationale-text-0-0")))
                .map_or_default(|t| t.text().to_owned());
            assert_eq!(rationale_text, "真机走查录屏与单测均通过");
            assert!(
                window
                    .try_find(ElementId::from("sd-ev-rationale-0-1"))
                    .is_none(),
                "空依据 AC 不得渲染占位"
            );
        });
    }

    #[gpui_kit::test]
    fn standalone_evidence_block_renders_and_builds_doc_files(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{Context, Render, VisualTestContext};

        struct Host(SpecDetailCard);
        impl Render for Host {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let page = cx.entity().downgrade();
                let _ = page;
                v_flex().w_full().child(standalone_evidence_block(
                    cx,
                    &WeakEntity::new_invalid(),
                    &self.0,
                ))
            }
        }

        let mut card = sample_card();
        card.tasks.push(TaskCard {
            id: "t-walk".to_owned(),
            slug: "demo-spec".to_owned(),
            local_id: "4.4".to_owned(),
            title: "真机走查取证".to_owned(),
            status: "completed".to_owned(),
            expert: Some("ui-craftsman".to_owned()),
            deps: Vec::new(),
            waiting_on_me: Vec::new(),
        });
        card.standalone_evidence.push(AcTaskRef {
            task_id: "t-walk".to_owned(),
            commit: None,
            gate: Some("compile:1 fmt:1 lint:1 test:1".to_owned()),
            artifacts: vec![
                "evidence/shot.png".to_owned(),
                "evidence/run.log".to_owned(),
            ],
            debt: None,
            evidence: Some("walkthrough 2/2 PASS".to_owned()),
            settlement_seq: 1,
        });

        let dir = tempfile::tempdir().expect("tempdir");
        let ev_dir = dir.path().join("evidence");
        std::fs::create_dir_all(&ev_dir).expect("mkdir");
        std::fs::write(ev_dir.join("run.log"), b"ok").expect("write log");
        let (files, rationale) = build_evidence_doc_files(dir.path(), &card, usize::MAX, 0);
        assert_eq!(rationale.as_deref(), Some("walkthrough 2/2 PASS"));
        assert_eq!(files.len(), 2);

        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let window = cx.add_window(|_, _| Host(card));
        let mut vcx = VisualTestContext::from_window(*window, cx);
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let _ = window
                .try_find(ElementId::from("sd-ev-standalone"))
                .expect("应渲染独立取证与欠账清偿区块");
            let _ = window
                .try_find(ElementId::from("sd-ev-standalone-item-0"))
                .expect("应渲染独立取证任务项");
            let _ = window
                .try_find(ElementId::from("sd-ev-chip-18446744073709551615-0-0-0"))
                .expect("应渲染独立证据产物 chip");
        });
    }
}
