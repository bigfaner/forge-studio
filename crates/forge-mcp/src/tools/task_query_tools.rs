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
        "List lightweight task cards (optional slug, search, status filter). Read-only.",
        ctx_route!(handle_list_tasks),
    )
}

fn route_query_task() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<QueryTaskArgs>(
        "query_task",
        "Query one task card snapshot, prerequisites, successors, and record timeline (include_brief=true adds brief/scope/context). Read-only.",
        ctx_route!(handle_query_task),
    )
}

fn route_task_stats() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<TaskStatsArgs>(
        "task_stats",
        "Read task-pool status distribution and unmetPending (include_loop_status=true adds dispatch run/attempts/escalations/schedule). Read-only.",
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
    if args.include_brief.unwrap_or(false) {
        if let Some(brief) = task.brief.as_deref().filter(|b| !b.is_empty()) {
            lines.push("- brief: |".to_owned());
            for line in brief.lines() {
                lines.push(format!("    {line}"));
            }
        }
        for (label, section) in [
            ("scope", task.scope.as_ref()),
            ("context", task.context.as_ref()),
        ] {
            if let Some(section) = section {
                let rendered =
                    serde_json::to_string(section).unwrap_or_else(|_| "(invalid json)".to_owned());
                lines.push(format!("- {label}: {rendered}"));
            }
        }
    } else if let Some(first) = task
        .brief
        .as_deref()
        .filter(|b| !b.is_empty())
        .and_then(|brief| brief.lines().next())
    {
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

#[expect(
    clippy::too_many_lines,
    reason = "内核统计与调度面逐行渲染是同一段回执装配，拆节会打散呈现顺序"
)]
async fn handle_task_stats(ctx: &ServerCtx, args: TaskStatsArgs) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let project_key = address.project_key;
    let scope_label = args
        .slug
        .as_deref()
        .map_or("整个项目".to_owned(), |slug| format!("容器 {slug}"));
    let include_loop_status = args.include_loop_status.unwrap_or(false);
    let clock = Arc::clone(&ctx.clock);
    let snapshot = task_db_call!(ctx, |conn| {
        let input = TaskStatsInput {
            project_key: &project_key,
            slug: args.slug.as_deref(),
        };
        let stats = forge_task::list::task_stats(&conn, &input)
            .map_err(|err| ForgeMcpError::from_task(&err))?;
        let from_dispatch =
            |error: forge_dispatch::errors::DispatchError| ForgeMcpError::from_dispatch(&error);
        let status_of = |task_id: &str| {
            forge_task::repos::TaskRepo::new(&conn)
                .status_of(&project_key, task_id)
                .ok()
                .flatten()
        };
        if !include_loop_status {
            let run_status = args
                .slug
                .as_deref()
                .map(|slug| {
                    forge_dispatch::runs::run_status(&conn, clock.as_ref(), &project_key, slug)
                        .map_err(from_dispatch)
                })
                .transpose()?;
            return Ok((
                stats,
                None,
                forge_dispatch::schedule::MultiScheduleState::default(),
                run_status,
            ));
        }
        let log = forge_dispatch::events::EventLog::new(&conn, clock.as_ref());
        let container = args
            .slug
            .as_deref()
            .map(|slug| {
                forge_dispatch::runs::run_status(&conn, clock.as_ref(), &project_key, slug)
                    .map_err(from_dispatch)
                    .and_then(|status| {
                        container_dispatch(&log, &project_key, slug, status, &status_of)
                    })
            })
            .transpose()?;
        let chain_events = log
            .list_by_scope(&project_key, forge_dispatch::events::Stream::Schedule, None)
            .map_err(from_dispatch)?;
        let schedules = forge_dispatch::schedule::fold_schedules(&chain_events);
        Ok((stats, container, schedules, None))
    })?;
    let (stats, container, schedules, kernel_run_status) = snapshot;
    let pending = stats.by_status.get("pending").copied().unwrap_or(0);
    let mut json_line = json!({
        "total": stats.total,
        "byStatus": stats.by_status,
        "unmetPending": stats.unmet_pending,
    });
    if let Some(status) = kernel_run_status {
        json_line["runStatus"] = json!(status.as_str());
    }
    if let Some(container) = &container {
        json_line["dispatch"] = json!({
            "runStatus": container.status.as_str(),
            "driverSession": container.driver,
            "attemptTotal": container.attempt_total,
            "executingAttempt": container.executing.as_ref().map(|attempt| {
                json!({
                    "taskKey": attempt.task_key,
                    "expert": attempt.expert,
                    "attemptSeq": attempt.attempt_no,
                    "claimedAt": attempt.claimed_at,
                    "workerStartedAt": attempt.flags.worker_started_at,
                    "submitReminded": attempt.flags.submit_reminded,
                    "stoppedUnsettled": attempt.flags.stopped_unsettled,
                    "agentTypeMismatch": attempt.flags.agent_type_mismatch,
                    "stalled": attempt.flags.stalled,
                    "released": attempt.flags.released,
                })
            }),
            "openEscalations": container.escalations.len(),
        });
    }
    if !schedules.open.is_empty() {
        json_line["schedules"] = json!(
            schedules
                .open
                .iter()
                .map(|chain| json!({
                    "chainId": chain.chain_id,
                    "slugs": chain.slugs,
                    "done": chain.done,
                }))
                .collect::<Vec<_>>()
        );
        if let [only] = schedules.open.as_slice() {
            json_line["schedule"] = json!({
                "open": true,
                "chainId": only.chain_id,
                "slugs": only.slugs,
                "done": only.done,
            });
        }
    }
    let mut lines = vec![
        format!("json: {json_line}"),
        format!("- total: {}", stats.total),
        format!("- unmetPending: {}", stats.unmet_pending),
    ];
    if let Some(status) = kernel_run_status {
        lines.push(format!("- 运行状态：{}", status.label()));
    }
    if let Some(container) = &container {
        lines.push(format!(
            "- 运行状态：{}{}",
            container.status.label(),
            container
                .opened_at
                .as_deref()
                .map_or(String::new(), |ts| format!("（运行开始 {ts}）")),
        ));
        lines.push(format!(
            "- 活跃驱动会话：{}",
            container.driver.as_deref().unwrap_or("无"),
        ));
        match &container.executing {
            Some(attempt) => {
                lines.push(format!(
                    "- 当前执行尝试：{}（{}，第 {} 次尝试，领取 {}）",
                    attempt.task_key, attempt.expert, attempt.attempt_no, attempt.claimed_at,
                ));
                lines.push(format!(
                    "  - worker 启动时间：{}",
                    attempt
                        .flags
                        .worker_started_at
                        .as_deref()
                        .unwrap_or("未启动"),
                ));
                lines.push(format!(
                    "  - 已提醒结算：{}",
                    yes_no(attempt.flags.submit_reminded)
                ));
                lines.push(format!(
                    "  - 已结束却未结算：{}",
                    yes_no(attempt.flags.stopped_unsettled)
                ));
                lines.push(format!(
                    "  - 子代理类型不匹配：{}",
                    yes_no(attempt.flags.agent_type_mismatch)
                ));
                lines.push(format!("  - 超时告警：{}", yes_no(attempt.flags.stalled)));
                lines.push(format!(
                    "  - 已认领退回：{}",
                    yes_no(attempt.flags.released)
                ));
            }
            None => lines.push(format!(
                "- 尝试记录：共 {} 次，当前无执行中尝试",
                container.attempt_total,
            )),
        }
        lines.push(format!("- 待裁决：{} 项", container.escalations.len()));
        for (index, escalation) in container.escalations.iter().enumerate() {
            lines.push(format!("  - 待裁决 {}：{escalation}", index + 1));
        }
    }
    for status in TaskStatus::all() {
        let count = stats.by_status.get(status.as_str()).copied().unwrap_or(0);
        lines.push(format!("- {}: {}", status.as_str(), count));
    }
    if include_loop_status {
        for active in &schedules.open {
            lines.push(format!(
                "- 编排链：{}（{}）",
                active_chain_line(active),
                active.chain_id
            ));
        }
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

fn yes_no(value: bool) -> &'static str {
    if value { "是" } else { "否" }
}

struct ContainerDispatch {
    status: forge_dispatch::runs::RunStatus,
    opened_at: Option<String>,
    driver: Option<String>,
    attempt_total: usize,
    executing: Option<ExecutingAttemptView>,
    escalations: Vec<String>,
}

struct ExecutingAttemptView {
    task_key: String,
    expert: String,
    attempt_no: u32,
    claimed_at: String,
    flags: AttemptFlags,
}

#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "六个独立尝试生命周期标志，由事件折叠所得，非互斥状态机"
)]
struct AttemptFlags {
    worker_started_at: Option<String>,
    submit_reminded: bool,
    stopped_unsettled: bool,
    agent_type_mismatch: bool,
    stalled: bool,
    released: bool,
}

fn container_dispatch(
    log: &forge_dispatch::events::EventLog<'_>,
    project_key: &str,
    slug: &str,
    status: forge_dispatch::runs::RunStatus,
    status_of: &dyn Fn(&str) -> Option<String>,
) -> Result<ContainerDispatch, ForgeMcpError> {
    use forge_dispatch::events::{EventType, Stream};
    let from_dispatch =
        |error: forge_dispatch::errors::DispatchError| ForgeMcpError::from_dispatch(&error);
    let run_events = log
        .list_by_scope(project_key, Stream::Run, Some(slug))
        .map_err(from_dispatch)?;
    let attempt_events = log
        .list_by_scope(project_key, Stream::Attempt, Some(slug))
        .map_err(from_dispatch)?;
    let escalation_events = log
        .list_by_scope(project_key, Stream::Escalation, Some(slug))
        .map_err(from_dispatch)?;
    let run_state = forge_dispatch::runs::fold(&run_events);
    let opened_at = run_events
        .iter()
        .rev()
        .find(|event| event.event_type == EventType::RunOpened)
        .map(|event| event.created_at.clone());
    let records = forge_dispatch::attempts::fold(&attempt_events);
    let executing = forge_dispatch::attempts::executing(&records, status_of)
        .into_iter()
        .next_back()
        .map(|record| ExecutingAttemptView {
            task_key: format!("{slug}/{}", record.claim.local_id),
            expert: record
                .claim
                .expert
                .clone()
                .unwrap_or_else(|| "forge-worker".to_owned()),
            attempt_no: record.claim.attempt_seq,
            claimed_at: record.claimed_at.clone(),
            flags: attempt_flags(&attempt_events, &record.attempt_id),
        });
    let escalations = forge_dispatch::escalations::fold_open(&escalation_events, &status_of)
        .into_iter()
        .map(|(event, payload)| {
            format!(
                "[{}] {}/{} — {}（{}）",
                payload.kind, slug, payload.local_id, payload.detail, event.created_at,
            )
        })
        .collect();
    Ok(ContainerDispatch {
        status,
        opened_at,
        driver: run_state.driver,
        attempt_total: records.len(),
        executing,
        escalations,
    })
}

fn attempt_flags(
    events: &[forge_dispatch::events::DispatchEvent],
    attempt_id: &str,
) -> AttemptFlags {
    use forge_dispatch::events::EventType;
    let mut flags = AttemptFlags::default();
    for event in events
        .iter()
        .filter(|event| event.entity_id.as_deref() == Some(attempt_id))
    {
        match event.event_type {
            EventType::AttemptWorkerStarted => {
                flags.worker_started_at = Some(event.created_at.clone());
            }
            EventType::AttemptSubmitReminded => flags.submit_reminded = true,
            EventType::AttemptWorkerStopped => {
                let settled = serde_json::from_str::<serde_json::Value>(&event.payload_json)
                    .ok()
                    .and_then(|payload| payload.get("settled").and_then(serde_json::Value::as_bool))
                    .unwrap_or(true);
                flags.stopped_unsettled = !settled;
            }
            EventType::AttemptAgentTypeMismatch => flags.agent_type_mismatch = true,
            EventType::AttemptStalled => flags.stalled = true,
            EventType::AttemptReleased => flags.released = true,
            _ => {}
        }
    }
    flags
}

fn active_chain_line(chain: &forge_dispatch::schedule::ActiveSchedule) -> String {
    let head = forge_dispatch::schedule::active_head_of(chain);
    chain
        .slugs
        .iter()
        .map(|slug| {
            let marker = if chain.done.iter().any(|done| done == slug) {
                " [已完成]"
            } else if head == Some(slug.as_str()) {
                " [当前链头]"
            } else {
                ""
            };
            format!("{slug}{marker}")
        })
        .collect::<Vec<_>>()
        .join(" → ")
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
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct QueryTaskArgs {
    #[schemars(description = "Container slug.")]
    pub slug: String,
    #[schemars(description = "Local task key.")]
    pub local_id: String,
    #[schemars(
        description = "Include the complete brief / scope / context fields (dispatch brief fallback). Default false keeps the kernel-identical output."
    )]
    #[serde(default)]
    pub include_brief: Option<bool>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct TaskStatsArgs {
    #[schemars(description = "Optional container slug scope; omitted = whole project.")]
    #[serde(default)]
    pub slug: Option<String>,
    #[schemars(
        description = "Append the dispatch face (run status, active driver session, attempt records with lifecycle flags, open escalations, schedule chain) folded from dispatch_events. Default false keeps the kernel-identical output."
    )]
    #[serde(default)]
    pub include_loop_status: Option<bool>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use chrono::{DateTime, Utc};
    use forge_dispatch::schedule::ScheduleLog;
    use forge_infra::ports::{Canonicalize, Clock, CommandRunner, EnvProbe, RunError, RunOutput};

    use super::{TaskStatsArgs, handle_task_stats};
    use crate::db::BlockingDb;
    use crate::server::{ServerCtx, ServerDeps};
    use crate::tools::claim_tools::{ExpertProbe, ProbeContext};

    struct FixedClock(DateTime<Utc>);
    impl Clock for FixedClock {
        fn now(&self) -> DateTime<Utc> {
            self.0
        }
    }

    struct TestEnv(PathBuf);
    impl EnvProbe for TestEnv {
        fn env_var(&self, _name: &str) -> Option<String> {
            None
        }
        fn path_exists(&self, path: &Path) -> bool {
            path.exists()
        }
        fn cwd(&self) -> PathBuf {
            self.0.clone()
        }
    }

    struct PassCanonicalize;
    impl Canonicalize for PassCanonicalize {
        fn canonical(&self, path: &Path) -> std::io::Result<PathBuf> {
            Ok(path.to_path_buf())
        }
    }

    struct NoopRunner;
    impl CommandRunner for NoopRunner {
        fn run(
            &self,
            _program: &str,
            _args: &[&str],
            _cwd: Option<&Path>,
        ) -> Result<RunOutput, RunError> {
            Ok(RunOutput {
                code: 1,
                stdout: String::new(),
                stderr: String::new(),
            })
        }
    }

    struct AlwaysExpert;
    impl ExpertProbe for AlwaysExpert {
        fn is_installed(&self, _expert: &str, _ctx: &ProbeContext<'_>) -> bool {
            true
        }
    }

    fn test_ctx(root: &Path) -> (ServerCtx, Arc<dyn Clock>, String) {
        let clock: Arc<dyn Clock> = Arc::new(FixedClock(
            DateTime::parse_from_rfc3339("2026-06-01T08:00:00Z")
                .expect("timestamp")
                .with_timezone(&Utc),
        ));
        let shared = forge_compose::open_forge_db(root, clock.as_ref()).expect("open db");
        let service = forge_spec::service::SpecService::from_shared(shared);
        let deps = ServerDeps {
            expert_probe: Arc::new(AlwaysExpert),
            probe: Arc::new(TestEnv(root.to_path_buf())),
            canonicalize: Arc::new(PassCanonicalize),
            runner: Arc::new(NoopRunner),
            clock: Arc::clone(&clock),
        };
        let ctx = ServerCtx::new(deps, BlockingDb::new(service));
        let project_path = root.to_string_lossy().into_owned();
        (ctx, clock, project_path)
    }

    #[tokio::test]
    async fn task_stats_include_loop_status_lists_all_active_parallel_chains() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (ctx, clock, project_path) = test_ctx(dir.path());
        let project_key = ctx
            .resolver
            .resolve(Some(&project_path))
            .expect("resolve")
            .project_key;

        let empty_receipt = handle_task_stats(
            &ctx,
            TaskStatsArgs {
                slug: None,
                include_loop_status: Some(true),
                project_path: Some(project_path.clone()),
            },
        )
        .await
        .expect("task_stats empty");
        assert!(!empty_receipt.contains("- 编排链："), "{empty_receipt}");

        let (c1, c2) = {
            let conn = ctx.task_conn.lock().expect("lock");
            let log = ScheduleLog::new(&conn, clock.as_ref());
            let c1 = log
                .create_chain(&project_key, &["alpha".to_owned(), "beta".to_owned()])
                .expect("c1");
            log.mark_node_done(&project_key, "alpha").expect("done");
            let c2 = log
                .create_chain(&project_key, &["gamma".to_owned(), "delta".to_owned()])
                .expect("c2");
            (c1.chain_id, c2.chain_id)
        };

        let multi_receipt = handle_task_stats(
            &ctx,
            TaskStatsArgs {
                slug: None,
                include_loop_status: Some(true),
                project_path: Some(project_path),
            },
        )
        .await
        .expect("task_stats multi");
        assert!(
            multi_receipt.contains(&format!(
                "- 编排链：alpha [已完成] → beta [当前链头]（{c1}）"
            )),
            "{multi_receipt}"
        );
        assert!(
            multi_receipt.contains(&format!("- 编排链：gamma [当前链头] → delta（{c2}）")),
            "{multi_receipt}"
        );
        assert!(multi_receipt.contains("\"schedules\""), "{multi_receipt}");
    }
}
