//! `claim_task` 工具与单源领取回执渲染（design §1/§6）：`forge hook stop` 拦停时复用
//! 同一份 `render_claim_receipt`，回执为纯文本三段（首行结论 / `- 标签：值` /
//! `下一步：`），零简报正文、不夹 JSON、不解释派发伪代码与 hook。
//!
//! 专家存在性由装配层探针注入（`ServerCtx` 持 `ExpertProbe`），本域不读 agent 应用目录。

use std::path::Path;
use std::sync::Arc;

use forge_dispatch::brief::{self, GENERIC_WORKER, TRIAGE_ANALYST};
use forge_dispatch::claim::{ClaimReceipt, ClaimStepInput};
use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use crate::errors::ForgeMcpError;
use crate::server::{ForgeServer, ServerCtx};
use crate::tools::spec_tools::{ctx_route, dyn_tool_route};
use crate::tools::task_db_call;

pub const CLAIM_TOOL_NAMES: [&str; 2] = ["claim_task", "stop_task_loop"];

#[derive(Debug, Clone, Copy)]
pub struct ProbeContext<'a> {
    pub session_id: &'a str,
    pub project_root: Option<&'a Path>,
}

/// agent 应用专家存在性探针：装配层注入，替代实现只在测试侧组合根装配。
pub trait ExpertProbe: Send + Sync {
    fn is_installed(&self, expert: &str, ctx: &ProbeContext<'_>) -> bool;
}

pub(crate) fn claim_tool_routes() -> Result<Vec<ToolRoute<ForgeServer>>, ForgeMcpError> {
    Ok(vec![route_claim_task()?, route_stop_task_loop()?])
}

fn route_claim_task() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<ClaimTaskArgs>(
        "claim_task",
        "Step-claim the next task of a container and bind this session to its task loop. Hook injects session_id/cwd; never fill manually.",
        ctx_route!(handle_claim_task),
    )
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ClaimTaskArgs {
    #[schemars(description = "Container slug.")]
    pub slug: String,
    #[schemars(with = "String", description = "Hook-injected; do not fill.")]
    #[serde(default)]
    pub session_id: Option<String>,
    #[schemars(with = "String", description = "Hook-injected; do not fill.")]
    #[serde(default)]
    pub cwd: Option<String>,
    #[schemars(with = "String", description = "Project root (abs path).")]
    #[serde(default)]
    pub project_path: Option<String>,
}

async fn handle_claim_task(ctx: &ServerCtx, args: ClaimTaskArgs) -> Result<String, ForgeMcpError> {
    let Some(session_id) = args
        .session_id
        .clone()
        .map(|session| session.trim().to_owned())
        .filter(|session| !session.is_empty())
    else {
        return Err(session_context_missing());
    };
    let cwd = args.cwd.clone().filter(|cwd| !cwd.trim().is_empty());
    let address = ctx
        .resolver
        .resolve(cwd.as_deref().or(args.project_path.as_deref()))?;
    let project_root = address.project_root;
    let project_key = address.project_key;
    let worktree = address.workspace_root.to_string_lossy().into_owned();
    let slug = args.slug.clone();
    let claim_session_id = session_id.clone();
    let clock = Arc::clone(&ctx.clock);
    let receipt = task_db_call!(ctx, |conn| {
        let mut conn = conn;
        forge_dispatch::claim::claim_step(
            &mut conn,
            clock.as_ref(),
            &ClaimStepInput {
                project_key: &project_key,
                slug: &slug,
                session_id: &claim_session_id,
                worktree: Some(&worktree),
            },
        )
        .map_err(|error| ForgeMcpError::from_dispatch(&error))
    })?;
    let probe_ctx = ProbeContext {
        session_id: &session_id,
        project_root: Some(&project_root),
    };
    Ok(render_claim_receipt(
        &receipt,
        ctx.expert_probe.as_ref(),
        &probe_ctx,
    ))
}

fn route_stop_task_loop() -> Result<ToolRoute<ForgeServer>, ForgeMcpError> {
    dyn_tool_route::<StopTaskLoopArgs>(
        "stop_task_loop",
        "Detach this session from its active task loop (records run.driver_detached; keeps run/tasks/slots intact). Hook injects session_id.",
        ctx_route!(handle_stop_task_loop),
    )
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct StopTaskLoopArgs {
    #[schemars(with = "String", description = "Hook-injected; do not fill.")]
    #[serde(default)]
    pub session_id: Option<String>,
}

async fn handle_stop_task_loop(
    ctx: &ServerCtx,
    args: StopTaskLoopArgs,
) -> Result<String, ForgeMcpError> {
    let session_id = args
        .session_id
        .clone()
        .map(|session| session.trim().to_owned())
        .filter(|session| !session.is_empty())
        .ok_or_else(session_context_missing)?;
    let clock = Arc::clone(&ctx.clock);
    let detached = task_db_call!(ctx, |conn| {
        forge_dispatch::runs::stop_task_loop(&conn, clock.as_ref(), &session_id).map_err(|error| {
            match &error {
                forge_dispatch::errors::DispatchError::NotBound => ForgeMcpError::not_bound(),
                _ => ForgeMcpError::from_dispatch(&error),
            }
        })
    })?;
    Ok([
        format!("✓ 已解除调度绑定：{}", detached.slug),
        format!("- 容器：{}", detached.slug),
        "- 运行：未结束（容器任务与并发名额保持原状）".to_owned(),
        "- 已记录：run.driver_detached".to_owned(),
        next_step(&format!(
            "本会话结束响应不再自动领取；需要恢复调度时调用 claim_task(slug=\"{}\") 重新绑定",
            detached.slug
        )),
    ]
    .join("\n"))
}

pub(crate) fn session_context_missing() -> ForgeMcpError {
    ForgeMcpError::spec_with(
        "ERR_SESSION_CONTEXT_MISSING",
        "缺少 hook 注入的会话上下文（session_id / cwd）",
        json!({
            "hint": "请先运行 forge install --agent claude（或 agy / codex）安装 hook 并重启会话；不要手填或猜测 session_id",
        }),
    )
}

/// 单源回执渲染：`claim_task` 工具与 `forge hook stop` 拦停共用。
#[must_use]
pub fn render_claim_receipt(
    receipt: &ClaimReceipt,
    experts: &dyn ExpertProbe,
    ctx: &ProbeContext<'_>,
) -> String {
    match receipt {
        ClaimReceipt::Claimed(claimed) => render_claimed(claimed, experts, ctx),
        ClaimReceipt::TriageRequired(triage) => render_triage_required(triage),
        ClaimReceipt::TriageInProgress {
            slug,
            local_id,
            analyst_dispatched,
        } => render_triage_in_progress(slug, local_id, *analyst_dispatched),
        ClaimReceipt::ConcurrencyLimitReached { busy } => render_concurrency(busy),
        ClaimReceipt::ScheduleBlocked(blocked) => render_schedule_blocked(blocked),
        ClaimReceipt::AwaitingHuman { items } => render_awaiting_human(items),
        ClaimReceipt::NoClaimableTasks {
            slug,
            review_pending,
        } => render_no_claimable_tasks(slug, review_pending),
    }
}

fn render_claimed(
    claimed: &forge_dispatch::claim::ClaimedReceipt,
    experts: &dyn ExpertProbe,
    ctx: &ProbeContext<'_>,
) -> String {
    let diagnostic_lines = claimed
        .diagnostics
        .iter()
        .map(|diagnostic| format!("- 诊断：{diagnostic}"))
        .collect::<Vec<_>>();
    let key = format!("{}/{}", claimed.slug, claimed.local_id);
    let resumed_suffix = if claimed.resumed {
        " · 续接已中断任务"
    } else {
        ""
    };
    let expert = claimed.expert.as_deref();
    let installed = expert.is_none_or(|name| experts.is_installed(name, ctx));
    if installed {
        let expert_name = expert.unwrap_or(GENERIC_WORKER);
        let mut lines = vec![format!(
            "✓ 已领取任务：{key}（第 {} 次尝试{resumed_suffix}）",
            claimed.attempt_seq
        )];
        lines.push(format!("- 任务 ID：{}", claimed.task_id));
        lines.push(format!("- 任务键：{key}"));
        lines.push(format!("- 标题：{}", claimed.title));
        if expert.is_none() {
            lines.push(format!("- 派发子代理：{GENERIC_WORKER}（通用 worker）"));
        } else {
            lines.push(format!("- 派发子代理：{expert_name}"));
        }
        lines.push(format!("- 续接已中断任务：{}", yes_no(claimed.resumed)));
        lines.extend(diagnostic_lines);
        lines.push(next_step(&format!(
            "{}；不要把简报正文贴进主会话；本任务只派发这一次；worker 返回后只记录摘要，绝不代为调用 submit_task，然后直接结束本轮响应",
            agent_call(expert_name, &placeholder_text(brief::DispatchKind::Task, &claimed.slug, &claimed.local_id))
        )));
        lines.join("\n")
    } else {
        let expert_name = expert.unwrap_or_default();
        let mut lines = vec![format!(
            "✓ 已领取任务：{key}（第 {} 次尝试{resumed_suffix} · 指定专家未安装）",
            claimed.attempt_seq
        )];
        lines.push(format!("- 任务 ID：{}", claimed.task_id));
        lines.push(format!("- 任务键：{key}"));
        lines.push(format!("- 标题：{}", claimed.title));
        lines.push(format!("- 指定专家：{expert_name}（未在当前宿主安装）"));
        lines.push(format!("- 派发子代理：{GENERIC_WORKER}（通用 worker）"));
        lines.push(format!("- 续接已中断任务：{}", yes_no(claimed.resumed)));
        lines.extend(diagnostic_lines);
        lines.push(next_step(&format!(
            "{}；本任务只派发这一次；worker 返回后只记录摘要，绝不代为调用 submit_task，然后直接结束本轮响应",
            agent_call(GENERIC_WORKER, &placeholder_text(brief::DispatchKind::Task, &claimed.slug, &claimed.local_id))
        )));
        lines.join("\n")
    }
}

fn render_triage_required(triage: &forge_dispatch::claim::TriageRequiredReceipt) -> String {
    let key = format!("{}/{}", triage.slug, triage.local_id);
    let next = if triage.direct_triage {
        format!(
            "由主 Agent 直接复核受阻原因与任务 scope/环境条件后调用 submit_triage(slug=\"{}\", local_id=\"{}\", decision=..., report=...)（scope-mismatch 优先 expand-scope，env-blocked 直接 escalate）；不要派发子代理，也不要自行建卡",
            triage.slug, triage.local_id
        )
    } else {
        format!(
            "{}；收到报告与决策后调用 submit_triage(slug=\"{}\", local_id=\"{}\", decision=..., report=...)；不要自行建卡",
            agent_call(
                TRIAGE_ANALYST,
                &placeholder_text(brief::DispatchKind::Triage, &triage.slug, &triage.local_id)
            ),
            triage.slug,
            triage.local_id
        )
    };
    [
        format!("⚠ 需要阻塞处置：{key}"),
        format!("- 任务 ID：{}", triage.task_id),
        format!("- 任务键：{key}"),
        format!("- 受阻原因：{}", triage.blocked_reason),
        format!(
            "- 处置余量：已提交 {} / {} 次；剩余修复链深度 {}",
            triage.attempts_used, triage.attempts_limit, triage.fix_chain_remaining
        ),
        next_step(&next),
    ]
    .join("\n")
}

fn render_triage_in_progress(slug: &str, local_id: &str, analyst_dispatched: bool) -> String {
    let key = format!("{slug}/{local_id}");
    let dispatched_line = if analyst_dispatched {
        "- 已派发处置子代理：是".to_owned()
    } else {
        "- 已派发处置子代理：否".to_owned()
    };
    let wait_note = if analyst_dispatched {
        "等待已派发的 triage-analyst 返回；若它已结束却没有提交，按下面同样方式再派发一次"
    } else {
        "该受阻任务已发起处置，正在等待 submit_triage 提交决策结果"
    };
    [
        format!("⏳ 处置进行中：{key}"),
        format!("- 任务键：{key}"),
        format!("- 状态：{wait_note}"),
        dispatched_line,
        next_step(&format!(
            "{}；triage-analyst 返回报告与决策后调用 submit_triage(slug=\"{slug}\", local_id=\"{local_id}\", decision=..., report=...)；不要自行建卡",
            agent_call(
                TRIAGE_ANALYST,
                &placeholder_text(brief::DispatchKind::Triage, slug, local_id)
            )
        )),
    ]
    .join("\n")
}

fn render_concurrency(busy: &[forge_dispatch::claim::BusyTask]) -> String {
    let Some(first) = busy.first() else {
        return [
            "⏳ 达到并发上限：容器内已有任务进行中".to_owned(),
            next_step("等待执行中 worker 完成并由其自行调用 submit_task；绝不代为调用 submit_task"),
        ]
        .join("\n");
    };
    let key = format!("{}/{}", first.slug, first.local_id.as_deref().unwrap_or(""));
    let mut lines = vec![
        format!("⏳ 达到并发上限：{key} 正在进行中"),
        format!("- 任务键：{key}"),
        format!("- 已进行时长：{} 秒", first.busy_secs),
        format!("- worker 已启动：{}", yes_no(first.worker_started)),
        format!(
            "- worker 已结束却未结算：{}",
            yes_no(first.exited_without_submit)
        ),
    ];
    lines.push(next_step(&format!(
        "等待执行中 worker 完成并由其自行调用 submit_task；若「worker 已结束却未结算」为「是」，须先向用户说明并征得同意，再调用 transition_task(slug=\"{}\", local_id=\"{}\", to_status=\"interrupted\", reason=\"...\") 后重新 claim_task；绝不代为调用 submit_task",
        first.slug,
        first.local_id.as_deref().unwrap_or("")
    )));
    lines.join("\n")
}

fn render_schedule_blocked(blocked: &forge_dispatch::claim::ScheduleBlockedReceipt) -> String {
    [
        format!("✗ 编排门拒绝：容器 {} 暂不可领取", blocked.slug),
        format!("- 任务键：{}（容器）", blocked.slug),
        format!("- 原因：{}", blocked.reason),
        format!("- 原因代码：{}", blocked.reason_code),
        format!("- 当前链头：{}", blocked.current_head),
        format!("- 编排链：{}", blocked.chain.join(" → ")),
        next_step(&format!(
            "向用户如实转达编排链顺序；请先推进链头容器 {} 完成收口，或经用户同意后用 update_schedule / stop_schedule 调整编排链",
            blocked.current_head
        )),
    ]
    .join("\n")
}

fn render_awaiting_human(items: &[forge_dispatch::claim::EscalationItem]) -> String {
    let mut lines = vec!["⚠ 运行待裁决：容器存在需人工介入的事项".to_owned()];
    lines.push(format!("- 待裁决数：{}", items.len()));
    for (index, item) in items.iter().enumerate() {
        lines.push(format!(
            "- 待裁决 {}：[{}] {} — {}（{}）",
            index + 1,
            item.kind,
            item.task_key,
            item.detail,
            item.opened_at
        ));
    }
    lines.push(next_step(
        "将上述待裁决事项完整转达给用户并暂停该容器推进；待用户裁决并解除对应状态后再调用 claim_task 恢复",
    ));
    lines.join("\n")
}

fn render_no_claimable_tasks(slug: &str, review_pending: &[String]) -> String {
    let listed = if review_pending.is_empty() {
        "无".to_owned()
    } else {
        review_pending.join("、")
    };
    let mut lines = vec![
        format!("✓ 没有可领取任务：容器 {slug} 本轮执行完毕（已解除活跃会话绑定）"),
        format!("- 待复核任务：{listed}"),
        "- 收尾指引（按序执行，无需另读外部文件）：".to_owned(),
    ];
    lines.extend(brief::closing_guide_lines(slug, review_pending));
    let next = if review_pending.is_empty() {
        format!(
            "直接调用 record_impl_checkpoint(slug=\"{slug}\", mark=\"retro-done\") 完成容器收尾"
        )
    } else {
        format!(
            "从第 1 步开始派 architect、code-reviewer 与 ac-auditor 交叉评审，并对 {listed} 逐张执行 review_task_ac；全部通过且无待修卡后做复盘并调用 record_impl_checkpoint(slug=\"{slug}\", mark=\"retro-done\")",
        )
    };
    lines.push(next_step(&next));
    lines.join("\n")
}

fn yes_no(value: bool) -> &'static str {
    if value { "是" } else { "否" }
}

fn next_step(action: &str) -> String {
    format!("\n下一步：{action}")
}

fn agent_call(subagent_type: &str, prompt: &str) -> String {
    format!("Agent(type=\"{subagent_type}\", prompt=\"{prompt}\")")
}

fn placeholder_text(kind: brief::DispatchKind, slug: &str, local_id: &str) -> String {
    brief::placeholder_text(kind, slug, local_id)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use chrono::{DateTime, Utc};
    use forge_dispatch::attempts::AttemptClaimedPayload;
    use forge_dispatch::events::{EventLog, EventType, Stream};
    use forge_infra::ports::{Canonicalize, Clock, CommandRunner, EnvProbe, RunError, RunOutput};
    use forge_task::add::{AddTaskInput, add_task};

    use super::{
        ClaimTaskArgs, ExpertProbe, ProbeContext, handle_claim_task, session_context_missing,
    };
    use crate::db::BlockingDb;
    use crate::server::{ServerCtx, ServerDeps};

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

    #[test]
    fn session_context_missing_hint_mentions_codex() {
        let error = session_context_missing();
        assert_eq!(error.code, "ERR_SESSION_CONTEXT_MISSING");
        let hint = error.data["hint"].as_str().expect("hint string");
        assert!(hint.contains("codex"), "hint should mention codex: {hint}");
    }

    #[tokio::test]
    async fn handle_claim_task_persists_workspace_root_as_worktree() {
        let dir = tempfile::tempdir().expect("tempdir");
        let worktree_dir = dir.path().join("wt-alpha");
        std::fs::create_dir_all(&worktree_dir).expect("create worktree dir");
        let clock: Arc<dyn Clock> = Arc::new(FixedClock(
            DateTime::parse_from_rfc3339("2026-06-01T08:00:00Z")
                .expect("timestamp")
                .with_timezone(&Utc),
        ));
        let shared = forge_compose::open_forge_db(dir.path(), clock.as_ref()).expect("open db");
        let service = forge_spec::service::SpecService::from_shared(shared);
        let deps = ServerDeps {
            expert_probe: Arc::new(AlwaysExpert),
            probe: Arc::new(TestEnv(worktree_dir.clone())),
            canonicalize: Arc::new(PassCanonicalize),
            runner: Arc::new(NoopRunner),
            clock: Arc::clone(&clock),
        };
        let ctx = ServerCtx::new(deps, BlockingDb::new(service));
        let cwd_str = worktree_dir.to_str().expect("utf8 worktree").to_owned();
        let address = ctx.resolver.resolve(Some(&cwd_str)).expect("resolve");
        {
            let conn = ctx.task_conn.lock().expect("lock");
            add_task(
                &conn,
                clock.as_ref(),
                &AddTaskInput {
                    project_key: &address.project_key,
                    slug: "wt-claim-slug",
                    title: "Worktree 透传测试任务",
                    brief: Some("简报"),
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
        }

        let receipt = handle_claim_task(
            &ctx,
            ClaimTaskArgs {
                slug: "wt-claim-slug".to_owned(),
                session_id: Some("claude-code:wt-session".to_owned()),
                cwd: Some(cwd_str),
                project_path: None,
            },
        )
        .await
        .expect("claim_task");
        assert!(
            receipt.contains("wt-claim-slug/1.1"),
            "unexpected receipt: {receipt}"
        );

        let conn = ctx.task_conn.lock().expect("lock");
        let events = EventLog::new(&conn, clock.as_ref())
            .list_by_scope(&address.project_key, Stream::Attempt, Some("wt-claim-slug"))
            .expect("list attempt events");
        let claimed = events
            .iter()
            .find(|e| e.event_type == EventType::AttemptClaimed)
            .expect("attempt.claimed event");
        let payload: AttemptClaimedPayload =
            serde_json::from_str(&claimed.payload_json).expect("decode payload");
        assert_eq!(
            payload.worktree.as_deref(),
            Some(address.workspace_root.to_string_lossy().as_ref())
        );
    }
}
