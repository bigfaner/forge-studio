use clap::{Parser, ValueEnum};
use forge_agents::Agent;

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum AgentArg {
    Claude,
    #[value(name = "agy")]
    Antigravity,
    Codex,
}

impl From<AgentArg> for Agent {
    fn from(value: AgentArg) -> Self {
        match value {
            AgentArg::Claude => Agent::ClaudeCode,
            AgentArg::Antigravity => Agent::Antigravity,
            AgentArg::Codex => Agent::Codex,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub(crate) enum Scope {
    #[default]
    User,
    Project,
}

impl std::fmt::Display for Scope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Scope::User => write!(f, "user"),
            Scope::Project => write!(f, "project"),
        }
    }
}

#[derive(Debug, Parser)]
pub(crate) struct InstallArgs {
    #[arg(
        long,
        help = "目标 agent，只接受 claude、agy 或 codex，其余值报错退出码 2"
    )]
    pub(crate) agent: AgentArg,

    #[arg(
        long,
        default_value_t = Scope::User,
        help = "安装范围：user 或 project，缺省 user"
    )]
    pub(crate) scope: Scope,

    #[arg(skip)]
    pub(crate) uninstall: bool,
}
