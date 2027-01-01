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
        "Manual task status correction with non-empty reason (tool-face edges only; completed/in_progress disallowed).",
        ctx_route!(handle_transition_task),
    )
}

fn route_requeue_task() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<RequeueTaskArgs>(
        "requeue_task",
        "Atomically revise brief and return an unoccupied in_progress/interrupted task to pending with non-empty reason.",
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
        let (resolved, diag) = match forge_dispatch::escalations::resolve_after_transition(
            &conn,
            clock.as_ref(),
            &forge_dispatch::escalations::StatusLeaveInput {
                project_key: &project_key,
                slug: &slug,
                task_id: &task_id,
                from: outcome.from_status,
                to: to_status,
                reason: &reason,
            },
            &outcome.restored,
        ) {
            Ok(kinds) => (kinds, None),
            Err(error) => (
                Vec::new(),
                Some(format!("[escalation.resolved] 解除失败：{error}")),
            ),
        };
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
            &|tx_conn| {
                forge_dispatch::attempts::has_in_flight_attempt(
                    tx_conn,
                    clock.as_ref(),
                    &project_key,
                    &slug,
                    &task_id,
                )
                .map_err(|err| match err {
                    forge_dispatch::errors::DispatchError::Sqlite(sql_err) => {
                        forge_task::errors::TaskError::Sqlite(sql_err)
                    }
                    forge_dispatch::errors::DispatchError::Task(task_err) => task_err,
                    other => forge_task::errors::TaskError::ToolArgsInvalid {
                        detail: other.to_string(),
                    },
                })
            },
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
    #[schemars(description = "Local task key.")]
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
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RequeueTaskArgs {
    #[schemars(description = "Container slug.")]
    pub slug: String,
    #[schemars(description = "Local task key.")]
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
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Utc};
    use forge_dispatch::claim::{ClaimReceipt, ClaimStepInput, claim_step};
    use forge_dispatch::events::{DispatchAppend, EventLog, EventType};
    use forge_infra::ports::{Canonicalize, Clock, CommandRunner, EnvProbe, RunError, RunOutput};
    use forge_task::add::AddTaskInput;
    use std::path::{Path, PathBuf};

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

    impl crate::tools::claim_tools::ExpertProbe for AlwaysExpert {
        fn is_installed(
            &self,
            _expert: &str,
            _ctx: &crate::tools::claim_tools::ProbeContext<'_>,
        ) -> bool {
            true
        }
    }

    fn test_ctx(root: &Path) -> (ServerCtx, String) {
        let clock: Arc<dyn Clock> = Arc::new(FixedClock(
            DateTime::parse_from_rfc3339("2026-06-01T08:00:00Z")
                .expect("timestamp")
                .with_timezone(&Utc),
        ));
        let shared = forge_compose::open_forge_db(root, clock.as_ref()).expect("open db");
        let service = forge_spec::service::SpecService::from_shared(shared);
        let deps = crate::server::ServerDeps {
            expert_probe: Arc::new(AlwaysExpert),
            probe: Arc::new(TestEnv(root.to_path_buf())),
            canonicalize: Arc::new(PassCanonicalize),
            runner: Arc::new(NoopRunner),
            clock,
        };
        let ctx = ServerCtx::new(deps, crate::db::BlockingDb::new(service));
        let address = ctx
            .resolver
            .resolve(Some(root.to_str().expect("utf8 path")))
            .expect("resolve");
        (ctx, address.project_key)
    }

    #[tokio::test]
    async fn requeue_task_rejects_in_flight_and_allows_after_worker_stopped() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (ctx, project_key) = test_ctx(dir.path());
        let project_path = dir.path().to_str().expect("utf8 path").to_owned();

        let (task_id, local_id, attempt_id) = {
            let mut conn = ctx.task_conn.lock().expect("lock");
            let added = forge_task::add::add_task(
                &conn,
                ctx.clock.as_ref(),
                &AddTaskInput {
                    project_key: &project_key,
                    slug: "requeue-guard",
                    title: "在飞重排护栏测试",
                    brief: Some("原始简报"),
                    acceptance_criteria_json: Some(r#"["AC1"]"#),
                    priority: None,
                    tiers_json: None,
                    scope_json: None,
                    context_json: None,
                    depends_on: &[],
                    source_task: None,
                    block_source: false,
                },
            )
            .expect("add task");
            let receipt = claim_step(
                &mut conn,
                ctx.clock.as_ref(),
                &ClaimStepInput {
                    project_key: &project_key,
                    slug: "requeue-guard",
                    session_id: "claude-code:s1",
                    worktree: None,
                },
            )
            .expect("claim step");
            let ClaimReceipt::Claimed(claimed) = receipt else {
                panic!("expected Claimed, got {receipt:?}");
            };
            (added.task_id, added.local_id, claimed.attempt_id)
        };

        let rejected = handle_requeue_task(
            &ctx,
            RequeueTaskArgs {
                slug: "requeue-guard".to_owned(),
                local_id: local_id.clone(),
                brief: "不应生效的新简报".to_owned(),
                reason: "尝试重排在飞任务".to_owned(),
                project_path: Some(project_path.clone()),
            },
        )
        .await
        .expect_err("active in-flight attempt must be rejected");
        assert_eq!(rejected.code, "ERR_TASK_IN_FLIGHT");

        {
            let conn = ctx.task_conn.lock().expect("lock");
            EventLog::new(&conn, ctx.clock.as_ref())
                .append(&DispatchAppend {
                    project_key: project_key.clone(),
                    slug: Some("requeue-guard".to_owned()),
                    event_type: EventType::AttemptWorkerStopped,
                    entity_id: Some(attempt_id),
                    session_id: Some("claude-code:s1".to_owned()),
                    payload: json!({
                        "task_id": task_id,
                        "settled": false,
                        "exited_without_submit": true,
                    }),
                })
                .expect("append worker stopped");
        }

        let receipt = handle_requeue_task(
            &ctx,
            RequeueTaskArgs {
                slug: "requeue-guard".to_owned(),
                local_id,
                brief: "异常退出后修订的简报".to_owned(),
                reason: "worker 已异常退出".to_owned(),
                project_path: Some(project_path),
            },
        )
        .await
        .expect("requeue after AttemptWorkerStopped must succeed");
        assert!(receipt.contains("in_progress → pending"), "{receipt}");
    }
}
