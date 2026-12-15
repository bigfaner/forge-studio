//! 写工具回执末尾固定附「当前阶段」「下一步可做」两行，阶段名取服务层连跳后的终态快照。
//!
//! 领取回执的单一事实源在 [`crate::tools::claim_tools::render_claim_receipt`]，
//! 此处转出口供 `forge hook stop` 复用同一份渲染。

pub use crate::tools::claim_tools::{ExpertProbe, render_claim_receipt};

use forge_spec::machines::SpecStatus;
use forge_spec::repos::{SpecRow, spec_status_to_str};

#[must_use]
pub fn task_write_receipt(headline: String, lines: Vec<String>, next_steps: &[String]) -> String {
    let mut all = vec![headline];
    all.extend(lines);
    all.push(format!("下一步：{}", next_steps.join("；")));
    all.join("\n")
}

#[must_use]
pub fn task_read_receipt(
    headline: String,
    lines: Vec<String>,
    suggestion: Option<String>,
) -> String {
    let mut all = vec![headline];
    all.extend(lines);
    if let Some(suggestion) = suggestion {
        all.push(suggestion);
    }
    all.join("\n")
}

#[must_use]
pub fn next_step_hint(status: SpecStatus) -> &'static str {
    match status {
        SpecStatus::Draft => "补齐 Goals/AC 后送审：transition_spec to=awaiting_approval",
        SpecStatus::AwaitingApproval => {
            "需要时派专家评审（用户在对话里要求时执行）；评审通过后批准：transition_spec to=approved（Goals 全 completed 时自动连跳待验收）"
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

#[must_use]
pub fn status_label(status: SpecStatus) -> &'static str {
    status.label()
}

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

#[must_use]
pub fn write_receipt(headline: String, spec: &SpecRow, extra: Vec<String>) -> String {
    let mut lines = vec![headline];
    lines.extend(spec_snapshot_lines(spec));
    lines.extend(extra);
    lines.push(format!("当前阶段：{}", status_label(spec.status)));
    lines.push(format!("下一步可做：{}", next_step_hint(spec.status)));
    lines.join("\n")
}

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
    if from_status == spec_status_to_str(SpecStatus::Draft)
        && spec.status == SpecStatus::AwaitingApproval
    {
        lines.push(REVIEW_DISPATCH_INSTRUCTION.to_owned());
    }
    lines.push(format!("当前阶段：{}", status_label(spec.status)));
    lines.push(format!("下一步可做：{}", next_step_hint(spec.status)));
    lines.join("\n")
}

const REVIEW_DISPATCH_INSTRUCTION: &str = "阶段指令（评审派发）：评审只经用户选择触发——先在回复里向用户确认是否派专家评审，三选一：①派评审，评审方面按 spec 内容确定；②派评审，由用户指定重点评审的方面（架构与设计 / 自洽性 / 可测试性 / 量级与拆批）；③不派评审，等用户自行审阅。用户未选前不自行开始评审；选派后每个方面请一位对口专家，评审结论在对话里汇总、不落盘。";

const RE_REVIEW_HINT: &str = "修订后重新派评审：重新派 spec-reviewer 调 review_goal（复核行只追加、读最新文档），不经状态流转";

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
