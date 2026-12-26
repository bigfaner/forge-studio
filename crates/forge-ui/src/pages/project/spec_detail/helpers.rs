use super::*;

#[must_use]
pub fn spec_status_of(status: &str) -> Option<SpecStatus> {
    match status {
        "draft" => Some(SpecStatus::Draft),
        "awaiting_approval" => Some(SpecStatus::AwaitingApproval),
        "approved" => Some(SpecStatus::Approved),
        "in_progress" => Some(SpecStatus::InProgress),
        "awaiting_acceptance" => Some(SpecStatus::AwaitingAcceptance),
        "completed" => Some(SpecStatus::Completed),
        "discarded" => Some(SpecStatus::Discarded),
        _ => None,
    }
}

#[must_use]
pub fn spec_status_variant(status: SpecStatus) -> PillVariant {
    match status {
        SpecStatus::AwaitingApproval | SpecStatus::AwaitingAcceptance => PillVariant::Amber,
        SpecStatus::Completed => PillVariant::Green,
        _ => PillVariant::Gray,
    }
}

#[must_use]
pub fn view_title(view: SpecView) -> &'static str {
    match view {
        SpecView::AcLink => "AC ↔ Task 连线",
        SpecView::Evidence => "Goal 与 AC 证据",
        SpecView::Dag => "任务 DAG",
        SpecView::Swimlane => "任务泳道",
    }
}

impl SpecView {
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::AcLink => 0,
            Self::Evidence => 1,
            Self::Dag => 2,
            Self::Swimlane => 3,
        }
    }

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::Evidence,
            2 => Self::Dag,
            3 => Self::Swimlane,
            _ => Self::AcLink,
        }
    }
}

/// 读面 `AcEvidence.id` 是内核随机 id，不用于显示；代号 `AC-x.y`：x = Goal 序、y = AC 序（1 起）。
#[must_use]
pub fn ac_label(goal_index: usize, ac_index: usize) -> String {
    format!("AC-{}.{}", goal_index + 1, ac_index + 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AcStatus {
    Met,
    Unmet,
    NoTaskData,
}

impl AcStatus {
    /// 读面状态字符串 → 三态（内核单源 `AcAggregate` 口径，1.2 收口）；未知字符串落 `None`，调用方按中性灰兜底。
    #[must_use]
    pub fn of(status: &str) -> Option<Self> {
        match status {
            "met" => Some(Self::Met),
            "unmet" => Some(Self::Unmet),
            "no-task-data" => Some(Self::NoTaskData),
            _ => None,
        }
    }

    #[must_use]
    pub const fn dot(self) -> u32 {
        match self {
            Self::Met => DOT_GREEN,
            Self::Unmet => DOT_AMBER,
            Self::NoTaskData => DOT_NEUTRAL,
        }
    }
}

#[must_use]
pub fn gate_pill(gate: Option<&str>) -> Option<(PillVariant, &'static str)> {
    let gate = gate?;
    if gate.is_empty() {
        return None;
    }
    let passed = !gate.split(' ').any(|item| item.ends_with(":0"));
    let variant = if passed {
        PillVariant::Green
    } else {
        PillVariant::Red
    };
    Some((variant, crate::common::labels::gate_verdict_label(passed)))
}

/// total 0 无百分比，只给 0/0（ui-usage §3.7 盒①）。
#[must_use]
pub fn ac_ratio_text(met: u64, total: u64) -> String {
    match met.checked_mul(100).and_then(|pct| pct.checked_div(total)) {
        Some(pct) => format!("{met}/{total} ({pct}%)"),
        None => "0/0".to_owned(),
    }
}

/// 行内同文案 pill 会撞 `tag-{text}` id，包一层带行号的查询名。
pub(super) fn named_pill(
    id: String,
    cx: &App,
    variant: PillVariant,
    text: impl Into<SharedString>,
) -> impl IntoElement {
    div()
        .id(ElementId::Name(SharedString::from(id)))
        .test_support()
        .flex_shrink_0()
        .child(pill(cx, variant, text))
}

/// 「打开所属文件夹」opener
pub(crate) fn folder_opener() -> impl Fn(&Path, &mut Window, &mut App) + 'static {
    move |dir: &Path, window: &mut Window, cx: &mut App| {
        if let Some(handle) = cx.try_global::<crate::common::opener::FolderOpenerHandle>() {
            (Arc::clone(&handle.0))(dir, window, cx);
        }
    }
}
