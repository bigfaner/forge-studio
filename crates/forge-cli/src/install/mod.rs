//! install 子命令的编排：托管块与技能两条写入路径；
//! MCP 登记与专家档案各自挂在本模块的安装/卸载分派上。

pub mod args;
pub mod block;
pub mod expert;
pub mod skill;

use std::fmt;
use std::io;
use std::path::Path;

pub use args::{InstallArgs, Scope};
pub(crate) use block::write_atomic;

pub const TENETS: &str = include_str!("../../assets/tenets.md");

/// 命令执行器缝：MCP 登记经它调 `claude mcp add/remove`。
#[allow(dead_code)]
pub struct RunOutput {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
}

#[derive(Debug)]
#[allow(dead_code)]
pub enum RunError {
    NotFound,
    Failed(String),
}

#[allow(dead_code)]
pub trait CommandRunner {
    fn run(&self, program: &str, args: &[&str], cwd: Option<&Path>) -> Result<RunOutput, RunError>;
}

#[derive(Debug)]
pub enum InstallError {
    Block(block::BlockError),
    Io(io::Error),
}

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstallError::Block(e) => write!(f, "{e}"),
            InstallError::Io(e) => write!(f, "安装写入失败：{e}"),
        }
    }
}

impl From<block::BlockError> for InstallError {
    fn from(e: block::BlockError) -> Self {
        InstallError::Block(e)
    }
}

impl From<io::Error> for InstallError {
    fn from(e: io::Error) -> Self {
        InstallError::Io(e)
    }
}

pub fn run(
    args: &InstallArgs,
    home_root: &Path,
    project_root: &Path,
    runner: &dyn CommandRunner,
) -> Result<(), InstallError> {
    let _ = runner;
    let skill_root = match args.scope {
        Scope::User => home_root,
        Scope::Project => project_root,
    };
    if args.uninstall {
        if args.scope == Scope::User {
            block::uninstall(&home_root.join(".claude").join("CLAUDE.md"))?;
        }
        skill::uninstall(skill_root)?;
        expert::uninstall(skill_root)?;
    } else {
        if args.scope == Scope::User {
            block::install(&home_root.join(".claude").join("CLAUDE.md"), TENETS)?;
        }
        skill::install(skill_root)?;
        expert::install(skill_root)?;
    }
    Ok(())
}
