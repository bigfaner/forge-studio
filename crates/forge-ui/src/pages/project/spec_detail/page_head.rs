use super::*;

use gpui_kit::base::TestTextExt as _;

/// 待验收态（页头两按钮只在待验收显示）。
const AWAITING_ACCEPTANCE: &str = "awaiting_acceptance";

/// 页头两按钮预选的边：打回 → in_progress（须填说明）、验收通过 → completed（人专边）。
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

    #[must_use]
    pub const fn button_id(self) -> &'static str {
        match self {
            Self::Reject => "sd-reject",
            Self::Accept => "sd-accept",
        }
    }

    #[must_use]
    pub const fn button_label(self) -> &'static str {
        match self {
            Self::Reject => "打回",
            Self::Accept => "✓ 验收通过",
        }
    }
}

/// 页面事件词汇表（architecture §3）：区块回调一律上抛本枚举，页面统一分派。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpecDetailEvent {
    SetView(SpecView),
    ToggleKpi(Option<KpiKind>),
    OpenTransition(TransitionIntent),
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

/// 页头（ui-usage §3）：标题 + `slug · 路线图 › 里程碑` + 待验收两按钮。
pub(super) fn page_head(
    cx: &App,
    page: &WeakEntity<SpecDetailPage>,
    card: &SpecDetailCard,
) -> AnyElement {
    let theme = cx.theme();
    let status_text = spec_status_of(&card.head.status)
        .map_or(UNKNOWN_STATUS, |status| StatusLabel::from(status).label);
    let mut head = h_flex()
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
        .child(
            Label::new(origin_line(&card.head))
                .id("sd-origin")
                .font_family(theme.mono_font_family.clone())
                .text_size(px(11.5))
                .text_color(theme.muted_foreground),
        )
        .child(
            div()
                .id("sd-status")
                .test_support()
                .flex_shrink_0()
                .test_text(SharedString::from(status_text))
                .child(pill(
                    cx,
                    spec_status_of(&card.head.status)
                        .map_or(PillVariant::Gray, spec_status_variant),
                    status_text,
                )),
        );
    if card.head.status == AWAITING_ACCEPTANCE {
        for intent in [TransitionIntent::Reject, TransitionIntent::Accept] {
            let button = Button::new(intent.button_id())
                .small()
                .label(intent.button_label());
            let button = match intent {
                TransitionIntent::Reject => button.danger(),
                TransitionIntent::Accept => button.primary(),
            };
            head = head.child(button.on_click({
                let page = page.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    let event = SpecDetailEvent::OpenTransition(intent);
                    page.update(cx, |page, cx| page.handle_event(&event, window, cx))
                        .ok();
                }
            }));
        }
    }
    head.into_any_element()
}
