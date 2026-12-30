use forge_dispatch::schedule::{ScheduleLog, ScheduleUpdate, active_head_of, chain_head_of};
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
        "Create a new independent active container execution chain (ordered slugs, non-empty).",
        ctx_route!(handle_create_schedule),
    )
}

fn route_update_schedule() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<UpdateScheduleArgs>(
        "update_schedule",
        "Append and/or remove slugs on an active orchestration chain (optional chain_id).",
        ctx_route!(handle_update_schedule),
    )
}

fn route_stop_schedule() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<StopScheduleArgs>(
        "stop_schedule",
        "Close an active orchestration chain with a non-empty reason (optional chain_id).",
        ctx_route!(handle_stop_schedule),
    )
}

fn chain_lines(
    chain_id: Option<&str>,
    slugs: &[String],
    done: &[String],
    head: Option<&str>,
) -> Vec<String> {
    let head = match head {
        Some(head) => format!("- 当前链头：{head}"),
        None => "- 当前链头：无（全部节点已收口）".to_owned(),
    };
    let done = if done.is_empty() {
        "- 已完成节点：无".to_owned()
    } else {
        format!("- 已完成节点：{}", done.join("、"))
    };
    let mut lines = Vec::with_capacity(4);
    if let Some(chain_id) = chain_id {
        lines.push(format!("- 队列 ID：{chain_id}"));
    }
    lines.push(format!("- 执行顺序：{}", slugs.join(" → ")));
    lines.push(done);
    lines.push(head);
    lines
}

fn chain_next_step(head: Option<&str>) -> String {
    match head {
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
    let head = active_head_of(&state);
    Ok(render::task_write_receipt(
        format!("✓ 编排链已创建（共 {} 个容器）", state.slugs.len()),
        chain_lines(Some(&state.chain_id), &state.slugs, &state.done, head),
        &[chain_next_step(head)],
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
    let chain_id = args.chain_id.clone();
    let clock = std::sync::Arc::clone(&ctx.clock);
    let state = task_db_call!(ctx, |conn| {
        ScheduleLog::new(&conn, clock.as_ref())
            .update_chain(
                &project_key,
                chain_id.as_deref(),
                &ScheduleUpdate { append, remove },
            )
            .map_err(|err| ForgeMcpError::from_dispatch(&err))
    })?;
    let head = chain_head_of(&state);
    Ok(render::task_write_receipt(
        format!("✓ 编排链已更新（共 {} 个容器）", state.slugs.len()),
        chain_lines(state.chain_id.as_deref(), &state.slugs, &state.done, head),
        &[chain_next_step(head)],
    ))
}

async fn handle_stop_schedule(
    ctx: &ServerCtx,
    args: StopScheduleArgs,
) -> Result<String, ForgeMcpError> {
    let address = ctx.resolver.resolve(args.project_path.as_deref())?;
    let project_key = address.project_key;
    let chain_id = args.chain_id.clone();
    let reason = args.reason.trim().to_owned();
    let reason_for_call = reason.clone();
    let clock = std::sync::Arc::clone(&ctx.clock);
    let closed = task_db_call!(ctx, |conn| {
        ScheduleLog::new(&conn, clock.as_ref())
            .stop_chain(&project_key, chain_id.as_deref(), &reason_for_call, false)
            .map_err(|err| ForgeMcpError::from_dispatch(&err))
    })?;
    Ok(render::task_write_receipt(
        "✓ 编排链已停止".to_owned(),
        vec![
            format!("- 队列 ID：{}", closed.chain_id),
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
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct UpdateScheduleArgs {
    #[schemars(
        description = "Target active chain_id; optional when only one active chain exists, required when multiple active chains exist."
    )]
    #[serde(default)]
    pub chain_id: Option<String>,
    #[schemars(description = "Slugs appended to the tail of the chain.")]
    #[serde(default)]
    pub append: Option<Vec<String>>,
    #[schemars(description = "Slugs removed from the chain.")]
    #[serde(default)]
    pub remove: Option<Vec<String>>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct StopScheduleArgs {
    #[schemars(description = "Required non-empty reason recorded on schedule.stopped.")]
    pub reason: String,
    #[schemars(
        description = "Target active chain_id; optional when only one active chain exists, required when multiple active chains exist."
    )]
    #[serde(default)]
    pub chain_id: Option<String>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use chrono::{DateTime, Utc};
    use forge_dispatch::events::{EventLog, Stream};
    use forge_dispatch::schedule::fold_schedules;
    use forge_infra::ports::{Canonicalize, Clock, CommandRunner, EnvProbe, RunError, RunOutput};

    use super::{
        CreateScheduleArgs, StopScheduleArgs, UpdateScheduleArgs, handle_create_schedule,
        handle_stop_schedule, handle_update_schedule,
    };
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

    fn extract_chain_id(receipt: &str) -> String {
        receipt
            .lines()
            .find_map(|line| line.strip_prefix("- 队列 ID："))
            .expect("receipt should contain 队列 ID")
            .trim()
            .to_owned()
    }

    #[tokio::test]
    async fn create_schedule_creates_parallel_chains_and_rejects_cross_chain_slug_conflict() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (ctx, clock, project_path) = test_ctx(dir.path());
        let project_key = ctx
            .resolver
            .resolve(Some(&project_path))
            .expect("resolve")
            .project_key;

        let r1 = handle_create_schedule(
            &ctx,
            CreateScheduleArgs {
                slugs: vec!["spec-a".to_owned(), "spec-b".to_owned()],
                project_path: Some(project_path.clone()),
            },
        )
        .await
        .expect("create chain 1");
        let c1 = extract_chain_id(&r1);
        assert!(r1.contains("执行顺序：spec-a → spec-b"), "{r1}");
        assert!(r1.contains("当前链头：spec-a"), "{r1}");

        let r2 = handle_create_schedule(
            &ctx,
            CreateScheduleArgs {
                slugs: vec!["spec-c".to_owned(), "spec-d".to_owned()],
                project_path: Some(project_path.clone()),
            },
        )
        .await
        .expect("create chain 2");
        let c2 = extract_chain_id(&r2);
        assert_ne!(c1, c2);
        assert!(r2.contains("执行顺序：spec-c → spec-d"), "{r2}");
        assert!(r2.contains("当前链头：spec-c"), "{r2}");

        let events_before = {
            let conn = ctx.task_conn.lock().expect("lock");
            EventLog::new(&conn, clock.as_ref())
                .list_by_scope(&project_key, Stream::Schedule, None)
                .expect("events")
                .len()
        };

        let err = handle_create_schedule(
            &ctx,
            CreateScheduleArgs {
                slugs: vec!["spec-b".to_owned(), "spec-e".to_owned()],
                project_path: Some(project_path),
            },
        )
        .await
        .expect_err("cross-chain slug conflict should fail");
        assert_eq!(err.code, "ERR_SCHEDULE_SLUG_CONFLICT", "{err:?}");

        let events_after = {
            let conn = ctx.task_conn.lock().expect("lock");
            EventLog::new(&conn, clock.as_ref())
                .list_by_scope(&project_key, Stream::Schedule, None)
                .expect("events")
        };
        assert_eq!(events_after.len(), events_before);
        let multi = fold_schedules(&events_after);
        assert_eq!(multi.open.len(), 2);
    }

    #[tokio::test]
    async fn update_and_stop_schedule_reject_zero_chain_and_auto_hit_single_chain() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (ctx, clock, project_path) = test_ctx(dir.path());
        let project_key = ctx
            .resolver
            .resolve(Some(&project_path))
            .expect("resolve")
            .project_key;

        let err = handle_update_schedule(
            &ctx,
            UpdateScheduleArgs {
                chain_id: None,
                append: Some(vec!["spec-a".to_owned()]),
                remove: None,
                project_path: Some(project_path.clone()),
            },
        )
        .await
        .expect_err("0 chains update should fail");
        assert_eq!(err.code, "ERR_SCHEDULE_CLOSED");

        let err = handle_stop_schedule(
            &ctx,
            StopScheduleArgs {
                chain_id: Some("missing".to_owned()),
                reason: "no open chain".to_owned(),
                project_path: Some(project_path.clone()),
            },
        )
        .await
        .expect_err("0 chains stop should fail");
        assert_eq!(err.code, "ERR_SCHEDULE_CLOSED");

        let r1 = handle_create_schedule(
            &ctx,
            CreateScheduleArgs {
                slugs: vec!["spec-a".to_owned()],
                project_path: Some(project_path.clone()),
            },
        )
        .await
        .expect("create chain 1");
        let c1 = extract_chain_id(&r1);

        let updated_single = handle_update_schedule(
            &ctx,
            UpdateScheduleArgs {
                chain_id: None,
                append: Some(vec!["spec-b".to_owned()]),
                remove: None,
                project_path: Some(project_path.clone()),
            },
        )
        .await
        .expect("single chain update without chain_id should auto-hit");
        assert_eq!(extract_chain_id(&updated_single), c1);
        assert!(
            updated_single.contains("执行顺序：spec-a → spec-b"),
            "{updated_single}"
        );

        let stopped = handle_stop_schedule(
            &ctx,
            StopScheduleArgs {
                chain_id: None,
                reason: "auto-hit single chain".to_owned(),
                project_path: Some(project_path),
            },
        )
        .await
        .expect("single chain stop without chain_id should auto-hit");
        assert_eq!(extract_chain_id(&stopped), c1);

        let conn = ctx.task_conn.lock().expect("lock");
        let events = EventLog::new(&conn, clock.as_ref())
            .list_by_scope(&project_key, Stream::Schedule, None)
            .expect("events");
        let multi = fold_schedules(&events);
        assert_eq!(multi.open.len(), 0);
        assert_eq!(multi.history.len(), 1);
    }

    #[tokio::test]
    async fn update_and_stop_schedule_fail_closed_on_multi_chain_without_chain_id() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (ctx, clock, project_path) = test_ctx(dir.path());
        let project_key = ctx
            .resolver
            .resolve(Some(&project_path))
            .expect("resolve")
            .project_key;

        let r1 = handle_create_schedule(
            &ctx,
            CreateScheduleArgs {
                slugs: vec!["spec-a".to_owned()],
                project_path: Some(project_path.clone()),
            },
        )
        .await
        .expect("create chain 1");
        let c1 = extract_chain_id(&r1);

        let r2 = handle_create_schedule(
            &ctx,
            CreateScheduleArgs {
                slugs: vec!["spec-c".to_owned()],
                project_path: Some(project_path.clone()),
            },
        )
        .await
        .expect("create chain 2");
        let c2 = extract_chain_id(&r2);

        let err_update = handle_update_schedule(
            &ctx,
            UpdateScheduleArgs {
                chain_id: None,
                append: Some(vec!["spec-d".to_owned()]),
                remove: None,
                project_path: Some(project_path.clone()),
            },
        )
        .await
        .expect_err("multi chain update without chain_id should be ambiguous");
        assert_eq!(err_update.code, "ERR_SCHEDULE_AMBIGUOUS");
        assert!(err_update.message.contains(&c1), "{}", err_update.message);
        assert!(err_update.message.contains(&c2), "{}", err_update.message);

        let err_stop = handle_stop_schedule(
            &ctx,
            StopScheduleArgs {
                chain_id: None,
                reason: "ambiguous".to_owned(),
                project_path: Some(project_path.clone()),
            },
        )
        .await
        .expect_err("multi chain stop without chain_id should be ambiguous");
        assert_eq!(err_stop.code, "ERR_SCHEDULE_AMBIGUOUS");
        assert!(err_stop.message.contains(&c1), "{}", err_stop.message);
        assert!(err_stop.message.contains(&c2), "{}", err_stop.message);

        let updated_c1 = handle_update_schedule(
            &ctx,
            UpdateScheduleArgs {
                chain_id: Some(c1.clone()),
                append: Some(vec!["spec-b".to_owned()]),
                remove: None,
                project_path: Some(project_path.clone()),
            },
        )
        .await
        .expect("explicit chain_id update should succeed");
        assert_eq!(extract_chain_id(&updated_c1), c1);
        assert!(
            updated_c1.contains("执行顺序：spec-a → spec-b"),
            "{updated_c1}"
        );

        let stopped_c1 = handle_stop_schedule(
            &ctx,
            StopScheduleArgs {
                chain_id: Some(c1.clone()),
                reason: "done with c1".to_owned(),
                project_path: Some(project_path),
            },
        )
        .await
        .expect("explicit chain_id stop should succeed");
        assert_eq!(extract_chain_id(&stopped_c1), c1);

        let conn = ctx.task_conn.lock().expect("lock");
        let events = EventLog::new(&conn, clock.as_ref())
            .list_by_scope(&project_key, Stream::Schedule, None)
            .expect("events");
        let multi = fold_schedules(&events);
        assert_eq!(multi.open.len(), 1);
        assert_eq!(multi.open[0].chain_id, c2);
        assert_eq!(multi.history.len(), 1);
    }
}
