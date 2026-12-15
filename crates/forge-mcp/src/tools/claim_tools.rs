//! `claim_task` 工具与单源领取回执渲染（design §1/§6）：`forge hook stop` 拦停时复用
//! 同一份 `render_claim_receipt`，回执为纯文本三段（首行结论 / `- 标签：值` /
//! `下一步：`），零简报正文、不夹 JSON、不解释派发伪代码与 hook。
//!
//! 专家存在性由装配层探针注入（`ServerCtx` 持 `ExpertProbe`），本域不读宿主目录。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_dispatch::brief::{self, GENERIC_WORKER, TRIAGE_ANALYST};
use forge_dispatch::claim::{ClaimReceipt, ClaimStepInput};
use forge_infra::ports::EnvProbe;
use rmcp::handler::server::router::tool::ToolRoute;
use rmcp::schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

use crate::errors::ForgeMcpError;
use crate::server::{ForgeServer, ServerCtx};
use crate::tools::spec_tools::{ctx_route, dyn_tool_route};
use crate::tools::task_db_call;

pub const CLAIM_TOOL_NAMES: [&str; 2] = ["claim_task", "stop_task_loop"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeHost {
    ClaudeCode,
    Antigravity,
    Codex,
}

impl ProbeHost {
    #[must_use]
    pub fn from_session_id(session_id: &str) -> Option<Self> {
        if session_id.starts_with("claude-code:") {
            Some(Self::ClaudeCode)
        } else if session_id.starts_with("agy:") {
            Some(Self::Antigravity)
        } else if session_id.starts_with("codex:") {
            Some(Self::Codex)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ProbeContext<'a> {
    pub session_id: &'a str,
    pub project_root: Option<&'a Path>,
}

/// 宿主专家存在性探针：装配层注入，替代实现只在测试侧组合根装配。
pub trait ExpertProbe: Send + Sync {
    fn is_installed(&self, expert: &str, ctx: &ProbeContext<'_>) -> bool;
}

/// 生产探针：按调用方宿主前缀与项目根动态探测项目级与用户级 agents 目录。
#[derive(Debug, Clone)]
pub struct HostAgentDirProbe {
    home_root: Option<PathBuf>,
}

impl HostAgentDirProbe {
    #[must_use]
    pub fn from_env(probe: &dyn EnvProbe) -> Self {
        let home_root = probe
            .env_var("USERPROFILE")
            .filter(|home| !home.is_empty())
            .or_else(|| probe.env_var("HOME").filter(|home| !home.is_empty()))
            .map(PathBuf::from);
        Self { home_root }
    }

    #[must_use]
    pub fn with_home_root(home_root: Option<PathBuf>) -> Self {
        Self { home_root }
    }
}

impl ExpertProbe for HostAgentDirProbe {
    fn is_installed(&self, expert: &str, ctx: &ProbeContext<'_>) -> bool {
        let Some(host) = ProbeHost::from_session_id(ctx.session_id) else {
            return false;
        };
        if let Some(project_root) = ctx.project_root {
            let project_dir = project_agents_dir(host, project_root);
            if is_expert_file_installed(host, &project_dir, expert) {
                return true;
            }
        }
        let Some(home_root) = self.home_root.as_deref() else {
            return false;
        };
        let user_dir = user_agents_dir(host, home_root);
        is_expert_file_installed(host, &user_dir, expert)
    }
}

fn project_agents_dir(host: ProbeHost, project_root: &Path) -> PathBuf {
    match host {
        ProbeHost::ClaudeCode => project_root.join(".claude").join("agents"),
        ProbeHost::Antigravity => project_root.join(".agents").join("agents"),
        ProbeHost::Codex => project_root.join(".codex").join("agents"),
    }
}

fn user_agents_dir(host: ProbeHost, home_root: &Path) -> PathBuf {
    match host {
        ProbeHost::ClaudeCode => home_root.join(".claude").join("agents"),
        ProbeHost::Antigravity => home_root.join(".gemini").join("config").join("agents"),
        ProbeHost::Codex => home_root.join(".codex").join("agents"),
    }
}

fn is_expert_file_installed(host: ProbeHost, agents_dir: &Path, expert: &str) -> bool {
    let definition = match host {
        ProbeHost::ClaudeCode => agents_dir.join(format!("{expert}.md")),
        ProbeHost::Antigravity => agents_dir.join(expert).join("agent.md"),
        ProbeHost::Codex => agents_dir.join(format!("{expert}.toml")),
    };
    std::fs::metadata(&definition).is_ok_and(|meta| meta.is_file())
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
    [
        format!("⚠ 需要阻塞处置：{key}"),
        format!("- 任务 ID：{}", triage.task_id),
        format!("- 任务键：{key}"),
        format!("- 受阻原因：{}", triage.blocked_reason),
        format!(
            "- 处置余量：已提交 {} / {} 次；剩余修复链深度 {}",
            triage.attempts_used, triage.attempts_limit, triage.fix_chain_remaining
        ),
        next_step(&format!(
            "{}；收到报告与决策后调用 submit_triage(slug=\"{}\", local_id=\"{}\", decision=..., report=...)；不要自行建卡",
            agent_call(
                TRIAGE_ANALYST,
                &placeholder_text(brief::DispatchKind::Triage, &triage.slug, &triage.local_id)
            ),
            triage.slug,
            triage.local_id
        )),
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
            "从第 1 步开始派 architect-reviewer、code-reviewer 与 ac-auditor 交叉评审，并对 {listed} 逐张执行 review_task_ac；全部通过且无待修卡后做复盘并调用 record_impl_checkpoint(slug=\"{slug}\", mark=\"retro-done\")",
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
    use std::fs;

    use tempfile::tempdir;

    use super::{ExpertProbe, HostAgentDirProbe, ProbeContext, ProbeHost, session_context_missing};

    #[test]
    fn probe_host_parses_known_session_id_prefixes() {
        assert_eq!(
            ProbeHost::from_session_id("claude-code:abc"),
            Some(ProbeHost::ClaudeCode)
        );
        assert_eq!(
            ProbeHost::from_session_id("agy:xyz"),
            Some(ProbeHost::Antigravity)
        );
        assert_eq!(
            ProbeHost::from_session_id("codex:thread-1"),
            Some(ProbeHost::Codex)
        );
        assert_eq!(ProbeHost::from_session_id("unknown:1"), None);
        assert_eq!(ProbeHost::from_session_id("codex"), None);
        assert_eq!(ProbeHost::from_session_id(""), None);
    }

    #[test]
    fn host_agent_dir_probe_checks_project_and_user_dirs_across_all_hosts() {
        let home = tempdir().expect("home tempdir");
        let project = tempdir().expect("project tempdir");
        let probe = HostAgentDirProbe::with_home_root(Some(home.path().to_path_buf()));

        let claude_user = home.path().join(".claude").join("agents");
        fs::create_dir_all(&claude_user).expect("mkdir claude user");
        fs::write(claude_user.join("user-expert.md"), "md").expect("write claude user");

        let agy_project = project
            .path()
            .join(".agents")
            .join("agents")
            .join("agy-expert");
        fs::create_dir_all(&agy_project).expect("mkdir agy project");
        fs::write(agy_project.join("agent.md"), "md").expect("write agy project");

        let codex_user = home.path().join(".codex").join("agents");
        fs::create_dir_all(&codex_user).expect("mkdir codex user");
        fs::write(codex_user.join("codex-user.toml"), "toml").expect("write codex user");

        let codex_project = project.path().join(".codex").join("agents");
        fs::create_dir_all(&codex_project).expect("mkdir codex project");
        fs::write(codex_project.join("codex-proj.toml"), "toml").expect("write codex project");

        let claude_ctx = ProbeContext {
            session_id: "claude-code:s1",
            project_root: Some(project.path()),
        };
        assert!(probe.is_installed("user-expert", &claude_ctx));
        assert!(!probe.is_installed("codex-user", &claude_ctx));

        let agy_ctx = ProbeContext {
            session_id: "agy:s2",
            project_root: Some(project.path()),
        };
        assert!(probe.is_installed("agy-expert", &agy_ctx));
        assert!(!probe.is_installed("user-expert", &agy_ctx));

        let codex_ctx = ProbeContext {
            session_id: "codex:s3",
            project_root: Some(project.path()),
        };
        assert!(probe.is_installed("codex-user", &codex_ctx));
        assert!(probe.is_installed("codex-proj", &codex_ctx));
        assert!(!probe.is_installed("user-expert", &codex_ctx));

        let unknown_ctx = ProbeContext {
            session_id: "other:s4",
            project_root: Some(project.path()),
        };
        assert!(!probe.is_installed("codex-proj", &unknown_ctx));
    }

    #[test]
    fn host_agent_dir_probe_requires_regular_file_and_handles_missing_roots() {
        let project = tempdir().expect("project tempdir");
        let dir_as_expert = project
            .path()
            .join(".codex")
            .join("agents")
            .join("dir-only.toml");
        fs::create_dir_all(&dir_as_expert).expect("mkdir dir_as_expert");

        let probe = HostAgentDirProbe::with_home_root(None);
        let ctx = ProbeContext {
            session_id: "codex:s1",
            project_root: Some(project.path()),
        };
        assert!(!probe.is_installed("dir-only", &ctx));
        assert!(!probe.is_installed(
            "missing",
            &ProbeContext {
                session_id: "codex:s1",
                project_root: None,
            }
        ));
    }

    #[test]
    fn session_context_missing_hint_mentions_codex() {
        let error = session_context_missing();
        assert_eq!(error.code, "ERR_SESSION_CONTEXT_MISSING");
        let hint = error.data["hint"].as_str().expect("hint string");
        assert!(hint.contains("codex"), "hint should mention codex: {hint}");
    }
}
