use crate::definition::{
    AgentDefinition, DuplicatePolicy, ExpertFileLayout, HookDefinition, Identity,
    InstallDefinition, McpConfig, ToolNames,
};
use crate::format::{DecisionTemplate, ExpertFormat, HookEnvelope, MarkdownRules, McpFormat};

pub(crate) const ANTIGRAVITY: AgentDefinition = AgentDefinition {
    identity: Identity {
        cli_name: "agy",
        session_prefix: "agy:",
    },
    install: InstallDefinition {
        mcp: McpConfig {
            format: McpFormat::JsonEntryWithEagerTools,
            duplicate: DuplicatePolicy::Overwrite,
        },
        expert: ExpertFormat::Markdown(MarkdownRules {
            tools_inline: false,
            extra_fields: &[
                ("subagent", "true"),
                ("mainAgent", "false"),
                ("model", "inherit"),
                ("commandExecutionPolicy", "sandbox"),
            ],
        }),
        expert_file: ExpertFileLayout {
            extension: "md",
            nested_file: Some("agent.md"),
        },
        tools: ToolNames {
            mcp_prefix: "mcp_forge_",
            ask: "ask_question",
            dispatch: "invoke_subagent",
        },
    },
    hook: HookDefinition {
        envelope: HookEnvelope::Decision(DecisionTemplate { stop_pass: "stop" }),
    },
};
