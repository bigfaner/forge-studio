//! `forge hook <入口> --agent <claude|agy>`：读标准输入 JSON → 归一 → 调内核 → 按宿主渲染
//! 到标准输出。任何失败路径退出码恒 0，原因写标准错误，标准输出不留半截 JSON（spec 2.5）。
//! 子命令在进程内直接装配调度域并开与 MCP 服务同一个库，不经 MCP 调用。

pub(crate) mod agent;
pub(crate) mod normalize;
pub(crate) mod render;

use std::io::Read;
use std::sync::Arc;

use clap::{Parser, ValueEnum};
use forge_infra::forge_home::discover_forge_home;
use forge_infra::ports::{FsCanonicalize, SystemClock, SystemProbe, SystemRunner as McpRunner};
use forge_mcp::db::BlockingDb;
use forge_mcp::server::{ServerDeps, open_service};
use forge_mcp::tools::claim_tools::{ExpertProbe, HostAgentDirProbe};
use serde_json::{Map, Value};

use crate::install::args::Agent;

use normalize::{EntryKind, NormalizedInput, ToolCall};
use render::HookOutcome;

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
        help = "目标 agent，只接受 claude 或 agy（与 install --agent 统一）"
    )]
    pub(crate) agent: Agent,
}

/// 调度域装配句柄：连接与内核写入路径归 hook 内核切片（worker/stop/派发支路）使用。
#[expect(
    dead_code,
    reason = "hook 内核切片接线前，装配产物暂无生产读取方，先行落位"
)]
pub(crate) struct Kernel {
    db: BlockingDb,
    expert_probe: Arc<dyn ExpertProbe>,
}

fn assemble() -> Result<Kernel, String> {
    let deps = ServerDeps {
        probe: Arc::new(SystemProbe),
        canonicalize: Arc::new(FsCanonicalize),
        runner: Arc::new(McpRunner),
        clock: Arc::new(SystemClock),
    };
    discover_forge_home(&SystemProbe).map_err(|error| format!("forge 根目录定位失败：{error}"))?;
    let service = open_service(&deps).map_err(|error| format!("调度域开库失败：{error}"))?;
    Ok(Kernel {
        db: BlockingDb::new(service),
        expert_probe: Arc::new(HostAgentDirProbe::from_env(&SystemProbe)),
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

fn execute(args: &HookArgs, kernel: &Kernel, raw: &str) -> Result<Option<Value>, String> {
    let entry_kind = args.entry.into();
    let normalized = normalize::normalize(entry_kind, args.agent, raw)?;
    let outcome = match normalized {
        NormalizedInput::PreToolUse { session, call } => pre_tool_use(args.agent, &session, &call),
        NormalizedInput::WorkerStart { .. } | NormalizedInput::WorkerStop { .. } => {
            worker_lifecycle_seam(kernel)
        }
        NormalizedInput::Stop(input) => stop_seam(input),
    };
    Ok(render::render(args.agent, entry_kind, &outcome))
}

/// 调度域内核接线前的放行缝：worker-start / worker-stop 的判定（尝试匹配、纪律注入、
/// 只拦一次）由内核切片承载，接线前一律放行。
fn worker_lifecycle_seam(_kernel: &Kernel) -> HookOutcome {
    HookOutcome::Pass
}

/// `hook stop` 的放行缝：活跃绑定检查与步进内核由内核切片承载，接线前一律放行；
/// 续接标记只作诊断写标准错误（spec 2.5），不影响判定。
#[expect(
    clippy::print_stderr,
    reason = "spec 2.5：stop 的续接标记写 stderr 诊断行供排查"
)]
fn stop_seam(input: normalize::StopInput) -> HookOutcome {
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
    if let Some(reason) = input.termination_reason {
        marks.push(format!("terminationReason={reason}"));
    }
    if !marks.is_empty() {
        eprintln!("forge hook stop: {}", marks.join(" "));
    }
    HookOutcome::Pass
}

/// `pre-tool-use` 的 MCP 支路：拦 Studio MCP 工具时并入会话参数后放行——零查库、
/// 零绑定、不承载业务判定（design §3.0 节点①）；派发工具支路（严格四重校验与首条
/// prompt 改写）由内核切片承载，接线前原样放行。
fn pre_tool_use(agent: Agent, session: &normalize::SessionCtx, call: &ToolCall) -> HookOutcome {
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
    match agent {
        Agent::Claude => {
            let Some(input) = input.clone() else {
                return HookOutcome::Pass;
            };
            let mut updated = input;
            for (key, value) in &session_params {
                updated.insert(key.clone(), value.clone());
            }
            HookOutcome::RewriteInput(Value::Object(updated))
        }
        Agent::Antigravity => HookOutcome::RewriteInput(Value::Object(session_params)),
    }
}

/// 并入的会话参数：带前缀会话号、工作目录（覆盖模型自填的同名值），子代理另带标识与类型。
fn session_params(session: &normalize::SessionCtx) -> Map<String, Value> {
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

    use super::{Agent, HookOutcome, ToolCall, session_params};
    use crate::hook::normalize::SessionCtx;

    fn session() -> SessionCtx {
        SessionCtx {
            session_id: Some("claude-code:sess-1".to_owned()),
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
            Agent::Claude,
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
            Agent::Antigravity,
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
            Agent::Claude,
            &session(),
            &ToolCall::DispatchClaude { input: None },
        );
        assert_eq!(outcome, HookOutcome::Pass);
        let outcome = super::pre_tool_use(Agent::Antigravity, &session(), &ToolCall::PassThrough);
        assert_eq!(outcome, HookOutcome::Pass);
    }

    #[test]
    fn mcp_call_without_tool_input_object_passes_through() {
        let outcome = super::pre_tool_use(
            Agent::Claude,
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
}
