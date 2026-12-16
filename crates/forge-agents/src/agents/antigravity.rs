use crate::definition::{
    AgentDefinition, DuplicatePolicy, ExpertFileLayout, HookDefinition, Identity,
    InstallDefinition, McpConfig, ToolNames,
};
use crate::format::{DecisionTemplate, ExpertFormat, HookEnvelope, MarkdownRules, McpFormat};
use crate::layout::{Layout, RelPath};

pub(crate) const ANTIGRAVITY: AgentDefinition = AgentDefinition {
    identity: Identity {
        cli_name: "agy",
        session_prefix: "agy:",
    },
    install: InstallDefinition {
        user: Layout {
            mcp_file: Some(RelPath(".gemini/config/mcp_config.json")),
            agents_md: Some(RelPath(".gemini/config/AGENTS.md")),
            skill_dir: RelPath(".gemini/config/skills"),
            agents_dir: RelPath(".gemini/config/agents"),
            permissions: Some(RelPath(".gemini/antigravity-cli/settings.json")),
            hooks_file: RelPath(".gemini/config/hooks.json"),
        },
        project: Layout {
            mcp_file: Some(RelPath(".agents/mcp_config.json")),
            agents_md: None,
            skill_dir: RelPath(".agents/skills"),
            agents_dir: RelPath(".agents/agents"),
            permissions: None,
            hooks_file: RelPath(".agents/hooks.json"),
        },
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
