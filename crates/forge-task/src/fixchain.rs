//! 修复链：链深上限守卫、受阻结算的自动建卡同事务挂点、修好即恢复钩子；
//! 复用建卡径去重与自动阻塞，源已受阻则自环不登记。

use forge_infra::ports::Clock;
use rusqlite::{Connection, OptionalExtension, params};

use crate::add::{AddTaskInput, AddTaskResult, FIX_CHAIN_DEPTH_LIMIT, add_task_in_tx};
use crate::audit::{AuditActor, AuditAppend, TaskRecordRepo};
use crate::errors::TaskError;
use crate::machines::{TaskAction, TaskStatus, machines};

pub fn assert_fix_chain_depth_allowed(depth: u64) -> Result<(), TaskError> {
    if depth > FIX_CHAIN_DEPTH_LIMIT {
        return Err(TaskError::ChainDepthExceeded {
            depth,
            limit: FIX_CHAIN_DEPTH_LIMIT,
        });
    }
    Ok(())
}

#[derive(Debug)]
pub struct BlockedFixCardInput<'a> {
    pub project_key: &'a str,
    pub slug: &'a str,
    pub source_local_id: &'a str,
    pub blocked_reason: &'a str,
}

/// 在调用方事务内承接建卡、挂 fix-chain 等待边与阻塞源任务；受阻理由落为修复卡简报。
pub fn create_blocked_fix_card(
    conn: &Connection,
    clock: &dyn Clock,
    input: &BlockedFixCardInput<'_>,
) -> Result<AddTaskResult, TaskError> {
    add_task_in_tx(
        conn,
        clock,
        &AddTaskInput {
            project_key: input.project_key,
            slug: input.slug,
            title: &format!("修复 {}", input.source_local_id),
            brief: Some(input.blocked_reason),
            acceptance_criteria_json: None,
            priority: None,
            tiers_json: None,
            scope_json: None,
            context_json: None,
            depends_on: &[],
            source_task: Some(input.source_local_id),
            block_source: true,
        },
    )
}

const SATISFYING_TASK_STATUSES: [TaskStatus; 2] = [TaskStatus::Completed, TaskStatus::Skipped];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredTaskRef {
    pub slug: String,
    pub local_id: String,
}

/// 单 waiter 恢复判定（恢复钩子与后续补跑恢复判定共用的单一实现）：blocked 且前置全 ∈
/// 满足集才 blocked→pending + auto-restore 审计行（actor=core）；否则不动，边不删。
/// 调用方保证事务内执行、满足集终态已落库。
pub fn restore_blocked_waiter(
    conn: &Connection,
    clock: &dyn Clock,
    waiter_id: &str,
) -> Result<Option<RestoredTaskRef>, TaskError> {
    let row: Option<(String, String, String)> = conn
        .query_row(
            "SELECT task_status, slug, local_id FROM task_tasks WHERE id = ?1",
            params![waiter_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((status, slug, local_id)) = row else {
        return Ok(None);
    };
    let from = parse_status(&status)?;
    if from != TaskStatus::Blocked {
        return Ok(None);
    }
    if !machines()
        .program()
        .can_transition(from, TaskStatus::Pending)
        || !machines().is_action_allowed(from, TaskStatus::Pending, TaskAction::AutoRestore)
    {
        return Err(TaskError::ActionNotAllowed {
            action: TaskAction::AutoRestore.as_str().to_owned(),
            from: from.as_str().to_owned(),
            to: TaskStatus::Pending.as_str().to_owned(),
        });
    }

    let mut statement = conn.prepare(
        "SELECT prerequisite_id FROM task_edges WHERE task_id = ?1 ORDER BY prerequisite_id",
    )?;
    let prereq_ids = statement
        .query_map(params![waiter_id], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let prereq_satisfied = |prereq_id: &str| -> Result<bool, TaskError> {
        let status: Option<String> = conn
            .query_row(
                "SELECT task_status FROM task_tasks WHERE id = ?1",
                params![prereq_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(status.is_some_and(|status| {
            parse_status(&status).is_ok_and(|parsed| SATISFYING_TASK_STATUSES.contains(&parsed))
        }))
    };
    for prereq_id in &prereq_ids {
        if !prereq_satisfied(prereq_id)? {
            return Ok(None);
        }
    }

    let now = clock
        .now()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute(
        "UPDATE task_tasks SET task_status = 'pending', updated_at = ?1 WHERE id = ?2",
        params![now, waiter_id],
    )?;
    TaskRecordRepo::new(conn, clock).append(&AuditAppend {
        task_id: waiter_id,
        verb: "auto-restore",
        from_status: Some(TaskStatus::Blocked.as_str()),
        to_status: Some(TaskStatus::Pending.as_str()),
        note: None,
        payload_json: None,
        dispatch_digest: None,
        loop_sourced: false,
        actor: AuditActor::Core,
        session_id: None,
    })?;
    Ok(Some(RestoredTaskRef { slug, local_id }))
}

/// 恢复钩子（修好即恢复）：反查后继（等待边），逐个走 [`restore_blocked_waiter`] 判定。
pub fn run_restore_hook(
    conn: &Connection,
    clock: &dyn Clock,
    satisfied_task_id: &str,
) -> Result<Vec<RestoredTaskRef>, TaskError> {
    let mut statement =
        conn.prepare("SELECT task_id FROM task_edges WHERE prerequisite_id = ?1 ORDER BY task_id")?;
    let waiter_ids = statement
        .query_map(params![satisfied_task_id], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut restored = Vec::new();
    for waiter_id in waiter_ids {
        if let Some(waiter) = restore_blocked_waiter(conn, clock, &waiter_id)? {
            restored.push(waiter);
        }
    }
    Ok(restored)
}

fn parse_status(value: &str) -> Result<TaskStatus, TaskError> {
    TaskStatus::all()
        .into_iter()
        .find(|status| status.as_str() == value)
        .ok_or_else(|| TaskError::InvalidStoredStatus(value.to_owned()))
}
