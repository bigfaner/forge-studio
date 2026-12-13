//! 任务状态转移写入点：三张边表分面校验（校验面由调用者类别决定，不由入参声明）。
//! 边表面与动作表见 `machines.rs`；转移 UPDATE 与审计行同事务，全成全败。

use chrono::SecondsFormat;
use forge_infra::ports::Clock;
use rusqlite::Connection;

use crate::audit::{AuditActor, AuditAppend, TaskRecordRepo};
use crate::errors::TaskError;
use crate::machines::{TaskAction, TaskStatus, machines};
use crate::repos::TaskRepo;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Face {
    Program,
    Tool,
    Human,
}

impl Face {
    const fn label(self) -> &'static str {
        match self {
            Self::Program => "program",
            Self::Tool => "tool",
            Self::Human => "human",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TransitionInput<'a> {
    pub project_key: &'a str,
    pub task_id: &'a str,
    pub to_status: TaskStatus,
    pub reason: &'a str,
}

/// 程序面写入点（claim / submit 等域内动词）：引擎校验边后查动作表，双键齐备才落库。
pub fn transition_programmatic(
    conn: &Connection,
    clock: &dyn Clock,
    input: &TransitionInput<'_>,
    action: TaskAction,
) -> Result<(), TaskError> {
    write_transition(
        conn,
        clock,
        input,
        Face::Program,
        Some(action),
        AuditActor::Core,
    )
}

/// 工具面写入点：`transition_task` 的内核落点；人专边天然被拒。
pub fn transition_via_tool(
    conn: &Connection,
    clock: &dyn Clock,
    input: &TransitionInput<'_>,
) -> Result<(), TaskError> {
    write_transition(conn, clock, input, Face::Tool, None, AuditActor::PluginTool)
}

/// 人工面写入点：界面与人工纠偏，八态减自身。
pub fn transition_human(
    conn: &Connection,
    clock: &dyn Clock,
    input: &TransitionInput<'_>,
    actor: AuditActor,
) -> Result<(), TaskError> {
    write_transition(conn, clock, input, Face::Human, None, actor)
}

fn write_transition(
    conn: &Connection,
    clock: &dyn Clock,
    input: &TransitionInput<'_>,
    face: Face,
    action: Option<TaskAction>,
    actor: AuditActor,
) -> Result<(), TaskError> {
    if input.reason.trim().is_empty() {
        return Err(TaskError::ReasonRequired);
    }

    let tx = conn.unchecked_transaction()?;
    let task = TaskRepo::new(&tx);
    let from = task
        .status_of(input.project_key, input.task_id)?
        .ok_or_else(|| TaskError::TaskNotFound {
            project_key: input.project_key.to_owned(),
            task_id: input.task_id.to_owned(),
        })?;
    let from = parse_status(&from)?;

    let machine = match face {
        Face::Program => machines().program(),
        Face::Tool => machines().tool(),
        Face::Human => machines().human(),
    };
    machine
        .assert_transition(from, input.to_status)
        .map_err(|_| TaskError::InvalidTransition {
            from: from.as_str().to_owned(),
            to: input.to_status.as_str().to_owned(),
            face: face.label(),
        })?;

    if let Some(action) = action
        && !machines().is_action_allowed(from, input.to_status, action)
    {
        return Err(TaskError::ActionNotAllowed {
            action: action.as_str().to_owned(),
            from: from.as_str().to_owned(),
            to: input.to_status.as_str().to_owned(),
        });
    }

    let now = clock.now().to_rfc3339_opts(SecondsFormat::Millis, true);
    task.set_status(
        input.project_key,
        input.task_id,
        input.to_status.as_str(),
        &now,
    )?;
    TaskRecordRepo::new(&tx, clock).append(&AuditAppend {
        task_id: input.task_id,
        verb: "transition",
        from_status: Some(from.as_str()),
        to_status: Some(input.to_status.as_str()),
        note: Some(input.reason),
        payload_json: None,
        dispatch_digest: None,
        loop_sourced: false,
        actor,
        session_id: None,
    })?;
    tx.commit()?;
    Ok(())
}

fn parse_status(value: &str) -> Result<TaskStatus, TaskError> {
    TaskStatus::all()
        .into_iter()
        .find(|status| status.as_str() == value)
        .ok_or_else(|| TaskError::InvalidStoredStatus(value.to_owned()))
}
