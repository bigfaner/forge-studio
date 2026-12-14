use forge_dispatch::schedule::{ScheduleLog, ScheduleState, ScheduleUpdate, chain_head_of};
use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;

use crate::errors::ForgeMcpError;
use crate::render;
use crate::server::{ForgeServer, ServerCtx};
use crate::tools::spec_tools::{ctx_route, dyn_tool_route};
use crate::tools::task_db_call;

pub const SCHEDULE_TOOL_NAMES: [&str; 3] = ["create_schedule", "update_schedule", "stop_schedule"];

pub(crate) fn schedule_tool_routes() -> Result<Vec<ToolRoute<ForgeServer>>, ForgeMcpError> {
    Ok(vec![
        route_create_schedule()?,
        route_update_schedule()?,
        route_stop_schedule()?,
    ])
}

fn route_create_schedule() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<CreateScheduleArgs>(
        "create_schedule",
        "Create the project orchestration chain in the given order (order = execution order; each item is a container slug). At most one open chain per project: an existing open chain is replaced by the new one. The list must contain at least one slug. Does not require session parameters.",
        ctx_route!(handle_create_schedule),
    )
}

fn route_update_schedule() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<UpdateScheduleArgs>(
        "update_schedule",
        "Append slugs to the tail of the open chain and/or remove slugs from it (at least one of append/remove must be non-empty); completed-node marks converge into the new list automatically. Rejected when there is no open chain. Does not require session parameters.",
        ctx_route!(handle_update_schedule),
    )
}

fn route_stop_schedule() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<StopScheduleArgs>(
        "stop_schedule",
        "Close the open orchestration chain and record the reason (required, non-empty); after closing, the orchestration gate always passes. Rejected when there is no open chain. Does not require session parameters.",
        ctx_route!(handle_stop_schedule),
    )
}

fn chain_lines(state: &ScheduleState) -> Vec<String> {
    let head = match chain_head_of(state) {
        Some(head) => format!("- 当前链头：{head}"),
        None => "- 当前链头：无（全部节点已收口）".to_owned(),
    };
    let done = if state.done.is_empty() {
        "- 已完成节点：无".to_owned()
    } else {
        format!("- 已完成节点：{}", state.done.join("、"))
    };
    vec![
        format!("- 执行顺序：{}", state.slugs.join(" → ")),
        done,
        head,
    ]
}

fn chain_next_step(state: &ScheduleState) -> String {
    match chain_head_of(state) {
        Some(head) => format!("调用 claim_task(slug=\"{head}\") 推进当前链头容器"),
        None => "链内容器已全部收口；可调用 stop_schedule 关闭编排链，或 create_schedule 重建"
            .to_owned(),
    }
}

async fn handle_create_schedule(
    ctx: &ServerCtx,
    args: CreateScheduleArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let project_key = address.project_key;
    let slugs = args.slugs.clone();
    let clock = std::sync::Arc::clone(&ctx.clock);
    let state = task_db_call!(ctx, |conn| {
        ScheduleLog::new(&conn, clock.as_ref())
            .create_chain(&project_key, &slugs)
            .map_err(|err| ForgeMcpError::from_dispatch(&err))
    })?;
    Ok(render::task_write_receipt(
        format!("✓ 编排链已创建（共 {} 个容器）", state.slugs.len()),
        chain_lines(&state),
        &[chain_next_step(&state)],
    ))
}

async fn handle_update_schedule(
    ctx: &ServerCtx,
    args: UpdateScheduleArgs,
) -> Result<String, ForgeMcpError> {
    let append = args.append.unwrap_or_default();
    let remove = args.remove.unwrap_or_default();
    if append.is_empty() && remove.is_empty() {
        return Err(ForgeMcpError::args_invalid(
            "append 与 remove 至少一非空".to_owned(),
        ));
    }
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let project_key = address.project_key;
    let clock = std::sync::Arc::clone(&ctx.clock);
    let state = task_db_call!(ctx, |conn| {
        ScheduleLog::new(&conn, clock.as_ref())
            .update_chain(&project_key, &ScheduleUpdate { append, remove })
            .map_err(|err| ForgeMcpError::from_dispatch(&err))
    })?;
    Ok(render::task_write_receipt(
        format!("✓ 编排链已更新（共 {} 个容器）", state.slugs.len()),
        chain_lines(&state),
        &[chain_next_step(&state)],
    ))
}

async fn handle_stop_schedule(
    ctx: &ServerCtx,
    args: StopScheduleArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let project_key = address.project_key;
    let reason = args.reason.trim().to_owned();
    let reason_for_call = reason.clone();
    let clock = std::sync::Arc::clone(&ctx.clock);
    task_db_call!(ctx, |conn| {
        ScheduleLog::new(&conn, clock.as_ref())
            .stop_chain(&project_key, &reason_for_call, false)
            .map_err(|err| ForgeMcpError::from_dispatch(&err))
    })?;
    Ok(render::task_write_receipt(
        "✓ 编排链已停止".to_owned(),
        vec![
            "- 编排链状态：已关闭".to_owned(),
            format!("- 停链原因：{reason}"),
        ],
        &["下一步：编排门已解除，各容器可独立调用 claim_task".to_owned()],
    ))
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CreateScheduleArgs {
    #[schemars(
        description = "Ordered container slugs: the order is the execution order; at least one item."
    )]
    pub slugs: Vec<String>,
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct UpdateScheduleArgs {
    #[schemars(description = "Slugs appended to the tail of the chain.")]
    #[serde(default)]
    pub append: Option<Vec<String>>,
    #[schemars(description = "Slugs removed from the chain.")]
    #[serde(default)]
    pub remove: Option<Vec<String>>,
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct StopScheduleArgs {
    #[schemars(description = "Required non-empty reason recorded on schedule.stopped.")]
    pub reason: String,
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}
