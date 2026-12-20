pub mod bug_tools;
pub mod checkpoint_tools;
pub mod claim_tools;
pub mod context;
pub mod dir_tools;
pub mod milestone_tools;
pub mod restore;
pub mod roadmap_tools;
pub mod schedule_tools;
pub mod spec_tools;
pub mod task_cards_tools;
pub mod task_query_tools;
pub mod task_settle_tools;
pub mod task_transition_tools;
pub mod triage_tools;

pub const TASK_TOOL_NAMES: [&str; 11] = [
    "add_tasks",
    "update_task",
    "list_tasks",
    "query_task",
    "task_stats",
    "submit_task",
    "review_task_ac",
    "transition_task",
    "requeue_task",
    "record_impl_checkpoint",
    "query_impl_checkpoints",
];

/// 任务工具统一的开库骨架：与规格服务共用装配时一次开成的同一把连接
/// （spec 与 task-loop 两域迁移链在装配时按序应用一次）；`spawn_blocking` 内
/// 取锁，锁不跨 `.await` 持有。闭包体返回 `Result<T, ForgeMcpError>`。
/// 连接类型不在此命名——rusqlite 归属集不含本 crate（lints external_exclusive）。
macro_rules! task_db_call {
    ($ctx:expr, |$conn:ident| $body:expr) => {{
        let shared = std::sync::Arc::clone(&$ctx.task_conn);
        match tokio::task::spawn_blocking(move || {
            let $conn = shared.lock().map_err(|_| {
                crate::errors::ForgeMcpError::poisoned_lock(
                    "连接锁中毒：内部连接在 panic 后不可信，本次调用不执行",
                )
            })?;
            $body
        })
        .await
        {
            Ok(inner) => inner,
            Err(err) => Err(crate::errors::ForgeMcpError::blocking(err.to_string())),
        }
    }};
}
pub(crate) use task_db_call;

use forge_infra::status_machine::StateMachine;
use forge_spec::machines::{MILESTONE_MACHINE, ObjectiveStatus, ROADMAP_MACHINE};
use forge_spec::repos::objective_status_to_str;

use std::sync::LazyLock;

use crate::errors::ForgeMcpError;
use crate::tools::bug_tools::BUG_TOOL_NAMES;
use crate::tools::claim_tools::CLAIM_TOOL_NAMES;
use crate::tools::dir_tools::DIR_TOOL_NAMES;
use crate::tools::milestone_tools::MILESTONE_TOOL_NAMES;
use crate::tools::restore::RESTORE_TOOL_NAME;
use crate::tools::roadmap_tools::ROADMAP_TOOL_NAMES;
use crate::tools::schedule_tools::SCHEDULE_TOOL_NAMES;
use crate::tools::spec_tools::SPEC_TOOL_NAMES;
use crate::tools::triage_tools::TRIAGE_TOOL_NAMES;

pub static TOOL_NAMES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    [
        &SPEC_TOOL_NAMES[..],
        &ROADMAP_TOOL_NAMES[..],
        &MILESTONE_TOOL_NAMES[..],
        &DIR_TOOL_NAMES[..],
        &TASK_TOOL_NAMES[..],
        &SCHEDULE_TOOL_NAMES[..],
        &CLAIM_TOOL_NAMES[..],
        &TRIAGE_TOOL_NAMES[..],
        &BUG_TOOL_NAMES[..],
        &[RESTORE_TOOL_NAME],
    ]
    .concat()
});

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
