use crate::install::args::Agent;

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "hook 子命令接入前映射暂无生产调用方，先行落位")
)]
#[must_use]
pub(crate) fn session_prefix(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "claude-code:",
        Agent::Antigravity => "agy:",
    }
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "hook 子命令接入前映射暂无生产调用方，先行落位")
)]
#[must_use]
pub(crate) fn prefixed_session_id(agent: Agent, session_id: &str) -> String {
    format!("{}{session_id}", session_prefix(agent))
}

#[cfg(test)]
mod tests {
    use super::{Agent, prefixed_session_id, session_prefix};

    #[test]
    fn claude_maps_to_the_claude_code_prefix() {
        assert_eq!(session_prefix(Agent::Claude), "claude-code:");
    }

    #[test]
    fn agy_maps_to_the_agy_prefix() {
        assert_eq!(session_prefix(Agent::Antigravity), "agy:");
    }

    #[test]
    fn prefixed_session_id_prepends_the_agent_prefix() {
        assert_eq!(
            prefixed_session_id(Agent::Claude, "abc-123"),
            "claude-code:abc-123"
        );
        assert_eq!(
            prefixed_session_id(Agent::Antigravity, "conv-9"),
            "agy:conv-9"
        );
    }
}
