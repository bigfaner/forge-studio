use clap::{Parser, ValueEnum};

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum Agent {
    Claude,
    #[value(name = "agy")]
    Antigravity,
    Codex,
}

impl Agent {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Antigravity => "agy",
            Agent::Codex => "codex",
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
    pub(crate) agent: Agent,

    #[arg(
        long,
        default_value_t = Scope::User,
        help = "安装范围：user 或 project，缺省 user"
    )]
    pub(crate) scope: Scope,

    #[arg(skip)]
    pub(crate) uninstall: bool,
}
