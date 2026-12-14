use std::sync::Arc;

use forge_task::list::{ListSort, ListTasksInput, TaskStatsInput};
use forge_task::machines::TaskStatus;
use forge_task::query::{QueryInclude, QueryTaskInput};
use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use crate::errors::ForgeMcpError;
use crate::render;
use crate::server::{ForgeServer, ServerCtx};
use crate::tools::spec_tools::{ctx_route, dyn_tool_route};
use crate::tools::task_db_call;

pub(crate) fn task_query_tool_routes() -> Result<Vec<ToolRoute<ForgeServer>>, ForgeMcpError> {
    Ok(vec![
        route_list_tasks()?,
        route_query_task()?,
        route_task_stats()?,
    ])
}

fn route_list_tasks() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<ListTasksArgs>(
        "list_tasks",
        "List task cards (lightweight: natural key, status, priority, title, prerequisite count, session count — no brief or criteria). Optional container scope via slug, free-text search (server-side substring match over summary fields), and status chips filter (empty or omitted = all). Active tasks come first.",
        ctx_route!(handle_list_tasks),
    )
}

fn route_query_task() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<QueryTaskArgs>(
        "query_task",
        "Query one task card by container slug + local id: full snapshot (including tiers), prerequisites, waiting-on-me successors, execution record timeline (rendered tail capped at 50 rows; complete in the domain), session links, and context for aligning submit_task ac_results with the definition side.",
        ctx_route!(handle_query_task),
    )
}

fn route_task_stats() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<TaskStatsArgs>(
        "task_stats",
        "Read task-pool statistics: total count, distribution across the eight task statuses (zeroes included), and unmetPending (pending tasks whose prerequisites are not yet terminal). Container-scoped calls additionally carry the derived dispatch run status (running / awaiting_human / ended / never_opened). Optionally scoped to one container via slug; omitted = whole project. Read-only.",
        ctx_route!(handle_task_stats),
    )
}

fn status_filter_of(values: &[StatusArg]) -> Vec<TaskStatus> {
    values
        .iter()
        .map(|value| match value {
            StatusArg::Pending => TaskStatus::Pending,
            StatusArg::InProgress => TaskStatus::InProgress,
            StatusArg::Completed => TaskStatus::Completed,
            StatusArg::Blocked => TaskStatus::Blocked,
            StatusArg::Suspended => TaskStatus::Suspended,
            StatusArg::Interrupted => TaskStatus::Interrupted,
            StatusArg::Skipped => TaskStatus::Skipped,
            StatusArg::Rejected => TaskStatus::Rejected,
        })
        .collect()
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatusArg {
    Pending,
    InProgress,
    Completed,
    Blocked,
    Suspended,
    Interrupted,
    Skipped,
    Rejected,
}

async fn handle_list_tasks(ctx: &ServerCtx, args: ListTasksArgs) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let status_filter = args.status.as_deref().map_or(Vec::new(), status_filter_of);
    let project_key = address.project_key;
    let slug = args.slug.clone();
    let scope_label = slug
        .as_deref()
        .map_or("整个项目".to_owned(), |slug| format!("容器 {slug}"));
    let cards = task_db_call!(ctx, |conn| {
        let input = ListTasksInput {
            project_key: &project_key,
            slug: args.slug.as_deref(),
            status_filter: &status_filter,
            search: args.search.as_deref().filter(|s| !s.trim().is_empty()),
            sort: ListSort::Active,
        };
        forge_task::list::list_tasks(&conn, &input).map_err(|err| ForgeMcpError::from_task(&err))
    })?;
    let pending = cards
        .iter()
        .filter(|card| card.task_status == TaskStatus::Pending)
        .count();
    let mut lines = Vec::with_capacity(cards.len() + 1);
    for card in &cards {
        let source = card.source_task.as_ref().map_or(String::new(), |source| {
            format!("，修复自 {}/{}", source.slug, source.local_id)
        });
        lines.push(format!(
            "- {}/{} [{}] {}（前置 {} · 会话 {}{}）",
            card.slug,
            card.local_id,
            card.task_status.as_str(),
            card.title,
            card.prerequisites.len(),
            card.session_count,
            source,
        ));
    }
    let suggestion = if pending > 0 {
        Some(format!("有 {pending} 张待领取任务，可用调度工具领取"))
    } else {
        Some("当前没有待领取任务".to_owned())
    };
    Ok(render::task_read_receipt(
        format!("✓ 任务清单：共 {} 张（{scope_label}）", cards.len()),
        lines,
        suggestion,
    ))
}

#[expect(
    clippy::too_many_lines,
    reason = "四节读面的逐节渲染是同一段回执装配，拆节会打散呈现顺序"
)]
async fn handle_query_task(ctx: &ServerCtx, args: QueryTaskArgs) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let project_key = address.project_key;
    let slug = args.slug.clone();
    let local_id = args.local_id.clone();
    let result = task_db_call!(ctx, |conn| {
        let input = QueryTaskInput {
            project_key: &project_key,
            slug: &slug,
            local_id: &local_id,
            include: QueryInclude {
                prerequisites: true,
                waiting_on_me: true,
                records: true,
                sessions: true,
            },
        };
        forge_task::query::query_task(&conn, &input).map_err(|err| ForgeMcpError::from_task(&err))
    })?;
    let task = &result.task;
    let mut lines = vec![
        format!(
            "json: {}",
            json!({
                "taskId": task.task_id,
                "slug": task.slug,
                "localId": task.local_id,
                "status": task.task_status.as_str(),
                "tiers": task.tiers,
            })
        ),
        format!("- title: {}", task.title),
        format!("- expert: {}", task.expert.as_deref().unwrap_or("(none)")),
        format!(
            "- priority: {}",
            task.priority.as_deref().unwrap_or("(none)")
        ),
        format!(
            "- tiers: {}",
            if task.tiers.is_empty() {
                "(none)".to_owned()
            } else {
                task.tiers.join("/")
            }
        ),
    ];
    if let Some(brief) = task.brief.as_deref().filter(|b| !b.is_empty()) {
        let first = brief.lines().next().unwrap_or(brief);
        lines.push(format!("- brief: {first}"));
    }
    if !task.acceptance_criteria.is_empty() {
        lines.push(format!(
            "- acceptance criteria: {}",
            task.acceptance_criteria.len()
        ));
        for criterion in &task.acceptance_criteria {
            lines.push(format!("  - {criterion}"));
        }
    }
    for (label, section) in [
        ("prerequisites", result.prerequisites.as_ref()),
        ("waitingOnMe", result.waiting_on_me.as_ref()),
    ] {
        if let Some(entries) = section {
            lines.push(format!("- {label}: {}", entries.len()));
            for entry in entries {
                lines.push(format!(
                    "  - {}/{} [{}]",
                    entry.slug, entry.local_id, entry.task_status
                ));
            }
        }
    }
    if let Some(records) = result.records.as_ref() {
        let tail = records.len().saturating_sub(50);
        lines.push(format!(
            "- records: {} 行{}",
            records.len(),
            if tail > 0 {
                "（渲染截断到最近 50 行，域内完整）".to_owned()
            } else {
                String::new()
            }
        ));
        for record in records.iter().skip(tail) {
            let from = record.from_status.as_deref().unwrap_or("-");
            let to = record.to_status.as_deref().unwrap_or("-");
            lines.push(format!(
                "  - {} {}→{} by {} @ {}{}",
                record.verb,
                from,
                to,
                record.actor,
                record.created_at,
                record
                    .note
                    .as_deref()
                    .map_or(String::new(), |note| format!("（{note}）")),
            ));
        }
    }
    if let Some(sessions) = result.sessions.as_ref() {
        lines.push(format!("- sessions: {}", sessions.len()));
        for session in sessions {
            lines.push(format!(
                "  - {} session={:?}（{}/{}）",
                session.session_id, session.source, session.slug, session.local_id
            ));
        }
    }
    Ok(render::task_read_receipt(
        format!(
            "✓ 已查询任务：{}/{}（{}）",
            args.slug,
            args.local_id,
            task.task_status.as_str()
        ),
        lines,
        Some("查询类回执无写动作指引；修订用 update_task，纠偏用 transition_task".to_owned()),
    ))
}

async fn handle_task_stats(ctx: &ServerCtx, args: TaskStatsArgs) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let project_key = address.project_key;
    let scope_label = args
        .slug
        .as_deref()
        .map_or("整个项目".to_owned(), |slug| format!("容器 {slug}"));
    let clock = Arc::clone(&ctx.clock);
    let stats_and_run = task_db_call!(ctx, |conn| {
        let input = TaskStatsInput {
            project_key: &project_key,
            slug: args.slug.as_deref(),
        };
        let stats = forge_task::list::task_stats(&conn, &input)
            .map_err(|err| ForgeMcpError::from_task(&err))?;
        let run_status = args
            .slug
            .as_deref()
            .map(|slug| {
                forge_dispatch::runs::run_status(&conn, clock.as_ref(), &project_key, slug)
                    .map_err(|error| ForgeMcpError::from_dispatch(&error))
            })
            .transpose()?;
        Ok((stats, run_status))
    })?;
    let (stats, run_status) = stats_and_run;
    let pending = stats.by_status.get("pending").copied().unwrap_or(0);
    let mut json_line = json!({
        "total": stats.total,
        "byStatus": stats.by_status,
        "unmetPending": stats.unmet_pending,
    });
    if let Some(status) = run_status {
        json_line["runStatus"] = json!(status.as_str());
    }
    let mut lines = vec![
        format!("json: {json_line}"),
        format!("- total: {}", stats.total),
        format!("- unmetPending: {}", stats.unmet_pending),
    ];
    if let Some(status) = run_status {
        lines.push(format!("- 运行状态：{}", status.label()));
    }
    for status in TaskStatus::all() {
        let count = stats.by_status.get(status.as_str()).copied().unwrap_or(0);
        lines.push(format!("- {}: {}", status.as_str(), count));
    }
    let suggestion = if pending > 0 {
        Some(format!(
            "有 {pending} 张待领取任务（其中 {} 张前置未满足），可用调度工具领取",
            stats.unmet_pending
        ))
    } else {
        Some("当前没有待领取任务".to_owned())
    };
    Ok(render::task_read_receipt(
        format!("✓ 任务统计（{scope_label}）"),
        lines,
        suggestion,
    ))
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ListTasksArgs {
    #[schemars(description = "Optional container slug scope; omitted = whole project.")]
    #[serde(default)]
    pub slug: Option<String>,
    #[schemars(
        with = "String",
        description = "Free-text filter, server-side substring match over summary fields."
    )]
    #[serde(default)]
    pub search: Option<String>,
    #[schemars(
        description = "Status chips filter (subset of pending/in_progress/completed/blocked/suspended/interrupted/skipped/rejected); empty or omitted = all."
    )]
    #[serde(default)]
    pub status: Option<Vec<StatusArg>>,
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct QueryTaskArgs {
    #[schemars(description = "Container slug.")]
    pub slug: String,
    #[schemars(description = "Local task key within the container.")]
    pub local_id: String,
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct TaskStatsArgs {
    #[schemars(description = "Optional container slug scope; omitted = whole project.")]
    #[serde(default)]
    pub slug: Option<String>,
    #[schemars(
        with = "String",
        description = "Optional project root (absolute path). Defaults to the server process working directory."
    )]
    #[serde(default)]
    pub project_path: Option<String>,
}
