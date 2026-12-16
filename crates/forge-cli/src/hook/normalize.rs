//! 宿主 hook 输入归一（无判定）：把 Claude Code / Antigravity / Codex 的事件 JSON 映射为
//! 宿主无关的入口输入结构；Claude Code / Antigravity 缺失字段容错为 `None`，Codex 校验必填
//! 字段并收敛至 `NormalizeError`。

use std::fmt;

use serde_json::Value;

use forge_agents::Agent;

use super::agent::prefixed_session_id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NormalizeError {
    InvalidJson(String),
    RootNotObject,
    MissingField {
        entry: EntryKind,
        field: &'static str,
    },
}

impl fmt::Display for NormalizeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(error) => write!(f, "标准输入不是合法 JSON：{error}"),
            Self::RootNotObject => write!(f, "标准输入 JSON 顶层必须是对象"),
            Self::MissingField { entry, field } => {
                write!(f, "Codex {} 缺少必填字段：{field}", entry.as_str())
            }
        }
    }
}

impl std::error::Error for NormalizeError {}

impl From<NormalizeError> for String {
    fn from(error: NormalizeError) -> Self {
        error.to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EntryKind {
    PreToolUse,
    WorkerStart,
    WorkerStop,
    Stop,
}

impl EntryKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::PreToolUse => "pre-tool-use",
            Self::WorkerStart => "worker-start",
            Self::WorkerStop => "worker-stop",
            Self::Stop => "stop",
        }
    }
}

/// 带前缀会话号与子代理标识（`session_id` 已按 `--agent` 映射前缀）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionCtx {
    pub session_id: Option<String>,
    /// worker 会话的宿主根会话号（Antigravity `rootConversationId`，Claude 无子代理事件为 `None`）。
    pub root_session_id: Option<String>,
    pub cwd: Option<String>,
    pub agent_id: Option<String>,
    pub agent_type: Option<String>,
    pub is_worker: bool,
}

/// 工具调用的宿主无关归类；派发支路的严格校验与改写在内核切片落。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ToolCall {
    StudioMcp {
        tool_name: String,
        input: Option<serde_json::Map<String, Value>>,
    },
    DispatchClaude {
        input: Option<serde_json::Map<String, Value>>,
    },
    DispatchAgy {
        input: Option<serde_json::Map<String, Value>>,
    },
    PassThrough,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StopInput {
    pub session: SessionCtx,
    pub stop_hook_active: Option<bool>,
    pub execution_num: Option<u64>,
    pub fully_idle: Option<bool>,
    pub continuation_active: Option<bool>,
    pub termination_reason: Option<String>,
    pub transcript_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum NormalizedInput {
    PreToolUse {
        session: SessionCtx,
        call: ToolCall,
    },
    WorkerStart {
        session: SessionCtx,
    },
    WorkerStop {
        session: SessionCtx,
        stop_hook_active: Option<bool>,
        agent_transcript_path: Option<String>,
    },
    Stop(StopInput),
}

pub(crate) fn normalize(
    entry: EntryKind,
    agent: Agent,
    raw: &str,
) -> Result<NormalizedInput, NormalizeError> {
    let value: Value = serde_json::from_str(raw)
        .map_err(|error| NormalizeError::InvalidJson(error.to_string()))?;
    let object = value.as_object().ok_or(NormalizeError::RootNotObject)?;
    if agent == Agent::Codex {
        validate_codex_required(entry, object)?;
    }
    let session = session_of(agent, object);
    match entry {
        EntryKind::PreToolUse => {
            let call = match agent {
                Agent::ClaudeCode => claude_tool_call(object),
                Agent::Antigravity => agy_tool_call(object),
                Agent::Codex => codex_tool_call(object),
            };
            Ok(NormalizedInput::PreToolUse { session, call })
        }
        EntryKind::WorkerStart => Ok(NormalizedInput::WorkerStart { session }),
        EntryKind::WorkerStop => Ok(NormalizedInput::WorkerStop {
            stop_hook_active: bool_field(object, "stop_hook_active"),
            agent_transcript_path: str_field(object, "agent_transcript_path"),
            session,
        }),
        EntryKind::Stop => Ok(NormalizedInput::Stop(StopInput {
            session,
            stop_hook_active: bool_field(object, "stop_hook_active"),
            execution_num: u64_field(object, "executionNum"),
            fully_idle: bool_field(object, "fullyIdle"),
            continuation_active: bool_field(object, "continuationActive"),
            termination_reason: str_field(object, "terminationReason"),
            transcript_path: str_field(object, "transcriptPath")
                .or_else(|| str_field(object, "transcript_path")),
        })),
    }
}

fn session_of(agent: Agent, object: &serde_json::Map<String, Value>) -> SessionCtx {
    let raw_session = str_field(
        object,
        match agent {
            Agent::ClaudeCode | Agent::Codex => "session_id",
            Agent::Antigravity => "conversationId",
        },
    );
    let session_id = raw_session
        .as_deref()
        .map(|s| prefixed_session_id(agent, s));
    let is_worker = match agent {
        Agent::ClaudeCode | Agent::Codex => str_field(object, "agent_id").is_some(),
        Agent::Antigravity => {
            let root = str_field(object, "rootConversationId");
            root.is_some() && root != str_field(object, "conversationId")
        }
    };
    let root_session_id = match agent {
        Agent::ClaudeCode | Agent::Codex => None,
        Agent::Antigravity => {
            str_field(object, "rootConversationId").map(|root| prefixed_session_id(agent, &root))
        }
    };
    SessionCtx {
        session_id,
        root_session_id,
        cwd: str_field(object, "cwd"),
        agent_id: str_field(object, "agent_id"),
        agent_type: match agent {
            Agent::ClaudeCode | Agent::Codex => str_field(object, "agent_type"),
            Agent::Antigravity => str_field(object, "TypeName"),
        },
        is_worker,
    }
}

fn validate_codex_required(
    entry: EntryKind,
    object: &serde_json::Map<String, Value>,
) -> Result<(), NormalizeError> {
    let required: &[&'static str] = match entry {
        EntryKind::PreToolUse => &["session_id", "tool_name"],
        EntryKind::WorkerStart => &["session_id", "agent_id", "agent_type", "cwd"],
        EntryKind::WorkerStop => &["session_id", "agent_id"],
        EntryKind::Stop => &["session_id"],
    };
    for &field in required {
        if str_field(object, field).is_none() {
            return Err(NormalizeError::MissingField { entry, field });
        }
    }
    Ok(())
}

fn codex_tool_call(object: &serde_json::Map<String, Value>) -> ToolCall {
    let Some(tool_name) = str_field(object, "tool_name") else {
        return ToolCall::PassThrough;
    };
    if tool_name.starts_with("mcp__forge__") {
        ToolCall::StudioMcp {
            tool_name,
            input: object_field(object, "tool_input"),
        }
    } else {
        ToolCall::PassThrough
    }
}

fn claude_tool_call(object: &serde_json::Map<String, Value>) -> ToolCall {
    let Some(tool_name) = str_field(object, "tool_name") else {
        return ToolCall::PassThrough;
    };
    let input = object_field(object, "tool_input");
    if tool_name.starts_with("mcp__forge__") {
        ToolCall::StudioMcp { tool_name, input }
    } else if tool_name == "Agent" || tool_name == "Task" {
        ToolCall::DispatchClaude { input }
    } else {
        ToolCall::PassThrough
    }
}

fn agy_tool_call(object: &serde_json::Map<String, Value>) -> ToolCall {
    let Some(tool_call) = object.get("toolCall").and_then(Value::as_object) else {
        return ToolCall::PassThrough;
    };
    let Some(name) = str_field(tool_call, "name") else {
        return ToolCall::PassThrough;
    };
    let args = tool_call.get("args").and_then(Value::as_object).cloned();
    match name.as_str() {
        "call_mcp_tool" => {
            let server = args
                .as_ref()
                .and_then(|args| args.get("ServerName"))
                .and_then(Value::as_str);
            if server == Some("forge") {
                ToolCall::StudioMcp {
                    tool_name: args
                        .as_ref()
                        .and_then(|args| args.get("ToolName"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    input: args
                        .as_ref()
                        .and_then(|args| args.get("Arguments"))
                        .and_then(Value::as_object)
                        .cloned(),
                }
            } else {
                ToolCall::PassThrough
            }
        }
        tool if tool.starts_with("mcp_forge_") => ToolCall::StudioMcp {
            tool_name: tool.to_owned(),
            input: args,
        },
        "invoke_subagent" => ToolCall::DispatchAgy { input: args },
        _ => ToolCall::PassThrough,
    }
}

fn str_field(object: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn bool_field(object: &serde_json::Map<String, Value>, key: &str) -> Option<bool> {
    object.get(key).and_then(Value::as_bool)
}

fn u64_field(object: &serde_json::Map<String, Value>, key: &str) -> Option<u64> {
    object.get(key).and_then(Value::as_u64)
}

fn object_field(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Option<serde_json::Map<String, Value>> {
    object.get(key).and_then(Value::as_object).cloned()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Agent, EntryKind, NormalizeError, NormalizedInput, ToolCall, normalize};

    #[test]
    fn claude_pre_tool_use_mcp_tool_keeps_full_input_and_prefixes_session() {
        let raw = json!({
            "session_id": "sess-1",
            "cwd": "Z:/proj",
            "tool_name": "mcp__forge__claim_task",
            "tool_input": { "slug": "demo", "session_id": "self-filled" },
        })
        .to_string();
        let NormalizedInput::PreToolUse { session, call } =
            normalize(EntryKind::PreToolUse, Agent::ClaudeCode, &raw).expect("归一应成功")
        else {
            panic!("应为 PreToolUse");
        };
        assert_eq!(session.session_id.as_deref(), Some("claude-code:sess-1"));
        assert_eq!(session.cwd.as_deref(), Some("Z:/proj"));
        assert!(!session.is_worker);
        let ToolCall::StudioMcp { tool_name, input } = call else {
            panic!("应归为 StudioMcp");
        };
        assert_eq!(tool_name, "mcp__forge__claim_task");
        let input = input.expect("tool_input 应为对象");
        assert_eq!(input["slug"], "demo");
    }

    #[test]
    fn claude_pre_tool_use_agent_tool_is_dispatch_and_subagent_carries_identity() {
        let raw = json!({
            "session_id": "sess-1",
            "cwd": "Z:/proj",
            "agent_id": "agent-9",
            "agent_type": "feature-builder",
            "tool_name": "Agent",
            "tool_input": { "prompt": "forge-dispatch: kind=task; slug=demo; local_id=1.1", "run_in_background": false },
        })
        .to_string();
        let NormalizedInput::PreToolUse { session, call } =
            normalize(EntryKind::PreToolUse, Agent::ClaudeCode, &raw).expect("归一应成功")
        else {
            panic!("应为 PreToolUse");
        };
        assert!(session.is_worker);
        assert_eq!(session.agent_id.as_deref(), Some("agent-9"));
        assert_eq!(session.agent_type.as_deref(), Some("feature-builder"));
        let ToolCall::DispatchClaude { input } = call else {
            panic!("应归为 DispatchClaude");
        };
        let input = input.expect("tool_input 应为对象");
        assert_eq!(
            input["prompt"],
            "forge-dispatch: kind=task; slug=demo; local_id=1.1"
        );
        assert_eq!(input["run_in_background"], false);
        let NormalizedInput::PreToolUse { call, .. } = normalize(
            EntryKind::PreToolUse,
            Agent::ClaudeCode,
            &json!({ "session_id": "s", "cwd": "c", "tool_name": "Task", "tool_input": { "prompt": "p" } })
                .to_string(),
        )
        .expect("归一应成功")
        else {
            panic!("应为 PreToolUse");
        };
        assert!(matches!(call, ToolCall::DispatchClaude { .. }));
    }

    #[test]
    fn claude_unknown_tool_passes_through_and_missing_fields_tolerate() {
        let raw = json!({ "session_id": "", "cwd": "", "tool_name": "Bash", "tool_input": {} })
            .to_string();
        let NormalizedInput::PreToolUse { session, call } =
            normalize(EntryKind::PreToolUse, Agent::ClaudeCode, &raw).expect("归一应成功")
        else {
            panic!("应为 PreToolUse");
        };
        assert_eq!(session.session_id, None);
        assert_eq!(session.cwd, None);
        assert_eq!(call, ToolCall::PassThrough);
    }

    #[test]
    fn agy_call_mcp_tool_regroups_server_tool_and_arguments() {
        let raw = json!({
            "conversationId": "conv-1",
            "rootConversationId": "conv-1",
            "cwd": "",
            "toolCall": {
                "name": "call_mcp_tool",
                "args": { "ServerName": "forge", "ToolName": "task_stats", "Arguments": { "slug": "demo" } },
            },
        })
        .to_string();
        let NormalizedInput::PreToolUse { session, call } =
            normalize(EntryKind::PreToolUse, Agent::Antigravity, &raw).expect("归一应成功")
        else {
            panic!("应为 PreToolUse");
        };
        assert_eq!(session.session_id.as_deref(), Some("agy:conv-1"));
        assert_eq!(session.cwd, None);
        assert!(!session.is_worker);
        let ToolCall::StudioMcp { tool_name, input } = call else {
            panic!("应归为 StudioMcp");
        };
        assert_eq!(tool_name, "task_stats");
        assert_eq!(input.expect("Arguments 应为对象")["slug"], "demo");
    }

    #[test]
    fn agy_eager_tool_and_foreign_server_are_recognized() {
        let eager = json!({
            "conversationId": "conv-1",
            "rootConversationId": "conv-1",
            "toolCall": { "name": "mcp_forge_claim_task", "args": { "slug": "demo" } },
        })
        .to_string();
        let NormalizedInput::PreToolUse { call, .. } =
            normalize(EntryKind::PreToolUse, Agent::Antigravity, &eager).expect("归一应成功")
        else {
            panic!("应为 PreToolUse");
        };
        assert!(matches!(call, ToolCall::StudioMcp { .. }));
        let foreign = json!({
            "conversationId": "conv-1",
            "rootConversationId": "conv-1",
            "toolCall": {
                "name": "call_mcp_tool",
                "args": { "ServerName": "other", "ToolName": "t", "Arguments": {} },
            },
        })
        .to_string();
        let NormalizedInput::PreToolUse { call, .. } =
            normalize(EntryKind::PreToolUse, Agent::Antigravity, &foreign).expect("归一应成功")
        else {
            panic!("应为 PreToolUse");
        };
        assert_eq!(call, ToolCall::PassThrough);
    }

    #[test]
    fn agy_invoke_subagent_and_worker_recognition_by_root_mismatch() {
        let raw = json!({
            "conversationId": "conv-child",
            "rootConversationId": "conv-root",
            "cwd": "Z:/proj",
            "toolCall": { "name": "invoke_subagent", "args": { "Prompt": "p", "Role": "worker", "TypeName": "forge-worker" } },
        })
        .to_string();
        let NormalizedInput::PreToolUse { session, call } =
            normalize(EntryKind::PreToolUse, Agent::Antigravity, &raw).expect("归一应成功")
        else {
            panic!("应为 PreToolUse");
        };
        assert!(session.is_worker);
        let ToolCall::DispatchAgy { input } = call else {
            panic!("应归为 DispatchAgy");
        };
        let input = input.expect("args 应为对象");
        assert_eq!(input["TypeName"], "forge-worker");
    }

    #[test]
    fn agy_worker_start_and_stop_inputs_normalize() {
        let raw = json!({
            "conversationId": "conv-child",
            "rootConversationId": "conv-root",
            "cwd": "Z:/proj",
            "hookEventName": "SessionStart",
        })
        .to_string();
        let NormalizedInput::WorkerStart { session } =
            normalize(EntryKind::WorkerStart, Agent::Antigravity, &raw).expect("归一应成功")
        else {
            panic!("应为 WorkerStart");
        };
        assert!(session.is_worker);
        assert_eq!(session.session_id.as_deref(), Some("agy:conv-child"));
        let raw = json!({
            "session_id": "sess-1",
            "agent_id": "agent-9",
            "agent_type": "feature-builder",
            "stop_hook_active": true,
            "agent_transcript_path": "Z:/t.jsonl",
        })
        .to_string();
        let NormalizedInput::WorkerStop {
            session,
            stop_hook_active,
            agent_transcript_path,
        } = normalize(EntryKind::WorkerStop, Agent::ClaudeCode, &raw).expect("归一应成功")
        else {
            panic!("应为 WorkerStop");
        };
        assert!(session.is_worker);
        assert_eq!(stop_hook_active, Some(true));
        assert_eq!(agent_transcript_path.as_deref(), Some("Z:/t.jsonl"));
    }

    #[test]
    fn stop_input_carries_host_fields_with_defaults() {
        let agy = json!({
            "conversationId": "conv-1",
            "rootConversationId": "conv-1",
            "cwd": "Z:/proj",
            "executionNum": 3,
            "fullyIdle": false,
            "continuationActive": true,
            "terminationReason": "MAX_FORCED_INVOCATIONS",
        })
        .to_string();
        let NormalizedInput::Stop(input) =
            normalize(EntryKind::Stop, Agent::Antigravity, &agy).expect("归一应成功")
        else {
            panic!("应为 Stop");
        };
        assert_eq!(input.execution_num, Some(3));
        assert_eq!(input.fully_idle, Some(false));
        assert_eq!(input.continuation_active, Some(true));
        assert_eq!(
            input.termination_reason.as_deref(),
            Some("MAX_FORCED_INVOCATIONS")
        );
        assert_eq!(input.stop_hook_active, None);
        let claude = json!({ "session_id": "sess-1", "cwd": "Z:/proj", "stop_hook_active": false })
            .to_string();
        let NormalizedInput::Stop(input) =
            normalize(EntryKind::Stop, Agent::ClaudeCode, &claude).expect("归一应成功")
        else {
            panic!("应为 Stop");
        };
        assert_eq!(input.stop_hook_active, Some(false));
        assert_eq!(input.continuation_active, None);
        assert_eq!(
            input.session.session_id.as_deref(),
            Some("claude-code:sess-1")
        );
    }

    #[test]
    fn invalid_json_is_a_normalization_error() {
        let error = normalize(EntryKind::Stop, Agent::ClaudeCode, "not-json")
            .expect_err("非法 JSON 应归一失败");
        assert!(matches!(error, NormalizeError::InvalidJson(_)), "{error}");
        assert!(error.to_string().contains("合法 JSON"), "{error}");
        let error =
            normalize(EntryKind::Stop, Agent::ClaudeCode, "[1,2]").expect_err("顶层数组应归一失败");
        assert_eq!(error, NormalizeError::RootNotObject);
        assert!(error.to_string().contains("顶层"), "{error}");
    }

    #[test]
    fn codex_pre_tool_use_main_session_normalizes_mcp_tool_and_keeps_full_input() {
        let raw = json!({
            "session_id": "sess-01",
            "cwd": "/repo/forge-studio",
            "tool_name": "mcp__forge__claim_task",
            "tool_input": {
                "slug": "codex-dispatch",
                "session_id": "forged-by-model",
                "cwd": "/forged/cwd"
            }
        })
        .to_string();
        let NormalizedInput::PreToolUse { session, call } =
            normalize(EntryKind::PreToolUse, Agent::Codex, &raw)
                .expect("Codex PreToolUse 应归一成功")
        else {
            panic!("应为 PreToolUse");
        };
        assert_eq!(session.session_id.as_deref(), Some("codex:sess-01"));
        assert_eq!(session.cwd.as_deref(), Some("/repo/forge-studio"));
        assert_eq!(session.root_session_id, None);
        assert_eq!(session.agent_id, None);
        assert_eq!(session.agent_type, None);
        assert!(!session.is_worker);
        let ToolCall::StudioMcp { tool_name, input } = call else {
            panic!("mcp__forge__* 应归为 StudioMcp");
        };
        assert_eq!(tool_name, "mcp__forge__claim_task");
        let input = input.expect("tool_input 应为对象");
        assert_eq!(input["slug"], "codex-dispatch");
        assert_eq!(input["session_id"], "forged-by-model");
        assert_eq!(input["cwd"], "/forged/cwd");
    }

    #[test]
    fn codex_pre_tool_use_subagent_carries_agent_identity() {
        let raw = json!({
            "session_id": "sess-01",
            "cwd": "/repo/forge-studio",
            "agent_id": "sub-9a",
            "agent_type": "feature-builder",
            "tool_name": "mcp__forge__submit_task",
            "tool_input": {
                "slug": "codex-dispatch",
                "local_id": "1.1",
                "result": "success"
            }
        })
        .to_string();
        let NormalizedInput::PreToolUse { session, call } =
            normalize(EntryKind::PreToolUse, Agent::Codex, &raw).expect("Codex 子代理应归一成功")
        else {
            panic!("应为 PreToolUse");
        };
        assert_eq!(session.session_id.as_deref(), Some("codex:sess-01"));
        assert_eq!(session.cwd.as_deref(), Some("/repo/forge-studio"));
        assert_eq!(session.agent_id.as_deref(), Some("sub-9a"));
        assert_eq!(session.agent_type.as_deref(), Some("feature-builder"));
        assert!(session.is_worker);
        assert!(
            matches!(call, ToolCall::StudioMcp { tool_name, .. } if tool_name == "mcp__forge__submit_task")
        );
    }

    #[test]
    fn codex_pre_tool_use_passes_through_collaborationspawn_agent_and_non_forge_tools() {
        for (tool_name, tool_input) in [
            (
                "collaborationspawn_agent",
                json!({ "message": "opaque-encrypted-payload", "agent_type": "feature-builder" }),
            ),
            ("shell", json!({ "command": "cargo test" })),
            ("mcp__other__read", json!({ "path": "README.md" })),
        ] {
            let raw = json!({
                "session_id": "sess-01",
                "cwd": "/repo/forge-studio",
                "tool_name": tool_name,
                "tool_input": tool_input,
            })
            .to_string();
            let NormalizedInput::PreToolUse { call, .. } =
                normalize(EntryKind::PreToolUse, Agent::Codex, &raw)
                    .expect("非 Forge 工具应归一成功")
            else {
                panic!("应为 PreToolUse");
            };
            assert_eq!(
                call,
                ToolCall::PassThrough,
                "{tool_name} 应归为 PassThrough"
            );
        }
    }

    #[test]
    fn codex_worker_start_worker_stop_and_stop_normalize() {
        let start_raw = json!({
            "session_id": "sess-01",
            "agent_id": "sub-9a",
            "agent_type": "feature-builder",
            "cwd": "/repo/forge-studio"
        })
        .to_string();
        let NormalizedInput::WorkerStart { session } =
            normalize(EntryKind::WorkerStart, Agent::Codex, &start_raw)
                .expect("Codex WorkerStart 应归一成功")
        else {
            panic!("应为 WorkerStart");
        };
        assert_eq!(session.session_id.as_deref(), Some("codex:sess-01"));
        assert_eq!(session.agent_id.as_deref(), Some("sub-9a"));
        assert_eq!(session.agent_type.as_deref(), Some("feature-builder"));
        assert_eq!(session.cwd.as_deref(), Some("/repo/forge-studio"));
        assert!(session.is_worker);

        let worker_stop_raw = json!({
            "session_id": "sess-01",
            "agent_id": "sub-9a",
            "stop_hook_active": true
        })
        .to_string();
        let NormalizedInput::WorkerStop {
            session,
            stop_hook_active,
            agent_transcript_path,
        } = normalize(EntryKind::WorkerStop, Agent::Codex, &worker_stop_raw)
            .expect("Codex WorkerStop 应归一成功")
        else {
            panic!("应为 WorkerStop");
        };
        assert_eq!(session.session_id.as_deref(), Some("codex:sess-01"));
        assert_eq!(session.agent_id.as_deref(), Some("sub-9a"));
        assert_eq!(stop_hook_active, Some(true));
        assert_eq!(agent_transcript_path, None);

        let stop_raw = json!({
            "session_id": "sess-01",
            "cwd": "/repo/forge-studio",
            "stop_hook_active": false
        })
        .to_string();
        let NormalizedInput::Stop(stop) =
            normalize(EntryKind::Stop, Agent::Codex, &stop_raw).expect("Codex Stop 应归一成功")
        else {
            panic!("应为 Stop");
        };
        assert_eq!(stop.session.session_id.as_deref(), Some("codex:sess-01"));
        assert_eq!(stop.session.cwd.as_deref(), Some("/repo/forge-studio"));
        assert_eq!(stop.stop_hook_active, Some(false));
    }

    #[test]
    fn codex_missing_required_fields_and_invalid_json_return_structured_error() {
        assert!(matches!(
            normalize(EntryKind::Stop, Agent::Codex, "not-json").expect_err("非法 JSON 应失败"),
            NormalizeError::InvalidJson(_)
        ));
        assert_eq!(
            normalize(EntryKind::Stop, Agent::Codex, "[]").expect_err("顶层数组应失败"),
            NormalizeError::RootNotObject
        );

        let cases = [
            (
                EntryKind::PreToolUse,
                json!({ "tool_name": "mcp__forge__claim_task" }),
                "session_id",
            ),
            (
                EntryKind::PreToolUse,
                json!({ "session_id": "sess-01" }),
                "tool_name",
            ),
            (
                EntryKind::WorkerStart,
                json!({ "agent_id": "a", "agent_type": "t", "cwd": "/repo" }),
                "session_id",
            ),
            (
                EntryKind::WorkerStart,
                json!({ "session_id": "s", "agent_type": "t", "cwd": "/repo" }),
                "agent_id",
            ),
            (
                EntryKind::WorkerStart,
                json!({ "session_id": "s", "agent_id": "a", "cwd": "/repo" }),
                "agent_type",
            ),
            (
                EntryKind::WorkerStart,
                json!({ "session_id": "s", "agent_id": "a", "agent_type": "t" }),
                "cwd",
            ),
            (
                EntryKind::WorkerStop,
                json!({ "agent_id": "a" }),
                "session_id",
            ),
            (
                EntryKind::WorkerStop,
                json!({ "session_id": "s" }),
                "agent_id",
            ),
            (EntryKind::Stop, json!({ "session_id": "" }), "session_id"),
        ];
        for (entry, payload, expected_field) in cases {
            let error = normalize(entry, Agent::Codex, &payload.to_string())
                .expect_err("缺必填字段应返回结构化错误");
            assert_eq!(
                error,
                NormalizeError::MissingField {
                    entry,
                    field: expected_field,
                },
                "entry={entry:?} payload={payload}"
            );
        }
    }
}
