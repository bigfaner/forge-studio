use crate::definition::{
    AgentDefinition, DuplicatePolicy, ExpertFileLayout, HookDefinition, Identity,
    InstallDefinition, McpConfig, ToolNames,
};
use crate::format::{EnvelopeFill, ExpertFormat, HookEnvelope, MarkdownRules, McpFormat};

pub(crate) const CLAUDE_CODE: AgentDefinition = AgentDefinition {
    identity: Identity {
        cli_name: "claude",
        session_prefix: "claude-code:",
    },
    install: InstallDefinition {
        mcp: McpConfig {
            format: McpFormat::Registry,
            duplicate: DuplicatePolicy::Skip,
        },
        expert: ExpertFormat::Markdown(MarkdownRules {
            tools_inline: true,
            extra_fields: &[],
        }),
        expert_file: ExpertFileLayout {
            extension: "md",
            nested_file: None,
        },
        tools: ToolNames {
            mcp_prefix: "mcp__forge__",
            ask: "AskUserQuestion",
            dispatch: "Task",
        },
    },
    hook: HookDefinition {
        envelope: HookEnvelope::HookSpecific(EnvelopeFill {
            pre_tool_use_event: "PreToolUse",
            worker_start_event: "SubagentStart",
        }),
    },
};
