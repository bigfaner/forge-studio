use crate::format::{ExpertFormat, HookEnvelope, McpFormat};
use crate::layout::Layout;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Agent {
    ClaudeCode,
    Antigravity,
    Codex,
}

pub const AGENTS: [Agent; 3] = [Agent::ClaudeCode, Agent::Antigravity, Agent::Codex];

const _: () = assert!(
    Agent::ClaudeCode as usize == 0
        && Agent::Antigravity as usize == 1
        && Agent::Codex as usize == 2
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentDefinition {
    pub identity: Identity,
    pub install: InstallDefinition,
    pub hook: HookDefinition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    pub cli_name: &'static str,
    pub session_prefix: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstallDefinition {
    pub user: Layout,
    pub project: Layout,
    pub mcp: McpConfig,
    pub expert: ExpertFormat,
    pub expert_file: ExpertFileLayout,
    pub tools: ToolNames,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HookDefinition {
    pub envelope: HookEnvelope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct McpConfig {
    pub format: McpFormat,
    pub duplicate: DuplicatePolicy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuplicatePolicy {
    Skip,
    Overwrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpertFileLayout {
    pub extension: &'static str,
    pub nested_file: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolNames {
    pub mcp_prefix: &'static str,
    pub ask: &'static str,
    pub dispatch: &'static str,
}

impl Agent {
    #[must_use]
    pub const fn definition(self) -> &'static AgentDefinition {
        use crate::agents::{ANTIGRAVITY, CLAUDE_CODE, CODEX};
        match self {
            Self::ClaudeCode => &CLAUDE_CODE,
            Self::Antigravity => &ANTIGRAVITY,
            Self::Codex => &CODEX,
        }
    }
}

#[must_use]
pub fn from_session_prefix(session_id: &str) -> Option<Agent> {
    AGENTS
        .iter()
        .copied()
        .find(|agent| session_id.starts_with(agent.definition().identity.session_prefix))
}

#[must_use]
pub const fn agent_index(agent: Agent) -> usize {
    agent as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{DecisionTemplate, EnvelopeFill, MarkdownRules, TomlRules};

    #[test]
    fn agents_holds_exactly_three_variants_in_declaration_order() {
        assert_eq!(
            AGENTS,
            [Agent::ClaudeCode, Agent::Antigravity, Agent::Codex]
        );
        for (index, agent) in AGENTS.iter().enumerate() {
            assert_eq!(agent_index(*agent), index);
        }
    }

    #[test]
    fn definition_has_exactly_identity_install_hook() {
        for ((agent, cli_name), extension) in AGENTS
            .iter()
            .zip(["claude", "agy", "codex"])
            .zip(["md", "md", "toml"])
        {
            let AgentDefinition {
                identity,
                install,
                hook: _,
            } = agent.definition();
            assert_eq!(identity.cli_name, cli_name);
            assert_eq!(install.expert_file.extension, extension);
        }
    }

    #[test]
    fn session_prefixes_are_unique_and_defined_once_per_agent() {
        let prefixes: Vec<_> = AGENTS
            .iter()
            .map(|a| a.definition().identity.session_prefix)
            .collect();
        for (i, p) in prefixes.iter().enumerate() {
            assert!(p.ends_with(':'));
            for q in prefixes.iter().skip(i + 1) {
                assert_ne!(p, q);
            }
        }
        assert_eq!(prefixes, ["claude-code:", "agy:", "codex:"]);
    }

    #[test]
    fn from_session_prefix_maps_each_agent_and_rejects_unknown() {
        for agent in AGENTS {
            let id = format!("{}abc-123", agent.definition().identity.session_prefix);
            assert_eq!(from_session_prefix(&id), Some(agent));
        }
        assert_eq!(from_session_prefix("other-tool:abc"), None);
        assert_eq!(from_session_prefix(""), None);
    }

    #[test]
    fn expert_file_shape_is_single_sourced() {
        let claude = Agent::ClaudeCode.definition().install.expert_file;
        let agy = Agent::Antigravity.definition().install.expert_file;
        let codex = Agent::Codex.definition().install.expert_file;
        assert_eq!(
            claude,
            ExpertFileLayout {
                extension: "md",
                nested_file: None
            }
        );
        assert_eq!(
            agy,
            ExpertFileLayout {
                extension: "md",
                nested_file: Some("agent.md")
            }
        );
        assert_eq!(
            codex,
            ExpertFileLayout {
                extension: "toml",
                nested_file: None
            }
        );
    }

    #[test]
    fn format_enums_carry_app_neutral_arms() {
        for agent in AGENTS {
            let install = &agent.definition().install;
            match install.mcp.format {
                McpFormat::Registry
                | McpFormat::JsonEntry
                | McpFormat::JsonEntryWithEagerTools
                | McpFormat::Toml => {}
            }
            match install.expert {
                ExpertFormat::Markdown(MarkdownRules {
                    tools_inline: _,
                    extra_fields: _,
                })
                | ExpertFormat::Toml(TomlRules {
                    readonly_sandbox_mode: _,
                    marker: _,
                }) => {}
            }
        }
        let agy_hook = Agent::Antigravity.definition().hook;
        let claude_hook = Agent::ClaudeCode.definition().hook;
        assert_eq!(
            agy_hook.envelope,
            HookEnvelope::Decision(DecisionTemplate { stop_pass: "stop" })
        );
        assert_eq!(
            claude_hook.envelope,
            HookEnvelope::HookSpecific(EnvelopeFill {
                pre_tool_use_event: "PreToolUse",
                worker_start_event: "SubagentStart",
            })
        );
    }
}
