//! 修复链：链深上限守卫与受阻结算的自动建卡同事务挂点；复用建卡径去重与自动阻塞，源已受阻则自环不登记。

use forge_infra::ports::Clock;
use rusqlite::Connection;

use crate::add::{AddTaskInput, AddTaskResult, FIX_CHAIN_DEPTH_LIMIT, add_task_in_tx};
use crate::errors::TaskError;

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
