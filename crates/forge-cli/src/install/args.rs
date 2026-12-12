//! install 子命令的参数结构：由本模块拥有，顶层入口只引用、不重复定义。

use clap::{Parser, ValueEnum};

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum Agent {
    Claude,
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
    /// 目标 agent，只接受 claude，其余值报错退出码 2
    #[arg(long)]
    pub(crate) agent: Agent,

    /// 安装范围：user 或 project，缺省 user
    #[arg(long, default_value_t = Scope::User)]
    pub(crate) scope: Scope,

    /// 卸载而非安装
    #[arg(long)]
    pub(crate) uninstall: bool,
}
