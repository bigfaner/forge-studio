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

pub(crate) fn gate_roadmap_transition(
    from: ObjectiveStatus,
    to: ObjectiveStatus,
    note: Option<&str>,
    slug: &str,
) -> Result<(), ForgeMcpError> {
    gate_objective_transition(&ROADMAP_MACHINE, from, to, note, "roadmap", slug)
}

pub(crate) fn gate_milestone_transition(
    from: ObjectiveStatus,
    to: ObjectiveStatus,
    note: Option<&str>,
    slug: &str,
) -> Result<(), ForgeMcpError> {
    gate_objective_transition(&MILESTONE_MACHINE, from, to, note, "milestone", slug)
}

pub(crate) fn unknown_roadmap(slug: &str) -> ForgeMcpError {
    ForgeMcpError::spec_with(
        "ERR_SPEC_ROADMAP_UNKNOWN",
        format!("roadmap 缺席：{slug}"),
        serde_json::json!({ "entity": "roadmap", "slug": slug }),
    )
}

pub(crate) mod receipts {
    use forge_spec::machines::ObjectiveStatus;
    use forge_spec::repos::objective_status_to_str;

    pub(crate) fn objective_label(status: ObjectiveStatus) -> &'static str {
        status.label()
    }

    pub(crate) fn objective_label_by_str(status: &str) -> &'static str {
        ObjectiveStatus::ALL
            .into_iter()
            .find(|s| objective_status_to_str(*s) == status)
            .map_or("未知状态", ObjectiveStatus::label)
    }
}
