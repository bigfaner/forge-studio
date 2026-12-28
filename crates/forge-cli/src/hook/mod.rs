//! `forge hook <入口> --agent <claude|agy|codex>`：读标准输入 JSON → 归一 → 调内核 → 按 agent 应用渲染
//! 到标准输出。任何失败路径退出码恒 0，原因写标准错误，标准输出不留半截 JSON（spec 2.5）。
//! 子命令在进程内直接装配调度域并开与 MCP 服务同一个库，不经 MCP 调用。

pub(crate) mod normalize;
pub(crate) mod render;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::{Parser, ValueEnum};
use forge_dispatch::hooks::{
    DispatchPaths, DispatchTool, MergedWorkerStartInput, PreToolUseDispatch, PreToolUseOutcome,
    WorkerStartInput, WorkerStartOutcome, WorkerStopInput, WorkerStopOutcome,
    pre_tool_use_dispatch, worker_start, worker_start_merged, worker_stop,
};

use forge_dispatch::session_identity::qualify;
use forge_dispatch::stop::{StopBlock, StopDecision, StopSession, hook_stop_with_diagnostics};
use forge_infra::forge_home::discover_forge_home;
use forge_infra::ports::{
    Clock, CommandRunner, FsCanonicalize, SystemClock, SystemProbe, SystemRunner,
};
use forge_infra::project_key::{ProjectKeyDeps, resolve_project_key};
use forge_mcp::render::{ExpertProbe, ProbeContext};
use serde_json::{Map, Value};

use crate::expert_probe::HostAgentDirProbe;
use crate::install::args::AgentArg;
use forge_agents::{
    Agent, AgentDefinition, HookOutcome, SessionParamMerge, ToolCallShape, WorkerStartAssembly,
};

use normalize::{EntryKind, NormalizedInput, SessionCtx, ToolCall};

/// dsh `worker-core` 核心段资产：任务无关恒定纪律正文（`worker-start` 原样注入）。
pub(crate) const WORKER_CORE: &str = include_str!("../../../../assets/prompts/worker-core.md");

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum EntryArg {
    #[value(name = "pre-tool-use")]
    PreToolUse,
    #[value(name = "worker-start")]
    WorkerStart,
    #[value(name = "worker-stop")]
    WorkerStop,
    #[value(name = "stop")]
    Stop,
}

impl From<EntryArg> for EntryKind {
    fn from(entry: EntryArg) -> Self {
        match entry {
            EntryArg::PreToolUse => EntryKind::PreToolUse,
            EntryArg::WorkerStart => EntryKind::WorkerStart,
            EntryArg::WorkerStop => EntryKind::WorkerStop,
            EntryArg::Stop => EntryKind::Stop,
        }
    }
}

#[derive(Debug, Parser)]
pub(crate) struct HookArgs {
    #[arg(help = "宿主事件入口：pre-tool-use / worker-start / worker-stop / stop")]
    pub(crate) entry: EntryArg,

    #[arg(
        long,
        help = "目标 agent，只接受 claude、agy 或 codex（与 install --agent 统一）"
    )]
    pub(crate) agent: AgentArg,
}

/// 调度域装配句柄：共享连接与时钟供 hook 内核切片直接调用。
pub(crate) struct Kernel {
    pub(crate) conn: forge_db::SharedConn,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) forge_home: PathBuf,
    pub(crate) expert_probe: Arc<dyn ExpertProbe>,
}

fn assemble() -> Result<Kernel, String> {
    let probe = SystemProbe;
    let forge_root =
        discover_forge_home(&probe).map_err(|error| format!("forge 根目录定位失败：{error}"))?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let conn = forge_compose::open_forge_db(&forge_root.root, clock.as_ref())
        .map_err(|error| format!("调度域开库失败：{error}"))?;
    let expert_probe: Arc<dyn ExpertProbe> = Arc::new(HostAgentDirProbe::from_env(&probe));
    Ok(Kernel {
        conn,
        clock,
        forge_home: forge_root.root,
        expert_probe,
    })
}

pub(crate) fn run(args: &HookArgs) -> std::process::ExitCode {
    let kernel = match assemble() {
        Ok(kernel) => kernel,
        Err(diagnostic) => {
            hook_stderr(&diagnostic);
            return std::process::ExitCode::SUCCESS;
        }
    };
    let mut raw = String::new();
    if std::io::stdin().read_to_string(&mut raw).is_err() {
        hook_stderr("标准输入读取失败");
        return std::process::ExitCode::SUCCESS;
    }
    match execute(args, &kernel, &raw) {
        Ok(Some(value)) => hook_stdout(&value),
        Ok(None) => {}
        Err(diagnostic) => hook_stderr(&diagnostic),
    }
    std::process::ExitCode::SUCCESS
}

#[expect(
    clippy::print_stdout,
    reason = "hook 渲染结果写标准输出是宿主契约（spec 2.5）"
)]
fn hook_stdout(value: &Value) {
    println!("{value}");
}

#[expect(
    clippy::print_stderr,
    reason = "hook 失败路径把原因写标准错误（退出码恒 0）"
)]
fn hook_stderr(diagnostic: &str) {
    eprintln!("forge hook: {diagnostic}");
}

pub(crate) fn execute(
    args: &HookArgs,
    kernel: &Kernel,
    raw: &str,
) -> Result<Option<Value>, String> {
    let entry_kind = args.entry.into();
    let agent = Agent::from(args.agent);
    let outcome = execute_outcome(args, kernel, raw)?;
    for diagnostic in &diagnostics_of(&outcome) {
        hook_stderr(diagnostic);
    }
    Ok(forge_agents::render(
        agent.definition(),
        entry_kind,
        &outcome,
    ))
}

pub(crate) fn execute_outcome(
    args: &HookArgs,
    kernel: &Kernel,
    raw: &str,
) -> Result<HookOutcome, String> {
    let entry_kind = args.entry.into();
    let agent = Agent::from(args.agent);
    let definition = agent.definition();
    let normalized = normalize::normalize(definition, entry_kind, raw)?;
    let normalized = qualify_session_ctx(executor_of(args.agent), normalized);
    Ok(match normalized {
        NormalizedInput::PreToolUse { session, call } => match call {
            ToolCall::StudioMcp { .. } => {
                pre_tool_use(definition.hook.session_params, &session, &call)
            }
            ToolCall::Dispatch { input } => {
                dispatch_call(kernel, &session, dispatch_tool(definition, input))
            }
            ToolCall::PassThrough => HookOutcome::Pass,
        },
        NormalizedInput::WorkerStart { session } => match definition.hook.worker_start {
            WorkerStartAssembly::Plain => worker_start_entry(kernel, &session),
            WorkerStartAssembly::Merged => worker_start_merged_entry(kernel, &session),
        },
        NormalizedInput::WorkerStop {
            session,
            agent_transcript_path,
            ..
        } => worker_stop_entry(kernel, &session, agent_transcript_path.as_deref()),
        NormalizedInput::Stop(input) => stop_entry(kernel, &input, definition.identity.cli_name),
    })
}

fn dispatch_tool(definition: &AgentDefinition, input: Option<Map<String, Value>>) -> DispatchTool {
    let input = input.unwrap_or_default();
    match definition.hook.input.tool_call {
        ToolCallShape::Flat { .. } => DispatchTool::Claude { input },
        ToolCallShape::Nested { .. } => DispatchTool::Agy { input },
    }
}

fn executor_of(agent: AgentArg) -> forge_dispatch::session_identity::Agent {
    match agent {
        AgentArg::Claude => forge_dispatch::session_identity::Agent::ClaudeCode,
        AgentArg::Antigravity => forge_dispatch::session_identity::Agent::Agy,
        AgentArg::Codex => forge_dispatch::session_identity::Agent::Codex,
    }
}

fn qualify_session_ctx(
    executor: forge_dispatch::session_identity::Agent,
    normalized: NormalizedInput,
) -> NormalizedInput {
    match normalized {
        NormalizedInput::PreToolUse { session, call } => NormalizedInput::PreToolUse {
            session: qualify_session(executor, session),
            call,
        },
        NormalizedInput::WorkerStart { session } => NormalizedInput::WorkerStart {
            session: qualify_session(executor, session),
        },
        NormalizedInput::WorkerStop {
            session,
            stop_hook_active,
            agent_transcript_path,
        } => NormalizedInput::WorkerStop {
            session: qualify_session(executor, session),
            stop_hook_active,
            agent_transcript_path,
        },
        NormalizedInput::Stop(mut input) => {
            input.session = qualify_session(executor, input.session);
            NormalizedInput::Stop(input)
        }
    }
}

fn qualify_session(
    executor: forge_dispatch::session_identity::Agent,
    mut session: SessionCtx,
) -> SessionCtx {
    if let Some(id) = session.session_id.take() {
        session.session_id = Some(qualify(executor, &id));
    }
    if let Some(root) = session.root_session_id.take() {
        session.root_session_id = Some(qualify(executor, &root));
    }
    session
}

fn diagnostics_of(outcome: &HookOutcome) -> Vec<String> {
    match outcome {
        HookOutcome::Diagnostics(lines) => lines.clone(),
        HookOutcome::Deny(reason) => vec![format!("deny: {reason}")],
        _ => Vec::new(),
    }
}

/// cwd 派生寻址上下文：项目键（worktree 折叠）+ 项目检出根 + forge 根。
/// 解析失败返回 `None`（跨目录派发改原样放行 + stderr 诊断，spec 3.7）。
fn dispatch_paths(cwd: Option<&str>, forge_home: &Path) -> Option<DispatchPaths> {
    let cwd = cwd?;
    let runner = SystemRunner;
    let canonicalize = FsCanonicalize;
    let deps = ProjectKeyDeps {
        canonicalize: &canonicalize,
        runner: &runner,
    };
    let resolution = resolve_project_key(&PathBuf::from(cwd), &deps).ok()?;
    let project_root = resolution.main_root.unwrap_or_else(|| PathBuf::from(cwd));
    Some(DispatchPaths {
        project_key: resolution.key,
        project_root,
        forge_home: forge_home.to_path_buf(),
    })
}

/// `<resume>` 段效度域：项目检出根的 HEAD commit（fail-soft 空串 → 历史进度一律视为过期）。
fn validity_domain(project_root: &Path) -> String {
    match SystemRunner.run("git", &["rev-parse", "HEAD"], Some(project_root)) {
        Ok(output) if output.code == 0 => output.stdout.trim().to_owned(),
        _ => String::new(),
    }
}

fn dispatch_call(kernel: &Kernel, session: &SessionCtx, tool: DispatchTool) -> HookOutcome {
    let Some(paths) = dispatch_paths(session.cwd.as_deref(), &kernel.forge_home) else {
        hook_stderr("pre-tool-use：cwd 缺失或不可达，派发调用原样放行（spec 3.7 跨目录限制）");
        return HookOutcome::Pass;
    };
    let validity = validity_domain(&paths.project_root);
    let Ok(guard) = kernel.conn.lock() else {
        return HookOutcome::Diagnostics(vec!["连接锁中毒，放行".to_owned()]);
    };
    let input = PreToolUseDispatch {
        session_id: session.session_id.as_deref().unwrap_or_default(),
        from_main_session: !session.is_worker,
        paths: &paths,
        validity_domain: &validity,
        tool,
    };
    match pre_tool_use_dispatch(&guard, kernel.clock.as_ref(), &input) {
        Ok(PreToolUseOutcome::Rewrite(updated)) => {
            HookOutcome::RewriteInput(Value::Object(updated))
        }
        Ok(PreToolUseOutcome::Deny(reason)) => HookOutcome::Deny(reason),
        Ok(PreToolUseOutcome::Pass) => HookOutcome::Pass,
        Err(error) => {
            HookOutcome::Diagnostics(vec![format!("pre-tool-use 内核失败，原样放行：{error}")])
        }
    }
}

fn worker_start_entry(kernel: &Kernel, session: &SessionCtx) -> HookOutcome {
    if !session.is_worker {
        return HookOutcome::Pass;
    }
    let Some(raw_session_id) = session.session_id.as_deref() else {
        return HookOutcome::Pass;
    };
    let session_id = worker_session_id(session).unwrap_or(raw_session_id);
    let Some(agent_id) = session
        .agent_id
        .as_deref()
        .or(session.session_id.as_deref())
    else {
        return HookOutcome::Pass;
    };
    let Ok(guard) = kernel.conn.lock() else {
        return HookOutcome::Diagnostics(vec!["连接锁中毒，放行".to_owned()]);
    };
    let input = WorkerStartInput {
        session_id,
        agent_id,
        agent_type: session.agent_type.as_deref(),
        worker_core: WORKER_CORE,
    };
    match worker_start(&guard, kernel.clock.as_ref(), &input) {
        Ok(WorkerStartOutcome {
            inject: Some(text),
            diagnostics: _,
        }) => HookOutcome::Inject(text),
        Ok(WorkerStartOutcome {
            inject: None,
            diagnostics,
        }) if diagnostics.is_empty() => HookOutcome::Pass,
        Ok(WorkerStartOutcome {
            inject: None,
            diagnostics,
        }) => HookOutcome::Diagnostics(diagnostics),
        Err(error) => {
            HookOutcome::Diagnostics(vec![format!("worker-start 内核失败，放行：{error}")])
        }
    }
}

fn worker_start_merged_entry(kernel: &Kernel, session: &SessionCtx) -> HookOutcome {
    if !session.is_worker {
        return HookOutcome::Pass;
    }
    let Some(session_id) = session.session_id.as_deref() else {
        return HookOutcome::Pass;
    };
    let Some(agent_id) = session.agent_id.as_deref() else {
        return HookOutcome::Pass;
    };
    let paths = dispatch_paths(session.cwd.as_deref(), &kernel.forge_home);
    let validity = paths
        .as_ref()
        .map_or_default(|resolved| validity_domain(&resolved.project_root));
    let Ok(guard) = kernel.conn.lock() else {
        return HookOutcome::Diagnostics(vec!["连接锁中毒，放行".to_owned()]);
    };
    let input = MergedWorkerStartInput {
        session_id,
        agent_id,
        agent_type: session.agent_type.as_deref(),
        worker_core: WORKER_CORE,
        paths: paths.as_ref(),
        validity_domain: &validity,
    };
    match worker_start_merged(&guard, kernel.clock.as_ref(), &input) {
        Ok(WorkerStartOutcome {
            inject: Some(text),
            diagnostics: _,
        }) => HookOutcome::Inject(text),
        Ok(WorkerStartOutcome {
            inject: None,
            diagnostics,
        }) if diagnostics.is_empty() => HookOutcome::Pass,
        Ok(WorkerStartOutcome {
            inject: None,
            diagnostics,
        }) => HookOutcome::Diagnostics(diagnostics),
        Err(error) => {
            HookOutcome::Diagnostics(vec![format!("worker-start 内核失败，放行：{error}")])
        }
    }
}

fn worker_stop_entry(
    kernel: &Kernel,
    session: &SessionCtx,
    transcript_path: Option<&str>,
) -> HookOutcome {
    let Some(session_id) = session.session_id.as_deref() else {
        return HookOutcome::Pass;
    };
    let Some(agent_id) = session
        .agent_id
        .as_deref()
        .or(session.session_id.as_deref())
    else {
        return HookOutcome::Pass;
    };
    let paths = dispatch_paths(session.cwd.as_deref(), &kernel.forge_home);
    let Ok(guard) = kernel.conn.lock() else {
        return HookOutcome::Diagnostics(vec!["连接锁中毒，放行".to_owned()]);
    };
    let input = WorkerStopInput {
        session_id,
        agent_id,
        paths: paths.as_ref(),
        transcript_path,
    };
    match worker_stop(&guard, kernel.clock.as_ref(), &input) {
        Ok(WorkerStopOutcome::Block(reason)) => HookOutcome::StopReason(reason),
        Ok(WorkerStopOutcome::Diagnostics(lines)) => HookOutcome::Diagnostics(lines),
        Ok(WorkerStopOutcome::Pass) => HookOutcome::Pass,
        Err(error) => {
            HookOutcome::Diagnostics(vec![format!("worker-stop 内核失败，放行：{error}")])
        }
    }
}

/// Antigravity agent 应用强制结束续接的 `terminationReason`（spec 2.5：只写诊断不改判定）。
const MAX_FORCED_INVOCATIONS: &str = "MAX_FORCED_INVOCATIONS";

#[expect(
    clippy::print_stderr,
    reason = "spec 2.5：stop 的续接标记与宿主强制结束写 stderr 诊断行供排查"
)]
fn stop_entry(kernel: &Kernel, input: &normalize::StopInput, label: &'static str) -> HookOutcome {
    let mut marks = Vec::new();
    if let Some(active) = input.stop_hook_active {
        marks.push(format!("stop_hook_active={active}"));
    }
    if let Some(active) = input.continuation_active {
        marks.push(format!("continuationActive={active}"));
    }
    if let Some(num) = input.execution_num {
        marks.push(format!("executionNum={num}"));
    }
    if let Some(reason) = &input.termination_reason {
        marks.push(format!("terminationReason={reason}"));
    }
    if !marks.is_empty() {
        eprintln!("forge hook stop: {}", marks.join(" "));
    }
    let session = &input.session;
    let Some(session_id) = session.session_id.as_deref() else {
        return HookOutcome::Pass;
    };
    if input.termination_reason.as_deref() == Some(MAX_FORCED_INVOCATIONS) {
        eprintln!(
            "forge hook stop: terminationReason={MAX_FORCED_INVOCATIONS}（宿主强制结束续接，不改变判定、不落事件）"
        );
    }
    let Ok(mut guard) = kernel.conn.lock() else {
        return HookOutcome::Diagnostics(vec!["连接锁中毒，放行".to_owned()]);
    };
    let session_id = if session.is_worker {
        worker_session_id(session).unwrap_or(session_id)
    } else {
        session_id
    };
    let agent_id = session
        .agent_id
        .as_deref()
        .or(session.session_id.as_deref())
        .unwrap_or(session_id);
    let paths = dispatch_paths(session.cwd.as_deref(), &kernel.forge_home);
    let session_input = StopSession {
        session_id,
        agent_id,
        agent: label,
        is_worker: session.is_worker,
        paths: paths.as_ref(),
        transcript_path: input.transcript_path.as_deref(),
    };
    match hook_stop_with_diagnostics(&mut guard, kernel.clock.as_ref(), &session_input) {
        Ok(outcome) => {
            for diagnostic in &outcome.diagnostics {
                hook_stderr(diagnostic);
            }
            match outcome.decision {
                StopDecision::Block(StopBlock::Receipt(receipt)) => {
                    let project_root = paths
                        .as_ref()
                        .map(|resolved| resolved.project_root.clone())
                        .or_else(|| session.cwd.as_deref().map(PathBuf::from));
                    let probe_ctx = ProbeContext {
                        session_id,
                        project_root: project_root.as_deref(),
                    };
                    render::stop_reason(&receipt, kernel.expert_probe.as_ref(), &probe_ctx)
                }
                StopDecision::Block(StopBlock::Text(reason)) => HookOutcome::StopReason(reason),
                StopDecision::Allow => HookOutcome::Pass,
            }
        }
        Err(error) => HookOutcome::Diagnostics(vec![format!("stop 内核失败，放行：{error}")]),
    }
}

/// worker 会话（Antigravity 子代理）的容器对账会话号：用 agent 应用根会话号反查活跃绑定，
/// 子代理标识仍用其自身会话号（与 Claude 的 `session_id` + `agent_id` 模型对齐）。
fn worker_session_id(session: &SessionCtx) -> Option<&str> {
    session
        .root_session_id
        .as_deref()
        .or(session.session_id.as_deref())
}

/// `pre-tool-use` 的 MCP 支路：拦 Studio MCP 工具时并入会话参数后放行——零查库、
/// 零绑定、不承载业务判定（design §3.0 节点①）；派发支路走 `dispatch_call`。
fn pre_tool_use(merge: SessionParamMerge, session: &SessionCtx, call: &ToolCall) -> HookOutcome {
    let ToolCall::StudioMcp {
        tool_name: _,
        input,
    } = call
    else {
        return HookOutcome::Pass;
    };
    let session_params = session_params(session);
    if session_params.is_empty() {
        return HookOutcome::Pass;
    }
    match merge {
        SessionParamMerge::IntoInput => {
            let Some(input) = input.clone() else {
                return HookOutcome::Pass;
            };
            let mut updated = input;
            for (key, value) in &session_params {
                updated.insert(key.clone(), value.clone());
            }
            HookOutcome::RewriteInput(Value::Object(updated))
        }
        SessionParamMerge::ReplaceInput => HookOutcome::RewriteInput(Value::Object(session_params)),
    }
}

/// 并入的会话参数：带前缀会话号、工作目录（覆盖模型自填的同名值），子代理另带标识与类型。
fn session_params(session: &SessionCtx) -> Map<String, Value> {
    let mut params = Map::new();
    if let Some(session_id) = session.session_id.as_ref() {
        params.insert("session_id".to_owned(), Value::String(session_id.clone()));
    }
    if let Some(cwd) = session.cwd.as_ref() {
        params.insert("cwd".to_owned(), Value::String(cwd.clone()));
    }
    if let Some(agent_id) = session.agent_id.as_ref() {
        params.insert("agent_id".to_owned(), Value::String(agent_id.clone()));
    }
    if let Some(agent_type) = session.agent_type.as_ref() {
        params.insert("agent_type".to_owned(), Value::String(agent_type.clone()));
    }
    params
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{Agent, AgentArg, HookOutcome, ToolCall, session_params};
    use crate::hook::normalize::SessionCtx;

    fn session() -> SessionCtx {
        SessionCtx {
            session_id: Some("claude-code:sess-1".to_owned()),
            root_session_id: None,
            cwd: Some("Z:/proj".to_owned()),
            agent_id: None,
            agent_type: None,
            is_worker: false,
        }
    }

    fn map(value: &Value) -> serde_json::Map<String, Value> {
        value.as_object().expect("对象").clone()
    }

    #[test]
    fn claude_mcp_merge_overrides_self_filled_and_keeps_other_fields() {
        let subagent = SessionCtx {
            agent_id: Some("agent-9".to_owned()),
            agent_type: Some("forge-worker".to_owned()),
            ..session()
        };
        let merged = super::pre_tool_use(
            Agent::ClaudeCode.definition().hook.session_params,
            &subagent,
            &ToolCall::StudioMcp {
                tool_name: "mcp__forge__claim_task".to_owned(),
                input: Some(map(&json!({
                    "slug": "demo",
                    "session_id": "self-filled",
                    "cwd": "self-filled",
                }))),
            },
        );
        let HookOutcome::RewriteInput(Value::Object(updated)) = merged else {
            panic!("应产出 RewriteInput");
        };
        assert_eq!(updated["session_id"], "claude-code:sess-1");
        assert_eq!(updated["cwd"], "Z:/proj");
        assert_eq!(updated["agent_id"], "agent-9");
        assert_eq!(updated["agent_type"], "forge-worker");
        assert_eq!(updated["slug"], "demo", "未改字段应保留");
    }

    #[test]
    fn agy_mcp_merge_overwrite_carries_only_session_params() {
        let merged = super::pre_tool_use(
            Agent::Antigravity.definition().hook.session_params,
            &session(),
            &ToolCall::StudioMcp {
                tool_name: "task_stats".to_owned(),
                input: Some(map(&json!({ "slug": "demo" }))),
            },
        );
        let HookOutcome::RewriteInput(overwrite) = merged else {
            panic!("应产出 RewriteInput");
        };
        assert_eq!(
            overwrite,
            json!({ "session_id": "claude-code:sess-1", "cwd": "Z:/proj" })
        );
    }

    #[test]
    fn dispatch_and_foreign_calls_pass_through_without_session_params() {
        let outcome = super::pre_tool_use(
            Agent::ClaudeCode.definition().hook.session_params,
            &session(),
            &ToolCall::Dispatch { input: None },
        );
        assert_eq!(outcome, HookOutcome::Pass);
        let outcome = super::pre_tool_use(
            Agent::Antigravity.definition().hook.session_params,
            &session(),
            &ToolCall::PassThrough,
        );
        assert_eq!(outcome, HookOutcome::Pass);
    }

    #[test]
    fn mcp_call_without_tool_input_object_passes_through() {
        let outcome = super::pre_tool_use(
            Agent::ClaudeCode.definition().hook.session_params,
            &session(),
            &ToolCall::StudioMcp {
                tool_name: "mcp__forge__claim_task".to_owned(),
                input: None,
            },
        );
        assert_eq!(outcome, HookOutcome::Pass);
    }

    #[test]
    fn session_params_skip_absent_fields() {
        let empty = session_params(&SessionCtx {
            session_id: None,
            root_session_id: None,
            cwd: None,
            agent_id: None,
            agent_type: None,
            is_worker: false,
        });
        assert!(empty.is_empty(), "无会话参数并入时不改写：{empty:?}");
        let params = session_params(&session());
        assert_eq!(
            params,
            map(&json!({ "session_id": "claude-code:sess-1", "cwd": "Z:/proj" }))
        );
    }

    #[test]
    fn worker_core_asset_is_constant_and_placeholder_free() {
        let text = super::WORKER_CORE;
        assert!(text.contains("## 核心纪律"), "{text}");
        assert!(text.contains("submit_task"), "{text}");
        assert!(text.contains("blocked"), "{text}");
        assert!(text.contains("AC 逐项核查不变量"), "{text}");
        assert!(
            text.contains("先读任务简报，再读其 CONVENTIONS 上下文指向的工作区约定小节"),
            "{text}"
        );
        assert!(
            text.contains("首次调用 submit_task 前必须先加载 submit-task 技能"),
            "{text}"
        );
        assert!(
            text.contains("只复跑失败项：质量门由多项组成且输出列出失败项时"),
            "{text}"
        );
        assert!(
            text.contains("验收条件字面与实测不符时，该条标 unmet 或以 blocked 上呈"),
            "{text}"
        );
        assert!(!text.contains("按需加载"), "{text}");
        assert!(!text.contains('{'), "零花括号占位变量");
        assert!(!text.contains("TASK_KEY: "), "不含任务键实值");
        assert!(!text.contains("质量门禁"), "不按复杂度选门禁");
        assert!(text.chars().count() < 10_000, "远低于一万字符上限");
    }

    #[test]
    fn hook_args_help_lists_codex_and_parses_codex_agent() {
        use clap::{CommandFactory, Parser};

        let parsed = super::HookArgs::try_parse_from(["hook", "pre-tool-use", "--agent", "codex"])
            .expect("--agent codex 应解析成功");
        assert_eq!(parsed.agent, AgentArg::Codex);

        let help = super::HookArgs::command().render_help().to_string();
        assert!(help.contains("codex"), "help 应列出 codex：{help}");
    }

    #[test]
    fn codex_enum_arms_are_closed_in_hook_mod() {
        assert_eq!(Agent::Codex.definition().identity.cli_name, "codex");
        let codex_session = SessionCtx {
            session_id: Some("codex:thread-1".to_owned()),
            root_session_id: None,
            cwd: Some("Z:/proj".to_owned()),
            agent_id: None,
            agent_type: None,
            is_worker: false,
        };
        let outcome = super::pre_tool_use(
            Agent::Codex.definition().hook.session_params,
            &codex_session,
            &ToolCall::StudioMcp {
                tool_name: "mcp__forge__claim_task".to_owned(),
                input: Some(map(&json!({ "slug": "demo", "session_id": "forged" }))),
            },
        );
        let HookOutcome::RewriteInput(Value::Object(updated)) = outcome else {
            panic!("应产出 RewriteInput");
        };
        assert_eq!(updated["session_id"], "codex:thread-1");
        assert_eq!(updated["cwd"], "Z:/proj");
        assert_eq!(updated["slug"], "demo");
    }
}
