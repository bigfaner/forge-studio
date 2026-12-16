use crate::definition::{
    AgentDefinition, DuplicatePolicy, ExpertFileLayout, HookDefinition, Identity,
    InstallDefinition, McpConfig, ToolNames,
};
use crate::format::{EnvelopeFill, ExpertFormat, HookEnvelope, McpFormat, TomlRules};

pub(crate) const CODEX: AgentDefinition = AgentDefinition {
    identity: Identity {
        cli_name: "codex",
        session_prefix: "codex:",
    },
    install: InstallDefinition {
        mcp: McpConfig {
            format: McpFormat::Toml,
            duplicate: DuplicatePolicy::Overwrite,
        },
        expert: ExpertFormat::Toml(TomlRules {
            readonly_sandbox_mode: "read-only",
            marker: "# forge-studio:expert",
        }),
        expert_file: ExpertFileLayout {
            extension: "toml",
            nested_file: None,
        },
        tools: ToolNames {
            mcp_prefix: "mcp__forge__",
            ask: "request_user_input",
            dispatch: "spawn_agent",
        },
    },
    hook: HookDefinition {
        envelope: HookEnvelope::HookSpecific(EnvelopeFill {
            pre_tool_use_event: "PreToolUse",
            worker_start_event: "SubagentStart",
        }),
    },
};
