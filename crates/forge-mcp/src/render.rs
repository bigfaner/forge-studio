//! 写工具回执末尾固定附「当前阶段」「下一步可做」两行，阶段名取服务层连跳后的终态快照。
//!
//! 领取回执的单一事实源在 [`crate::tools::claim_tools::render_claim_receipt`]，
//! 此处转出口供 `forge hook stop` 复用同一份渲染。

pub use crate::tools::claim_tools::{
    ExpertProbe, HostAgentDirProbe, ProbeContext, ProbeHost, render_claim_receipt,
};

use forge_spec::machines::SpecStatus;
use forge_spec::repos::{SpecRow, spec_status_to_str};

#[must_use]
pub fn task_write_receipt(headline: String, lines: Vec<String>, next_steps: &[String]) -> String {
    let mut all = vec![headline];
    all.extend(lines);
    all.push(format!("\n下一步：{}", next_steps.join("；")));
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
        SpecStatus::Draft => {
            "继续完善文档；用户要求送审后流转到待评审：transition_spec to=awaiting_approval"
        }
        SpecStatus::AwaitingApproval => {
            "派子代理评审（用户要求时执行）；用户审阅后批准：transition_spec to=approved（Goals 全 completed 时自动连跳待验收），或按用户显式指令驳回（须附理由）"
        }
        SpecStatus::Approved => {
            "做设计（用户要求时走 to-design 技能）；拆解任务走 to-tasks 技能，是否执行由用户明确指示，首次派发时转入实现中"
        }
        SpecStatus::InProgress => {
            "继续、暂停或停止任务循环（dispatch_task / stop_task_loop）；全部 Goal 完成后送验收：transition_spec to=awaiting_acceptance"
        }
        SpecStatus::AwaitingAcceptance => {
            "呈交 AC 投影（query_spec include=acProjection）与提交清单，不做新改动；完成需用户决定（human-only）；退回（transition_spec to=in_progress）须附理由"
        }
        SpecStatus::Completed => {
            "终态：无后续流转；本 spec 已冻结，不改、不再拆解，新需求另起 Spec"
        }
        SpecStatus::Discarded => {
            "只读留档：不推进 Goal、不派任务、不改文档；恢复（to=draft）为人工专属且须附理由，请由用户在对话中明确决定"
        }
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
pub fn update_receipt(spec: &SpecRow, goal_advances: &[String]) -> String {
    let mut extra: Vec<String> = if spec.status == SpecStatus::AwaitingApproval {
        vec![RE_REVIEW_HINT.to_owned()]
    } else {
        Vec::new()
    };
    extra.extend(goal_advances.iter().map(|line| format!("- {line}")));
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
    lines.extend(stage_instruction(from_status, spec.status));
    lines.push(format!("当前阶段：{}", status_label(spec.status)));
    lines.push(format!("下一步可做：{}", next_step_hint(spec.status)));
    lines.join("\n")
}

/// dsh 侧由阶段问询弹框承载决定的两条边（送审、批准）；MCP 无问询缝，改由回执的
/// 自然语言指示交 agent 在对话里向用户确认后执行。其余边无阶段问题。
fn stage_instruction(from_status: &str, to: SpecStatus) -> Option<String> {
    let from = SpecStatus::ALL
        .into_iter()
        .find(|s| spec_status_to_str(*s) == from_status)?;
    let instruction = match (from, to) {
        (SpecStatus::Draft, SpecStatus::AwaitingApproval) => REVIEW_DISPATCH_INSTRUCTION,
        (SpecStatus::AwaitingApproval, SpecStatus::Approved) => DESIGN_PROCEED_INSTRUCTION,
        _ => return None,
    };
    Some(instruction.to_owned())
}

const REVIEW_DISPATCH_INSTRUCTION: &str = "阶段指令（评审派发）：先向用户确认是否派子代理评审及评审哪些方面——①派评审，按 spec 内容提出候选方面（架构与设计 / 自洽性 / 可测试性 / 量级与拆批）供用户确认；②派评审，由用户指定方面；③不派评审，等用户自行审阅。两项都经用户确认，确认前不派评审。派评审时每个方面请一位对口子代理，结论在对话里汇总、不落盘。";

const DESIGN_PROCEED_INSTRUCTION: &str = "阶段指令（设计）：先向用户确认是否做设计——①做设计，走 to-design 技能，产物清单与范围由该技能经用户确认；②做设计，只出设计文档，走 to-design 技能；③不做设计。确认前不设计；不做设计时等用户指令，不自行拆解任务。拆解任务走 to-tasks 技能，是否执行由用户明确指示。";

const RE_REVIEW_HINT: &str = "修订后重新派子代理评审，结论在对话里汇总，不经状态流转";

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
