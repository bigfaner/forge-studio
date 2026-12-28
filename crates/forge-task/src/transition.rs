//! 任务状态转移写入点：三张边表分面校验（校验面由调用者类别决定，不由入参声明）。
//! 边表面与动作表见 `machines.rs`；转移 UPDATE 与审计行同事务，全成全败。

use chrono::SecondsFormat;
use forge_infra::ports::Clock;
use rusqlite::{Connection, TransactionBehavior};

use crate::audit::{AuditActor, AuditAppend, TaskRecordRepo};
use crate::errors::TaskError;
use crate::fixchain::RestoredTaskRef;
use crate::machines::{TaskAction, TaskStatus, machines, parse_status};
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionOutcome {
    pub from_status: TaskStatus,
    pub restored: Vec<RestoredTaskRef>,
}

/// 程序面写入点（claim / submit 等域内动词）：引擎校验边后查动作表，双键齐备才落库。
pub fn transition_programmatic(
    conn: &Connection,
    clock: &dyn Clock,
    input: &TransitionInput<'_>,
    action: TaskAction,
) -> Result<TransitionOutcome, TaskError> {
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
) -> Result<TransitionOutcome, TaskError> {
    write_transition(conn, clock, input, Face::Tool, None, AuditActor::PluginTool)
}

/// 人工面写入点：界面与人工纠偏，八态减自身。
pub fn transition_human(
    conn: &Connection,
    clock: &dyn Clock,
    input: &TransitionInput<'_>,
    actor: AuditActor,
) -> Result<TransitionOutcome, TaskError> {
    write_transition(conn, clock, input, Face::Human, None, actor)
}

fn write_transition(
    conn: &Connection,
    clock: &dyn Clock,
    input: &TransitionInput<'_>,
    face: Face,
    action: Option<TaskAction>,
    actor: AuditActor,
) -> Result<TransitionOutcome, TaskError> {
    if input.reason.trim().is_empty() {
        return Err(TaskError::ReasonRequired);
    }

    let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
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
    let restored = if matches!(input.to_status, TaskStatus::Completed | TaskStatus::Skipped) {
        crate::fixchain::run_restore_hook(&tx, clock, input.task_id)?
    } else {
        Vec::new()
    };
    tx.commit()?;
    Ok(TransitionOutcome {
        from_status: from,
        restored,
    })
}

#[derive(Debug, Clone, Copy)]
pub struct RequeueInput<'a> {
    pub project_key: &'a str,
    pub task_id: &'a str,
    pub brief: &'a str,
    pub reason: &'a str,
}

/// 调度域交来的占用谓词：返回该任务是否仍有在飞的 worker 占用；
/// 没有在飞占用登记即返回否，视为无在飞 worker。
pub type OccupancyPredicate<'a> = dyn Fn(&Connection) -> Result<bool, TaskError> + 'a;

/// `revise_and_requeue`：把进行中或已中断的任务修订简报后排回待领取。
/// 单事务：状态门（仅 in_progress / interrupted）→ 动作双键校验 → 占用谓词事务内复验
/// → 直转 pending + 覆写 brief → transition 审计行，全成全败。
pub fn revise_and_requeue(
    conn: &Connection,
    clock: &dyn Clock,
    requeue: &RequeueInput<'_>,
    occupancy: &OccupancyPredicate<'_>,
) -> Result<TransitionOutcome, TaskError> {
    if requeue.reason.trim().is_empty() {
        return Err(TaskError::ReasonRequired);
    }

    let tx = rusqlite::Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    let task = TaskRepo::new(&tx);
    let from = task
        .status_of(requeue.project_key, requeue.task_id)?
        .ok_or_else(|| TaskError::TaskNotFound {
            project_key: requeue.project_key.to_owned(),
            task_id: requeue.task_id.to_owned(),
        })?;
    let from = parse_status(&from)?;

    if !matches!(from, TaskStatus::InProgress | TaskStatus::Interrupted) {
        return Err(TaskError::TaskLocked {
            task_id: requeue.task_id.to_owned(),
            status: from.as_str().to_owned(),
        });
    }

    machines()
        .program()
        .assert_transition(from, TaskStatus::Pending)
        .map_err(|_| TaskError::InvalidTransition {
            from: from.as_str().to_owned(),
            to: TaskStatus::Pending.as_str().to_owned(),
            face: Face::Program.label(),
        })?;
    if !machines().is_action_allowed(from, TaskStatus::Pending, TaskAction::ReviseAndRequeue) {
        return Err(TaskError::ActionNotAllowed {
            action: TaskAction::ReviseAndRequeue.as_str().to_owned(),
            from: from.as_str().to_owned(),
            to: TaskStatus::Pending.as_str().to_owned(),
        });
    }

    if occupancy(&tx)? {
        return Err(TaskError::TaskInFlight(requeue.task_id.to_owned()));
    }

    let now = clock.now().to_rfc3339_opts(SecondsFormat::Millis, true);
    task.set_status_and_brief(
        requeue.project_key,
        requeue.task_id,
        TaskStatus::Pending.as_str(),
        requeue.brief,
        &now,
    )?;
    TaskRecordRepo::new(&tx, clock).append(&AuditAppend {
        task_id: requeue.task_id,
        verb: "transition",
        from_status: Some(from.as_str()),
        to_status: Some(TaskStatus::Pending.as_str()),
        note: Some(requeue.reason),
        payload_json: None,
        dispatch_digest: None,
        loop_sourced: false,
        actor: AuditActor::PluginTool,
        session_id: None,
    })?;
    tx.commit()?;
    Ok(TransitionOutcome {
        from_status: from,
        restored: Vec::new(),
    })
}
