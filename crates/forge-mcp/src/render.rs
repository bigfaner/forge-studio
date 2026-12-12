//! 回执拼装：中文首行 + 快照键值行；写工具回执末尾带「当前阶段」「下一步可做」两行。
//!
//! 阶段名取服务层返回的终态快照（连跳在服务层内部完成后才返回）；
//! 下一步指引按状态查一张静态表（参照 next-actions 的收窄版）。

use forge_spec::machines::SpecStatus;
use forge_spec::repos::{SpecRow, spec_status_to_str};

/// 状态 → 下一步指引的静态表。
#[must_use]
pub fn next_step_hint(status: SpecStatus) -> &'static str {
    match status {
        SpecStatus::Draft => "补齐 Goals/AC 后送审：transition_spec to=awaiting_approval",
        SpecStatus::AwaitingApproval => {
            "评审通过后批准：transition_spec to=approved（Goals 全 completed 时自动连跳待验收）"
        }
        SpecStatus::Approved => "机械边已自动进入实现中，无需调用工具",
        SpecStatus::InProgress => "实现完成后送验收：transition_spec to=awaiting_acceptance",
        SpecStatus::AwaitingAcceptance => {
            "完成需用户决定（human-only）；退回（transition_spec to=in_progress）可经工具执行但必须附理由"
        }
        SpecStatus::Completed => "终态：无后续流转",
        SpecStatus::Discarded => "恢复（to=draft）为人工专属且须附理由，请由用户在对话中明确决定",
    }
}

/// 阶段中文名。
#[must_use]
pub fn status_label(status: SpecStatus) -> &'static str {
    status.label()
}

/// Spec 快照键值行（四写动词共用投影）。
#[must_use]
pub fn spec_snapshot_lines(spec: &SpecRow) -> Vec<String> {
    vec![
        format!("- slug: {}", spec.slug),
        format!("- title: {}", spec.title),
        format!("- status: {}", spec_status_to_str(spec.status)),
        format!(
            "- tiers: {}",
            if spec.tiers.is_empty() {
                "(none)".to_owned()
            } else {
                spec.tiers.join("/")
            }
        ),
    ]
}

/// 写工具回执：首行 + 快照行 + 可选附加行 + 「当前阶段」「下一步可做」尾两行。
#[must_use]
pub fn write_receipt(headline: String, spec: &SpecRow, extra: Vec<String>) -> String {
    let mut lines = vec![headline];
    lines.extend(spec_snapshot_lines(spec));
    lines.extend(extra);
    lines.push(format!("当前阶段：{}", status_label(spec.status)));
    lines.push(format!("下一步可做：{}", next_step_hint(spec.status)));
    lines.join("\n")
}

/// create_spec 回执。
#[must_use]
pub fn create_receipt(spec: &SpecRow, doc_path: &str) -> String {
    write_receipt(
        format!(
            "Spec 已创建：{}（{}）",
            spec.slug,
            status_label(spec.status)
        ),
        spec,
        vec![format!("- doc: {doc_path}")],
    )
}

/// update_spec 回执；待评审态附「重新派评审」提示。
#[must_use]
pub fn update_receipt(spec: &SpecRow) -> String {
    let extra = if spec.status == SpecStatus::AwaitingApproval {
        vec![RE_REVIEW_HINT.to_owned()]
    } else {
        Vec::new()
    };
    write_receipt(
        format!(
            "Spec 已更新：{}（{}）",
            spec.slug,
            status_label(spec.status)
        ),
        spec,
        extra,
    )
}

/// replace_spec_goals 回执；待评审态附「重新派评审」提示。
#[must_use]
pub fn replace_goals_receipt(spec: &SpecRow) -> String {
    let extra = if spec.status == SpecStatus::AwaitingApproval {
        vec![RE_REVIEW_HINT.to_owned()]
    } else {
        Vec::new()
    };
    write_receipt(
        format!(
            "Spec 的 Goal 已整体替换：{}（{}）",
            spec.slug,
            status_label(spec.status)
        ),
        spec,
        extra,
    )
}

/// transition_spec 回执（终态快照含连跳）。
#[must_use]
pub fn transition_receipt(from_status: &str, spec: &SpecRow) -> String {
    let mut lines = vec![format!(
        "Spec {} 已从「{}」流转到「{}」",
        spec.slug,
        status_label(
            SpecStatus::ALL
                .into_iter()
                .find(|s| spec_status_to_str(*s) == from_status)
                .unwrap_or(spec.status)
        ),
        status_label(spec.status)
    )];
    lines.extend(spec_snapshot_lines(spec));
    lines.push(format!("当前阶段：{}", status_label(spec.status)));
    lines.push(format!("下一步可做：{}", next_step_hint(spec.status)));
    lines.join("\n")
}

/// 送审后原地修订提示（不经状态流转）。
const RE_REVIEW_HINT: &str = "修订后重新派评审：重新派 spec-reviewer 调 review_goal（复核行只追加、读最新文档），不经状态流转";

/// query_spec 回执（读工具，无尾两行）。
#[must_use]
pub fn query_receipt(
    spec: &SpecRow,
    goal_count: usize,
    goal_lines: &[String],
    doc_rel_path: Option<&str>,
    transition_rows: &[forge_spec::repos::TransitionRow],
    with_transitions: bool,
) -> String {
    let transition_count = transition_rows.len();
    let mut lines = vec![format!(
        "✓ 已查询 Spec：{}（{}）",
        spec.slug,
        status_label(spec.status)
    )];
    lines.push(format!("- goals: {goal_count}"));
    lines.extend(goal_lines.iter().cloned());
    if let Some(rel_path) = doc_rel_path {
        lines.push(format!("- doc: {rel_path}"));
    }
    if with_transitions {
        lines.push(format!("- transitions: {transition_count} (tail)"));
        for transition in transition_rows {
            lines.push(format!(
                "  - {} → {} by {}{}",
                transition.from_status,
                transition.to_status,
                transition.actor,
                transition
                    .note
                    .as_deref()
                    .map_or(String::new(), |note| format!("（{note}）"))
            ));
        }
    }
    lines.join("\n")
}

/// list_specs 回执（读工具，无尾两行）。
#[must_use]
pub fn list_receipt(specs: &[SpecRow]) -> String {
    let mut lines = vec![format!("Spec 清单：共 {} 个", specs.len())];
    for spec in specs {
        lines.push(format!(
            "- {} [{}] {}",
            spec.slug,
            spec_status_to_str(spec.status),
            spec.title
        ));
    }
    lines.join("\n")
}
