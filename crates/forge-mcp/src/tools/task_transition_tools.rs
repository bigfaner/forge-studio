use forge_task::machines::TaskStatus;
use forge_task::repos::TaskRepo;
use forge_task::transition::{RequeueInput, TransitionInput};
use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

use crate::errors::ForgeMcpError;
use crate::render;
use crate::server::{ForgeServer, ServerCtx};
use crate::tools::spec_tools::{ctx_route, dyn_tool_route, non_empty};
use crate::tools::task_db_call;

pub(crate) fn task_transition_tool_routes() -> Result<Vec<ToolRoute<ForgeServer>>, ForgeMcpError> {
    Ok(vec![route_transition_task()?, route_requeue_task()?])
}

fn route_transition_task() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<TransitionTaskArgs>(
        "transition_task",
        "Manual correction transition for one task; a non-empty reason is required and lands in the audit timeline. Tool-face edges only (human-only edges and anything off this list are rejected with ERR_INVALID_TRANSITION): pending → suspended / blocked / skipped / rejected; in_progress → suspended / interrupted; blocked → pending / skipped / rejected; interrupted → pending / suspended / skipped / rejected; suspended → pending / skipped / rejected; skipped → pending / rejected; rejected → pending. completed and in_progress are not legal targets — completion goes through submit_task and in_progress only comes from claiming. There is no parameter that declares a validation face; MCP calls are always validated on the tool face.",
        ctx_route!(handle_transition_task),
    )
}

fn route_requeue_task() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<RequeueTaskArgs>(
        "requeue_task",
        "Revise the brief of an in_progress or interrupted task and put it back to pending in the same transaction; in-flight occupancy is re-checked inside the transaction and rejected (ERR_TASK_LOCKED) when the card is occupied or in another status. Use for workers that ended without settling after the stop was released; do not call it on normally in-flight tasks.",
        ctx_route!(handle_requeue_task),
    )
}

fn resolve_task_id(
    conn: &TaskRepo<'_>,
    project_key: &str,
    slug: &str,
    local_id: &str,
) -> Result<String, ForgeMcpError> {
    conn.container_task_id(project_key, slug, local_id)
        .map_err(|err| ForgeMcpError::from_task(&err))?
        .ok_or_else(|| {
            ForgeMcpError::spec_with(
                "ERR_TASK_NOT_FOUND",
                format!("任务不存在：{slug}/{local_id}"),
                json!({ "code": "ERR_TASK_NOT_FOUND" }),
            )
        })
}

fn transition_target_of(target: TransitionTargetArg) -> TaskStatus {
    match target {
        TransitionTargetArg::Pending => TaskStatus::Pending,
        TransitionTargetArg::Suspended => TaskStatus::Suspended,
        TransitionTargetArg::Blocked => TaskStatus::Blocked,
        TransitionTargetArg::Skipped => TaskStatus::Skipped,
        TransitionTargetArg::Rejected => TaskStatus::Rejected,
        TransitionTargetArg::Interrupted => TaskStatus::Interrupted,
    }
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TransitionTargetArg {
    Pending,
    Suspended,
    Blocked,
    Skipped,
    Rejected,
    Interrupted,
}

async fn handle_transition_task(
    ctx: &ServerCtx,
    args: TransitionTaskArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let to_status = transition_target_of(args.to_status);
    let reason = non_empty(Some(args.reason.clone())).ok_or_else(|| {
        ForgeMcpError::spec_with(
            "ERR_REASON_REQUIRED",
            "流转必须附理由（reason 非空，落审计时间线）",
            json!({ "slug": args.slug, "localId": args.local_id }),
        )
    })?;
    let clock = Arc::clone(&ctx.clock);
    let project_key = address.project_key;
    let slug = args.slug.clone();
    let local_id = args.local_id.clone();
    let (from_status, resolved_escalations, escalation_diag) = task_db_call!(ctx, |conn| {
        let repo = TaskRepo::new(&conn);
        let task_id = resolve_task_id(&repo, &project_key, &slug, &local_id)?;
        let outcome = forge_task::transition::transition_via_tool(
            &conn,
            clock.as_ref(),
            &TransitionInput {
                project_key: &project_key,
                task_id: &task_id,
                to_status,
                reason: &reason,
            },
        )
        .map_err(|err| ForgeMcpError::from_task(&err))?;
        let (mut resolved, mut diag) = (Vec::new(), None);
        if outcome.from_status == TaskStatus::Blocked && to_status != TaskStatus::Blocked {
            match forge_dispatch::escalations::resolve_open_kinds(
                &conn,
                clock.as_ref(),
                &project_key,
                &slug,
                &task_id,
                &forge_dispatch::escalations::BLOCKED_KINDS,
                &reason,
            ) {
                Ok(kinds) => resolved = kinds,
                Err(error) => diag = Some(format!("[escalation.resolved] 解除失败：{error}")),
            }
        }
        Ok((outcome.from_status, resolved, diag))
    })?;
    let mut lines = vec![format!(
        "json: {}",
        json!({ "slug": args.slug, "localId": args.local_id, "from": from_status.as_str(), "to": to_status.as_str() })
    )];
    if !resolved_escalations.is_empty() {
        lines.push(format!(
            "- resolvedEscalations: {}",
            resolved_escalations.join(", ")
        ));
    }
    if let Some(diag) = escalation_diag {
        lines.push(format!("- diagnostics: {diag}"));
    }
    if to_status == TaskStatus::Interrupted {
        lines.push("- 附注：已中断不自动恢复；重跑用 requeue_task 修订简报后排回待领取".to_owned());
    }
    if to_status == TaskStatus::Suspended {
        lines.push("- 附注：挂起由调度续跑恢复待领取".to_owned());
    }
    Ok(render::task_write_receipt(
        format!(
            "✓ 任务已流转：{}/{}（{} → {}）",
            args.slug,
            args.local_id,
            from_status.as_str(),
            to_status.as_str()
        ),
        lines,
        &["需要继续推进时按工具面合法边流转；完成结算用 submit_task".to_owned()],
    ))
}

/// Studio 无在飞占用登记：占用谓词恒为否（事务内复验按此放行）。
#[expect(
    clippy::unnecessary_wraps,
    reason = "内核 OccupancyPredicate 的返回形是 Result，恒否谓词只能按同形给 Ok"
)]
fn no_in_flight_occupancy<C, E>(_conn: &C) -> Result<bool, E> {
    Ok(false)
}

async fn handle_requeue_task(
    ctx: &ServerCtx,
    args: RequeueTaskArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let clock = Arc::clone(&ctx.clock);
    let project_key = address.project_key;
    let slug = args.slug.clone();
    let local_id = args.local_id.clone();
    let brief = args.brief.clone();
    let reason = non_empty(Some(args.reason.clone())).ok_or_else(|| {
        ForgeMcpError::spec_with(
            "ERR_REASON_REQUIRED",
            "重排必须附理由（reason 非空，落审计时间线）",
            json!({ "slug": args.slug, "localId": args.local_id }),
        )
    })?;
    let (from_status, task_id) = task_db_call!(ctx, |conn| {
        let repo = TaskRepo::new(&conn);
        let task_id = resolve_task_id(&repo, &project_key, &slug, &local_id)?;
        let outcome = forge_task::transition::revise_and_requeue(
            &conn,
            clock.as_ref(),
            &RequeueInput {
                project_key: &project_key,
                task_id: &task_id,
                brief: &brief,
                reason: &reason,
            },
            &no_in_flight_occupancy,
        )
        .map_err(|err| ForgeMcpError::from_task(&err))?;
        Ok((outcome.from_status, task_id))
    })?;
    let lines = vec![format!(
        "json: {}",
        json!({ "taskId": task_id, "from": from_status.as_str(), "to": "pending", "briefReplaced": true })
    )];
    Ok(render::task_write_receipt(
        format!(
            "✓ 任务已重排：{}/{}（{} → pending，简报已替换）",
            args.slug,
            args.local_id,
            from_status.as_str()
        ),
        lines,
        &["下一轮领取会读到新简报".to_owned()],
    ))
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct TransitionTaskArgs {
    #[schemars(description = "Container slug.")]
    pub slug: String,
    #[schemars(description = "Local task key within the container.")]
    pub local_id: String,
    #[schemars(
        description = "Target status: pending | suspended | blocked | skipped | rejected | interrupted. completed and in_progress are not legal targets (completion goes through submit_task; in_progress only comes from claiming)."
    )]
    pub to_status: TransitionTargetArg,
    #[schemars(
        with = "String",
        description = "Non-empty reason, stored in the audit timeline."
    )]
    pub reason: String,
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RequeueTaskArgs {
    #[schemars(description = "Container slug.")]
    pub slug: String,
    #[schemars(description = "Local task key within the container.")]
    pub local_id: String,
    #[schemars(
        with = "String",
        description = "Replacement brief, written in the same transaction as the requeue."
    )]
    pub brief: String,
    #[schemars(
        with = "String",
        description = "Non-empty reason, stored in the audit timeline."
    )]
    pub reason: String,
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}
