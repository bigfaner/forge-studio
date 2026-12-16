use crate::definition::{
    AgentDefinition, DuplicatePolicy, ExpertFileLayout, HookDefinition, Identity,
    InstallDefinition, McpConfig, ToolNames,
};
use crate::format::{EnvelopeFill, ExpertFormat, HookEnvelope, MarkdownRules, McpFormat};
use crate::layout::{Layout, RelPath};

pub(crate) const CLAUDE_CODE: AgentDefinition = AgentDefinition {
    identity: Identity {
        cli_name: "claude",
        session_prefix: "claude-code:",
    },
    install: InstallDefinition {
        user: Layout {
            mcp_file: None,
            agents_md: Some(RelPath(".claude/CLAUDE.md")),
            skill_dir: RelPath(".claude/skills"),
            agents_dir: RelPath(".claude/agents"),
            permissions: None,
            hooks_file: RelPath(".claude/settings.json"),
        },
        project: Layout {
            mcp_file: Some(RelPath(".mcp.json")),
            agents_md: None,
            skill_dir: RelPath(".claude/skills"),
            agents_dir: RelPath(".claude/agents"),
            permissions: None,
            hooks_file: RelPath(".claude/settings.json"),
        },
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
