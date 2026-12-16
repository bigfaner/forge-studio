use forge_agents::Agent;

#[must_use]
pub(crate) fn session_prefix(agent: Agent) -> &'static str {
    match agent {
        Agent::ClaudeCode => "claude-code:",
        Agent::Antigravity => "agy:",
        Agent::Codex => "codex:",
    }
}

#[must_use]
pub(crate) fn prefixed_session_id(agent: Agent, session_id: &str) -> String {
    format!("{}{session_id}", session_prefix(agent))
}

#[cfg(test)]
mod tests {
    use super::{Agent, prefixed_session_id, session_prefix};

    #[test]
    fn claude_maps_to_the_claude_code_prefix() {
        assert_eq!(session_prefix(Agent::ClaudeCode), "claude-code:");
    }

    #[test]
    fn agy_maps_to_the_agy_prefix() {
        assert_eq!(session_prefix(Agent::Antigravity), "agy:");
    }

    #[test]
    fn codex_maps_to_the_codex_prefix() {
        assert_eq!(session_prefix(Agent::Codex), "codex:");
    }

    #[test]
    fn prefixed_session_id_prepends_the_agent_prefix() {
        assert_eq!(
            prefixed_session_id(Agent::ClaudeCode, "abc-123"),
            "claude-code:abc-123"
        );
        assert_eq!(
            prefixed_session_id(Agent::Antigravity, "conv-9"),
            "agy:conv-9"
        );
        assert_eq!(
            prefixed_session_id(Agent::Codex, "thread-1"),
            "codex:thread-1"
        );
    }
}
