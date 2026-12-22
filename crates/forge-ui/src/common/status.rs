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
        label: status.to_owned().into(),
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
            note: None,
            actor: row.actor.clone().into(),
            time: row.created_at.clone().into(),
        })
        .collect()
}
