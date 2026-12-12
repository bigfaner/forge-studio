//! 工具面：名→handler 的注册表按组装配（规格六工具 + 路线图五工具 + 里程碑六工具 +
//! restore_context + 目录双工具）。

pub mod context;
pub mod dir_tools;
pub mod milestone_tools;
pub mod restore;
pub mod roadmap_tools;
pub mod spec_tools;

use forge_infra::status_machine::StateMachine;
use forge_spec::machines::{MILESTONE_MACHINE, ObjectiveStatus, ROADMAP_MACHINE};
use forge_spec::repos::objective_status_to_str;

use crate::errors::ForgeMcpError;

/// Objective 边的 MCP 策略门：人专边拒绝（`ERR_SPEC_HUMAN_ONLY_EDGE`）、
/// 须附理由边缺理由拒绝（`ERR_SPEC_REJECT_NOTE_REQUIRED`）；其余放行核心服务。
///
/// # Errors
/// 人专边与缺理由边结构化拒绝。
pub(crate) fn gate_objective_transition(
    machine: &StateMachine<ObjectiveStatus>,
    from: ObjectiveStatus,
    to: ObjectiveStatus,
    note: Option<&str>,
    entity: &str,
    slug: &str,
) -> Result<(), ForgeMcpError> {
    let from_str = objective_status_to_str(from);
    let to_str = objective_status_to_str(to);
    if let Some(meta) = machine.edge_meta(from, to)
        && meta.human_only
    {
        return Err(ForgeMcpError::human_only_edge(
            entity,
            slug,
            from_str,
            to_str,
            meta.note_required,
        ));
    }
    if machine
        .edge_meta(from, to)
        .is_some_and(|meta| meta.note_required)
        && note.is_none_or(|n| n.trim().is_empty())
    {
        return Err(ForgeMcpError::reject_note_required(from_str, to_str));
    }
    Ok(())
}

/// 路线图流转入口的策略门（边表 = [`ROADMAP_MACHINE`]）。
///
/// # Errors
/// 同 [`gate_objective_transition`]。
pub(crate) fn gate_roadmap_transition(
    from: ObjectiveStatus,
    to: ObjectiveStatus,
    note: Option<&str>,
    slug: &str,
) -> Result<(), ForgeMcpError> {
    gate_objective_transition(&ROADMAP_MACHINE, from, to, note, "roadmap", slug)
}

/// 里程碑流转入口的策略门（边表 = [`MILESTONE_MACHINE`]）。
///
/// # Errors
/// 同 [`gate_objective_transition`]。
pub(crate) fn gate_milestone_transition(
    from: ObjectiveStatus,
    to: ObjectiveStatus,
    note: Option<&str>,
    slug: &str,
) -> Result<(), ForgeMcpError> {
    gate_objective_transition(&MILESTONE_MACHINE, from, to, note, "milestone", slug)
}

/// roadmap 缺席的结构化错误（`ERR_SPEC_ROADMAP_UNKNOWN`）。
pub(crate) fn unknown_roadmap(slug: &str) -> ForgeMcpError {
    ForgeMcpError::spec_with(
        "ERR_SPEC_ROADMAP_UNKNOWN",
        format!("roadmap 缺席：{slug}"),
        serde_json::json!({ "entity": "roadmap", "slug": slug }),
    )
}

/// Objective（roadmap/milestone）回执共用拼装。
pub(crate) mod receipts {
    use forge_spec::machines::ObjectiveStatus;
    use forge_spec::repos::objective_status_to_str;

    /// 阶段中文名。
    pub(crate) fn objective_label(status: ObjectiveStatus) -> &'static str {
        status.label()
    }

    /// 库内拼写 → 阶段中文名（流转前状态回执用）。
    pub(crate) fn objective_label_by_str(status: &str) -> &'static str {
        ObjectiveStatus::ALL
            .into_iter()
            .find(|s| objective_status_to_str(*s) == status)
            .map_or("未知状态", ObjectiveStatus::label)
    }
}
