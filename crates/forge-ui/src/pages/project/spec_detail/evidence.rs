use std::path::Path;

use super::*;

use super::docs::evidence_doc_files;
use super::helpers::{folder_opener, named_pill};
use super::views::view_body;
use crate::studio_read::commit_read_deps;

impl SpecDetailPage {
    /// 证据视图任务 pill 点击：写流转弹窗目标 state（2.8 接线开窗与写缝）。
    pub fn request_task_transition(&mut self, task_id: String, cx: &mut Context<Self>) {
        if self.transition_target.as_deref() != Some(task_id.as_str()) {
            self.transition_target = Some(task_id);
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
        let deps = commit_read_deps(&self.project_key);
        self.commit_host.consume(commit_hash, deps, window, cx);
        cx.notify();
    }

    /// 证据 chip 点击 → 文档序列弹窗：序列 = 该 AC 全任务产物并集，从点中项开始。
    pub fn open_evidence_docs(
        &mut self,
        goal_index: usize,
        ac_index: usize,
        artifact: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(card) = self.spec.as_ref() else {
            return;
        };
        let root = decision_doc_root(&self.project_key);
        let mut files = evidence_doc_files(&root, card, goal_index, ac_index).0;
        if files.is_empty() {
            return;
        }
        let clicked = root.join(artifact);
        let start = files
            .iter()
            .position(|file| file.path == clicked)
            .unwrap_or(0);
        let state = DocSequenceState::new(std::mem::take(&mut files), folder_opener(), cx);
        state.update(cx, |docs, cx| docs.start_at(start, cx));
        self.evidence_docs = Some(state.clone());
        window.open_dialog(cx, move |_, window, cx| {
            doc_sequence_dialog(&state, window, cx)
        });
    }
}

/// AC 证据视图（ui-usage §3.2）：按 Goal 分块，块头 `G{n} · 标题` + 绿 pill
/// `n/m AC`；每条 AC 一行（状态点 + AC-x.y 等宽 + 文案），下方按任务分组多行
/// `.ac-ev`（任务 pill 可点 → 流转弹窗 + 提交哈希 + gate + 证据 chip + 欠账）；
/// 不渲染「检视」。`expanded_sources` = 已展开源码组的行键（渲染期读旁路实体）。
pub(super) fn evidence_body(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    expanded_sources: &Entity<std::collections::HashSet<String>>,
    card: Option<&SpecDetailCard>,
) -> AnyElement {
    let Some(card) = card else {
        return view_body(cx, SpecView::Evidence);
    };
    let blocks: Vec<AnyElement> = card
        .goals
        .iter()
        .enumerate()
        .map(|(goal_index, goal)| goal_block(cx, page, expanded_sources, goal_index, goal, card))
        .collect();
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

/// Goal 分块（ui-usage §3.2 `.goal-blk`）。
fn goal_block(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    expanded_sources: &Entity<std::collections::HashSet<String>>,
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
        .children(goal.acs.iter().enumerate().map(|(ac_index, ac)| {
            ac_block(cx, page, expanded_sources, goal_index, ac_index, ac, card)
        }))
        .into_any_element()
}

/// AC 行 + 下方按任务分组的证据行（ui-usage §3.2 `.ac-row` 网格 16px 1fr）。
fn ac_block(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    expanded_sources: &Entity<std::collections::HashSet<String>>,
    goal_index: usize,
    ac_index: usize,
    ac: &AcEvidence,
    card: &SpecDetailCard,
) -> AnyElement {
    let theme = cx.theme();
    let dot = AcStatus::of(&ac.status).map_or(DOT_NEUTRAL, AcStatus::dot);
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
                        expanded_sources,
                        (goal_index, ac_index),
                        task_index,
                        reference,
                        task,
                    )
                })
        })
        .collect();
    v_flex()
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
        )
        .children(rows)
        .into_any_element()
}

/// 证据行（ui-usage §3.2 `.ac-ev`，间距 4）：任务 pill（可点 → 流转弹窗）+
/// 提交哈希 pill（等宽）+ gate pill（全绿 PASS / 含失败 FAIL）+ 证据 chip
/// （▣ 图片 / ⌁ 其余，点击 → 文档序列弹窗）+ 欠账 pill（琥珀）。
/// 四类元素各带「任务 / 提交 / 门禁 / 证据」标签（ui-usage §8）。
#[expect(
    clippy::too_many_lines,
    reason = "五类元素的齐备/缺席分支同处一行装配，拆分会散落同一行语义"
)]
fn evidence_row(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    expanded_sources: &Entity<std::collections::HashSet<String>>,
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
                            page.request_task_transition(task_id.clone(), cx);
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
        row = row
            .child(row_label(cx, format!("sd-ev-lbl-commit-{row_key}"), "提交"))
            .child(commit_pill(
                format!("sd-ev-commit-{row_key}"),
                cx,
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
    if !ordered.is_empty() {
        row = row.child(row_label(cx, format!("sd-ev-lbl-ev-{row_key}"), "证据"));
    }
    for (artifact_index, artifact) in ordered[..split].iter().copied().enumerate() {
        row = row.child(artifact_chip_button(
            cx,
            page,
            ac_pos,
            &row_key,
            artifact_index,
            artifact,
        ));
    }
    let source_count = ordered.len() - split;
    if source_count > 0 {
        row = row.child(source_toggle_button(cx, page, &row_key, source_count));
        if expanded_sources.read(cx).contains(&row_key) {
            for (source_index, artifact) in ordered[split..].iter().copied().enumerate() {
                row = row.child(artifact_chip_button(
                    cx,
                    page,
                    ac_pos,
                    &row_key,
                    split + source_index,
                    artifact,
                ));
            }
        }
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

/// 源码组折叠开关：标题计数，点击展开/收起（源码组默认折叠）。
fn source_toggle_button(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    row_key: &str,
    source_count: usize,
) -> AnyElement {
    let row_key_owned = row_key.to_owned();
    let page_toggle = page.clone();
    Button::new(SharedString::from(format!("sd-ev-src-toggle-{row_key}")))
        .xsmall()
        .ghost()
        .child(chip_file(cx, format!("源码 {source_count}")))
        .on_click(move |_, _, cx| {
            page_toggle
                .update(cx, |page: &mut SpecDetailPage, cx| {
                    page.toggle_source(&row_key_owned.clone(), cx);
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

/// 证据产物分组（chip 排序口径）：图片 → 日志/文档 → 源码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ArtifactGroup {
    Image,
    LogDoc,
    Source,
}

/// 按扩展名分组：图片扩展名走 `chip_file` 同一判定；`.log` / `.md` 为日志/文档，其余算源码。
#[must_use]
fn artifact_group(artifact: &str) -> ArtifactGroup {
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

/// 证据 chip 展示序：图片 → 日志/文档 → 源码（同组内保持读面原序，稳定排序）。
#[must_use]
pub(super) fn ordered_artifacts(artifacts: &[String]) -> Vec<&str> {
    let mut ordered: Vec<(&str, ArtifactGroup)> = artifacts
        .iter()
        .map(|artifact| (artifact.as_str(), artifact_group(artifact)))
        .collect();
    ordered.sort_by_key(|(_, group)| *group);
    ordered.into_iter().map(|(artifact, _)| artifact).collect()
}
