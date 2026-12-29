use std::fmt::Write as _;

use super::*;

use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::label::Label;
use gpui_kit::{
    AnyElement, App, ClickEvent, IntoElement, SharedString, WeakEntity, Window, div, px,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionIntent {
    Reject,
    Accept,
}

impl TransitionIntent {
    #[must_use]
    pub const fn target(self) -> SpecStatus {
        match self {
            Self::Reject => SpecStatus::InProgress,
            Self::Accept => SpecStatus::Completed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpecDetailEvent {
    SetView(SpecView),
    ToggleKpi(Option<KpiKind>),
    OpenTransition(TransitionIntent),
    OpenStatusTransition,
}

impl SpecDetailPage {
    /// KPI 五格视图模型（ui-usage §3）：数字染色已完成绿、阻塞红、AC 达标未全绿
    /// 琥珀（全绿后转绿），其余沿用概览页既有中性口径；选中态浅灰下划线。
    pub(super) fn kpi_cells(&self, page: &WeakEntity<Self>, card: &SpecDetailCard) -> Vec<KpiCell> {
        let dispatch = {
            move |kind: Option<KpiKind>| -> KpiClick {
                let page = page.clone();
                Rc::new(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let event = SpecDetailEvent::ToggleKpi(kind);
                    page.update(cx, |page, cx| page.handle_event(&event, window, cx))
                        .ok();
                })
            }
        };
        let ac_tone = if card.kpi.ac_total == 0 || card.kpi.ac_met == card.kpi.ac_total {
            KpiTone::Green
        } else {
            KpiTone::Amber
        };
        let blocked_tone = if card.kpi.blocked > 0 {
            KpiTone::Red
        } else {
            KpiTone::Green
        };
        let cells = [
            KpiCell {
                id: "sd-kpi-total",
                label: "任务总数",
                value: card.kpi.tasks_total.to_string().into(),
                tone: KpiTone::Green,
                active: false,
                tooltip: "点击回到全部任务投影",
                on_click: Some(dispatch(None)),
            },
            KpiCell {
                id: "sd-kpi-done",
                label: KpiKind::Done.label(),
                value: card.kpi.tasks_done.to_string().into(),
                tone: KpiTone::Green,
                active: self.kpi_filter == Some(KpiKind::Done),
                tooltip: "筛选已完成任务",
                on_click: Some(dispatch(Some(KpiKind::Done))),
            },
            KpiCell {
                id: "sd-kpi-running",
                label: KpiKind::Running.label(),
                value: card.kpi.in_progress.to_string().into(),
                tone: KpiTone::Green,
                active: self.kpi_filter == Some(KpiKind::Running),
                tooltip: "筛选进行中任务",
                on_click: Some(dispatch(Some(KpiKind::Running))),
            },
            KpiCell {
                id: "sd-kpi-blocked",
                label: KpiKind::Blocked.label(),
                value: card.kpi.blocked.to_string().into(),
                tone: blocked_tone,
                active: self.kpi_filter == Some(KpiKind::Blocked),
                tooltip: "筛选阻塞任务",
                on_click: Some(dispatch(Some(KpiKind::Blocked))),
            },
            KpiCell {
                id: "sd-kpi-ac",
                label: "AC 达标",
                value: format!("{}/{}", card.kpi.ac_met, card.kpi.ac_total).into(),
                tone: ac_tone,
                active: self.kpi_filter == Some(KpiKind::AcMet),
                tooltip: "筛选命中达标 AC 的任务",
                on_click: Some(dispatch(Some(KpiKind::AcMet))),
            },
        ];
        cells.into()
    }
}

#[must_use]
pub(super) fn format_spec_copy_text(
    head: &forge_dispatch::studio_read::SpecDetailHead,
    doc_rows: &[DocTreeRow],
) -> String {
    let base = PathBuf::from(".forge").join("specs").join(&head.slug);
    let spec_md = base.join("spec.md");
    let mut other_files = Vec::new();
    for row in doc_rows {
        if row.is_dir || row.rel == Path::new("spec.md") {
            continue;
        }
        other_files.push(row.rel.components().fold(base.clone(), |path, component| {
            path.join(component.as_os_str())
        }));
    }
    let mut out = String::new();
    let _ = writeln!(out, "# Spec: {}\n", head.title.trim());
    let _ = writeln!(out, "- Slug: `{}`", head.slug);
    let _ = writeln!(out, "- Spec 文档: `{}`", spec_md.display());
    if !other_files.is_empty() {
        out.push_str("- 相关文件:\n");
        for path in other_files {
            let _ = writeln!(out, "  - `{}`", path.display());
        }
    }
    out.trim_end().to_owned()
}

pub(super) fn page_head(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    card: &SpecDetailCard,
    doc_rows: &[DocTreeRow],
) -> AnyElement {
    let theme = cx.theme();
    let parsed_status = spec_status_of(&card.head.status);
    let status_text =
        parsed_status.map_or(UNKNOWN_STATUS, |status| StatusLabel::from(status).label);
    let has_transitions =
        parsed_status.is_some_and(|s| !SPEC_MACHINE.available_transitions(s).is_empty());
    let mut status_pill = div()
        .id("sd-status")
        .test_support()
        .flex_shrink_0()
        .test_text(SharedString::from(status_text))
        .child(pill(
            cx,
            parsed_status.map_or(PillVariant::Gray, spec_status_variant),
            status_text,
        ));
    if has_transitions {
        let page = page.clone();
        status_pill = status_pill.cursor_pointer().on_click(
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                let event = SpecDetailEvent::OpenStatusTransition;
                page.update(cx, |page, cx| page.handle_event(&event, window, cx))
                    .ok();
            },
        );
    }
    let head =
        h_flex()
            .w_full()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .id("sd-title")
                    .test_support()
                    .min_w_0()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(card.head.title.clone()),
            )
            .child(div().id("sd-copy-slot").flex_shrink_0().child(
                widgets::copy_button_with_tooltip(
                    "sd-copy",
                    format_spec_copy_text(&card.head, doc_rows),
                    "复制 Spec 信息",
                ),
            ))
            .child(
                Label::new(origin_line(&card.head))
                    .id("sd-origin")
                    .font_family(theme.mono_font_family.clone())
                    .text_size(px(11.5))
                    .text_color(theme.muted_foreground),
            )
            .child(status_pill);
    head.into_any_element()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn format_spec_copy_text_lists_spec_md_and_related_relative_paths() {
        let head = forge_dispatch::studio_read::SpecDetailHead {
            slug: "studio-v5".to_owned(),
            title: "Forge Studio v5".to_owned(),
            roadmap_slug: None,
            milestone_title: None,
            status: "in_progress".to_owned(),
            tiers: vec!["ui".to_owned()],
        };
        let rows = vec![
            DocTreeRow {
                rel: PathBuf::from("design"),
                name: "design".into(),
                is_dir: true,
            },
            DocTreeRow {
                rel: PathBuf::from("design/ui-design.md"),
                name: "ui-design.md".into(),
                is_dir: false,
            },
            DocTreeRow {
                rel: PathBuf::from("spec.md"),
                name: "spec.md".into(),
                is_dir: false,
            },
        ];
        let text = format_spec_copy_text(&head, &rows);
        let base = PathBuf::from(".forge").join("specs").join("studio-v5");
        let spec_md = base.join("spec.md");
        let design_md = base.join("design").join("ui-design.md");
        assert_eq!(
            text,
            format!(
                "# Spec: Forge Studio v5\n\n- Slug: `studio-v5`\n- Spec 文档: `{}`\n- 相关文件:\n  - `{}`",
                spec_md.display(),
                design_md.display()
            )
        );
    }
}
