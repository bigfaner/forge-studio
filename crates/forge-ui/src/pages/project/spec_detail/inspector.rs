use std::path::Path;

use super::*;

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
    let status_variant =
        spec_status_of(&card.head.status).map_or(PillVariant::Gray, spec_status_variant);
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
                .child(pill(cx, status_variant, card.head.status.clone())),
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

/// 盒③ 文档（ui-usage §3.7）：只列规格与设计，点击开文档序列弹窗（单文件）。
fn ins_docs_box(cx: &App, page: &WeakEntity<SpecDetailPage>, docs: &[DocRef]) -> AnyElement {
    let theme = cx.theme();
    let doc_rows = inspector_doc_entries(docs)
        .into_iter()
        .enumerate()
        .map(|(index, (kind, rel_path))| {
            let name = Path::new(&rel_path).file_name().map_or_else(
                || rel_path.clone(),
                |name| name.to_string_lossy().into_owned(),
            );
            Button::new(SharedString::from(format!("sd-ins-doc-{index}")))
                .xsmall()
                .ghost()
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(px(11.))
                                .child(format!("⌁ {name}")),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(theme.muted_foreground)
                                .child(kind.clone()),
                        ),
                )
                .on_click({
                    let page = page.clone();
                    move |_, window, cx| {
                        page.update(cx, |page: &mut SpecDetailPage, cx| {
                            page.open_ins_doc(index, window, cx);
                        })
                        .ok();
                    }
                })
                .into_any_element()
        })
        .collect();
    ins_box(
        "sd-ins-box-docs",
        Some(("sd-ins-docs-title", "文档")),
        cx,
        doc_rows,
    )
    .into_any_element()
}

/// 右栏 SpecInspector（ui-usage §3.7）：ins-head slug 600 + 状态 pill；盒① 标题 /
/// 里程碑 / 档位（tier-chip 多枚）/ AC 达标比；盒②检查点指标五项（无检查点空态）；
/// 盒③文档只列规格与设计（点击开单文件弹窗）；不设「一键验收」。
pub(super) fn inspector_body(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    card: &SpecDetailCard,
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
        .child(ins_docs_box(cx, page, &card.inspector.docs))
        .into_any_element()
}
