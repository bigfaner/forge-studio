//! 状态映射与流转史装配正本：透视 / 里程碑页共用的纯函数，页面只调用。

use forge_dispatch::studio_read::HistoryRow;
use forge_spec::machines::{ObjectiveStatus, SpecStatus};

use crate::common::widgets::{HistoryEntry, HistoryLine, HistoryPill, PillVariant};

/// 目标态（Roadmap / Milestone）pill 词色：待开始灰、进行中主色、待验收琥珀、完成绿。
#[must_use]
pub fn objective_variant(status: &str) -> PillVariant {
    match status {
        "in_progress" => PillVariant::Accent,
        "awaiting_acceptance" => PillVariant::Amber,
        "completed" => PillVariant::Green,
        _ => PillVariant::Gray,
    }
}

/// Spec pill 词色：待评审 / 待验收琥珀、已批准 / 实现中主色、完成绿、其余灰。
#[must_use]
pub fn spec_variant(status: &str) -> PillVariant {
    match status {
        "awaiting_approval" | "awaiting_acceptance" => PillVariant::Amber,
        "approved" | "in_progress" => PillVariant::Accent,
        "completed" => PillVariant::Green,
        _ => PillVariant::Gray,
    }
}

#[must_use]
pub fn objective_status_of(status: &str) -> Option<ObjectiveStatus> {
    match status {
        "pending" => Some(ObjectiveStatus::Pending),
        "in_progress" => Some(ObjectiveStatus::InProgress),
        "awaiting_acceptance" => Some(ObjectiveStatus::AwaitingAcceptance),
        "completed" => Some(ObjectiveStatus::Completed),
        _ => None,
    }
}

#[must_use]
pub fn objective_key(status: ObjectiveStatus) -> &'static str {
    match status {
        ObjectiveStatus::Pending => "pending",
        ObjectiveStatus::InProgress => "in_progress",
        ObjectiveStatus::AwaitingAcceptance => "awaiting_acceptance",
        ObjectiveStatus::Completed => "completed",
    }
}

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
fn history_status_pill(status: &str) -> HistoryPill {
    use crate::common::labels::UNKNOWN_STATUS;
    if let Some(objective) = objective_status_of(status) {
        return HistoryPill {
            variant: objective_variant(status),
            label: objective.label().into(),
        };
    }
    if let Some(spec) = spec_status_of(status) {
        return HistoryPill {
            variant: spec_variant(status),
            label: spec.label().into(),
        };
    }
    HistoryPill {
        variant: PillVariant::Gray,
        label: UNKNOWN_STATUS.into(),
    }
}

/// 流转史行 → 修订记录卡条目（shell-common §3.3：from pill → to pill）。
#[must_use]
pub fn history_entries(rows: &[HistoryRow]) -> Vec<HistoryEntry> {
    rows.iter()
        .map(|row| HistoryEntry {
            line: HistoryLine::Transition {
                from: history_status_pill(&row.from_status),
                to: history_status_pill(&row.to_status),
            },
            note: (!row.note.is_empty()).then(|| row.note.clone().into()),
            actor: crate::common::labels::actor_label(Some(&row.actor)).into(),
            time: crate::common::labels::time_label(&row.created_at).into(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(note: &str) -> HistoryRow {
        HistoryRow {
            id: "t1".to_owned(),
            entity_kind: "spec".to_owned(),
            entity_id: "s1".to_owned(),
            title: "夹具".to_owned(),
            from_status: "draft".to_owned(),
            to_status: "approved".to_owned(),
            note: note.to_owned(),
            actor: "plugin".to_owned(),
            created_at: "2026-01-01".to_owned(),
        }
    }

    #[test]
    fn history_entries_empty_note_collapses_to_none() {
        let entries = history_entries(&[row("复核说明"), row("")]);
        assert_eq!(entries[0].note.as_deref(), Some("复核说明"));
        assert_eq!(entries[1].note, None);
    }
}
