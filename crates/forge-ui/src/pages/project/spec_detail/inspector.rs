use std::path::Path;

use super::*;

use gpui_kit::base::TestTextExt as _;

const INS_KEY_WIDTH: f32 = 68.;

/// 盒内键值行的值（带查询 id；单行省略）。
fn ins_value(id: &'static str, text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_size(px(12.))
        .child(text.into())
}

/// 盒容器（ui-usage §3.7 `.ins-box`）：边框圆角盒，title 为 (查询 id, 文案)。
fn ins_box(
    id: &'static str,
    title: Option<(&'static str, &str)>,
    cx: &App,
    body: Vec<AnyElement>,
) -> AnyElement {
    let theme = cx.theme();
    let mut box_el = v_flex()
        .id(id)
        .test_support()
        .w_full()
        .flex_col()
        .gap(px(10.))
        .border_1()
        .border_color(theme.border)
        .rounded(px(8.))
        .p(px(12.));
    if let Some((title_id, title)) = title {
        box_el = box_el.child(
            div()
                .id(title_id)
                .test_support()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_owned()),
        );
    }
    box_el.children(body).into_any_element()
}

/// 右栏头（`.ins-head`）：slug 600 + 状态 pill。
fn ins_head(cx: &App, card: &SpecDetailCard) -> AnyElement {
    let status = spec_status_of(&card.head.status);
    let status_variant = status.map_or(PillVariant::Gray, spec_status_variant);
    let status_label = status.map_or(UNKNOWN_STATUS, |known| StatusLabel::from(known).label);
    h_flex()
        .id("sd-ins-head")
        .test_support()
        .w_full()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(
            div()
                .id("sd-ins-slug")
                .test_support()
                .min_w_0()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(card.head.slug.clone()),
        )
        .child(
            div()
                .id("sd-ins-status")
                .test_support()
                .flex_shrink_0()
                .test_text(SharedString::from(status_label))
                .child(pill(cx, status_variant, status_label)),
        )
        .into_any_element()
}

/// 盒① 概览（ui-usage §3.7）：标题 / 里程碑 / 档位（tier-chip 多枚）/ AC 达标比。
fn ins_overview_box(cx: &App, card: &SpecDetailCard) -> AnyElement {
    let tier_chips = if card.head.tiers.is_empty() {
        ins_value("sd-ins-tiers", "—").into_any_element()
    } else {
        h_flex()
            .id("sd-ins-tiers")
            .test_support()
            .flex_wrap()
            .gap(px(4.))
            .children(card.head.tiers.iter().map(|tier| {
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "sd-ins-tier-{tier}"
                    ))))
                    .test_support()
                    .child(tier_chip(cx, tier.clone()))
            }))
            .into_any_element()
    };
    ins_box(
        "sd-ins-box-head",
        None,
        cx,
        vec![
            kv_row_w(
                cx,
                INS_KEY_WIDTH,
                "标题",
                ins_value("sd-ins-title", card.head.title.clone()),
            )
            .into_any_element(),
            kv_row_w(
                cx,
                INS_KEY_WIDTH,
                "里程碑",
                ins_value(
                    "sd-ins-milestone",
                    card.head
                        .milestone_title
                        .clone()
                        .unwrap_or_else(|| "—".to_owned()),
                ),
            )
            .into_any_element(),
            kv_row_w(cx, INS_KEY_WIDTH, "档位", tier_chips).into_any_element(),
            kv_row_w(
                cx,
                INS_KEY_WIDTH,
                "AC 达标",
                ins_value(
                    "sd-ins-ac",
                    ac_ratio_text(card.kpi.ac_met, card.kpi.ac_total),
                ),
            )
            .into_any_element(),
        ],
    )
    .into_any_element()
}

/// 盒② 检查点指标（ui-usage §3.7）：中文五项；无检查点整盒空态文案。
fn ins_checkpoints_box(cx: &App, metrics: &CheckpointMetrics) -> AnyElement {
    let theme = cx.theme();
    let body = match metrics.snapshots {
        None => v_flex().child(
            div()
                .id("sd-ins-cp-empty")
                .test_support()
                .text_size(px(12.))
                .text_color(theme.muted_foreground)
                .child("暂无检查点"),
        ),
        Some(snapshot) => v_flex()
            .gap(px(6.))
            .child(kv_row_w(
                cx,
                INS_KEY_WIDTH,
                "检查点",
                ins_value(
                    "sd-ins-cp",
                    format!("{}/{}", metrics.completed, metrics.total),
                ),
            ))
            .child(kv_row_w(
                cx,
                INS_KEY_WIDTH,
                "任务数",
                ins_value("sd-ins-tasks", snapshot.tasks_total.to_string()),
            ))
            .child(kv_row_w(
                cx,
                INS_KEY_WIDTH,
                "提交数",
                ins_value("sd-ins-commits", snapshot.commits_total.to_string()),
            ))
            .child(kv_row_w(
                cx,
                INS_KEY_WIDTH,
                "修复数",
                ins_value("sd-ins-fixes", snapshot.fixes_total.to_string()),
            ))
            .child(kv_row_w(
                cx,
                INS_KEY_WIDTH,
                "证据欠账",
                ins_value("sd-ins-debts", snapshot.evidence_debts_total.to_string()),
            )),
    };
    ins_box(
        "sd-ins-box-checkpoints",
        Some(("sd-ins-cp-title", "检查点指标")),
        cx,
        vec![body.into_any_element()],
    )
    .into_any_element()
}

/// 盒③ 文档（ui-usage §3.7 / §1.1B）：规格目录左对齐目录树——目录行可折叠、
/// 文件行点击开文档序列弹窗；深度缩进按 `Path::components` 数；空目录「暂无文档」。
fn ins_docs_box(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    doc_rows: &[DocTreeRow],
    collapsed: &std::collections::HashSet<PathBuf>,
) -> AnyElement {
    let theme = cx.theme();
    let mono = theme.mono_font_family.clone();
    let mut hide_below: Option<usize> = None;
    let rows = doc_rows
        .iter()
        .filter_map(|row| {
            let depth = row.depth();
            if let Some(hidden) = hide_below {
                if depth > hidden {
                    return None;
                }
                hide_below = None;
            }
            if row.is_dir && collapsed.contains(&row.rel) {
                hide_below = Some(depth);
            }
            Some((row, depth))
        })
        .map(|(row, depth)| {
            let row_id = SharedString::from(format!(
                "sd-doc-{}-{}",
                if row.is_dir { "dir" } else { "file" },
                row.rel.display()
            ));
            let page = page.clone();
            let rel = row.rel.clone();
            let indent = px(2. + f32::from(u16::try_from(depth).unwrap_or(u16::MAX)) * 14.);
            h_flex()
                .id(ElementId::Name(row_id))
                .test_support()
                .items_center()
                .gap(px(4.))
                .w_full()
                .pl(indent)
                .py(px(2.))
                .rounded(px(5.))
                .cursor_pointer()
                .hover(move |this| this.bg(theme.list_hover))
                .on_click(move |_, window, cx| {
                    page.update(cx, |page: &mut SpecDetailPage, cx| {
                        if rel_is_dir(&rel, &page.doc_rows) {
                            page.toggle_doc_dir(&rel, cx);
                        } else {
                            page.open_doc_tree_file(&rel, window, cx);
                        }
                    })
                    .ok();
                })
                .child(if row.is_dir {
                    div()
                        .text_size(px(10.))
                        .text_color(theme.muted_foreground)
                        .child(if collapsed.contains(&row.rel) {
                            "▸"
                        } else {
                            "▾"
                        })
                        .into_any_element()
                } else {
                    div()
                        .font_family(mono.clone())
                        .text_size(px(11.))
                        .text_color(theme.muted_foreground)
                        .child("⌁")
                        .into_any_element()
                })
                .child({
                    let name_id = SharedString::from(format!("sd-doc-name-{}", row.rel.display()));
                    div()
                        .id(ElementId::Name(name_id))
                        .test_support()
                        .min_w_0()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_size(px(12.))
                        .child(row.name.clone())
                })
                .into_any_element()
        })
        .collect::<Vec<_>>();
    let body = if rows.is_empty() {
        v_flex().child(
            div()
                .id("sd-docs-empty")
                .test_support()
                .text_size(px(12.))
                .text_color(theme.muted_foreground)
                .child("暂无文档"),
        )
    } else {
        v_flex().gap(px(1.)).children(rows)
    };
    ins_box(
        "sd-ins-box-docs",
        Some(("sd-ins-docs-title", "文档")),
        cx,
        vec![body.into_any_element()],
    )
    .into_any_element()
}

/// 行点击分发依据（显示 = 行为一致）：rel 是否目录行，以装配期树行为准。
fn rel_is_dir(rel: &Path, doc_rows: &[DocTreeRow]) -> bool {
    doc_rows.iter().any(|row| row.rel == rel && row.is_dir)
}

/// 右栏 SpecInspector（ui-usage §3.7）：ins-head slug 600 + 状态 pill；盒① 标题 /
/// 里程碑 / 档位（tier-chip 多枚）/ AC 达标比；盒②检查点指标五项（无检查点空态）；
/// 盒③文档规格目录左对齐目录树（可折叠、点击开单文件弹窗、空态「暂无文档」）；不设「一键验收」。
pub(super) fn inspector_body(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    card: &SpecDetailCard,
    doc_rows: &[DocTreeRow],
    collapsed: &std::collections::HashSet<PathBuf>,
) -> AnyElement {
    v_flex()
        .id("sd-ins-body")
        .test_support()
        .w_full()
        .flex_col()
        .gap(px(12.))
        .p(px(12.))
        .child(ins_head(cx, card))
        .child(ins_overview_box(cx, card))
        .child(ins_checkpoints_box(cx, &card.inspector.checkpoints))
        .child(ins_docs_box(cx, page, doc_rows, collapsed))
        .into_any_element()
}
