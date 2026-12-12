//! install 子命令的编排：托管块与技能两条写入路径；
//! MCP 登记（项目级 .mcp.json、用户级 claude mcp）与专家档案各自挂在本模块的安装/卸载分派上。

pub(crate) mod args;
pub(crate) mod block;
pub(crate) mod expert;
pub(crate) mod mcpjson;
pub(crate) mod registry;
pub(crate) mod skill;

use std::fmt;
use std::io;
use std::path::Path;

pub(crate) use args::{InstallArgs, Scope};
pub(crate) use block::write_atomic;

pub(crate) const TENETS: &str = include_str!("../../assets/tenets.md");

/// 命令执行器缝：MCP 登记经它调 `claude mcp add/remove`。
#[expect(
    dead_code,
    reason = "stdout/stderr 供集成测试替身断言，正式路径只读退出码"
)]
pub(crate) struct RunOutput {
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) code: i32,
}

#[derive(Debug)]
pub(crate) enum RunError {
    NotFound,
    Failed(String),
}
pub(crate) trait CommandRunner {
    fn run(&self, program: &str, args: &[&str], cwd: Option<&Path>) -> Result<RunOutput, RunError>;
}

#[cfg(test)]
#[expect(
    dead_code,
    reason = "让 RunError::Failed 在含本模块的测试单元里有构造点，不被判死码"
)]
pub(crate) fn seam_failed(message: &str) -> RunError {
    RunError::Failed(message.to_owned())
}

#[derive(Debug)]
pub(crate) enum InstallError {
    Block(block::BlockError),
    Registry(registry::RegistryError),
    Io(io::Error),
}

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstallError::Block(e) => write!(f, "{e}"),
            InstallError::Registry(e) => write!(f, "{e}"),
            InstallError::Io(e) => write!(f, "安装写入失败：{e}"),
        }
    }
}

impl From<block::BlockError> for InstallError {
    fn from(e: block::BlockError) -> Self {
        InstallError::Block(e)
    }
}

impl From<registry::RegistryError> for InstallError {
    fn from(e: registry::RegistryError) -> Self {
        InstallError::Registry(e)
    }
}

impl From<io::Error> for InstallError {
    fn from(e: io::Error) -> Self {
        InstallError::Io(e)
    }
}

pub(crate) fn run(
    args: &InstallArgs,
    home_root: &Path,
    project_root: &Path,
    runner: &dyn CommandRunner,
) -> Result<(), InstallError> {
    let exe = std::env::current_exe()?;
    let skill_root = match args.scope {
        Scope::User => home_root,
        Scope::Project => project_root,
    };
    let mcp_result: Result<Option<registry::Outcome>, InstallError> = (|| {
        if args.scope == Scope::User {
            Ok(Some(if args.uninstall {
                registry::uninstall(runner)?
            } else {
                registry::install(runner, &exe)?
            }))
        } else {
            let json_outcome = if args.uninstall {
                mcpjson::uninstall(project_root)?
            } else {
                mcpjson::install(project_root, &exe)?
            };
            report_mcpjson(&json_outcome);
            Ok(None::<registry::Outcome>)
        }
    })();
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
    let registry_outcome = mcp_result?;
    if let Some(outcome) = registry_outcome {
        report_registry(&outcome);
    }
    Ok(())
}

#[expect(
    clippy::print_stdout,
    reason = "install 子命令的 stdout 放逐项写入清单"
)]
fn report_mcpjson(outcome: &mcpjson::Outcome) {
    match outcome {
        mcpjson::Outcome::Written | mcpjson::Outcome::Removed => println!(".mcp.json：{outcome}"),
        mcpjson::Outcome::Skipped | mcpjson::Outcome::Absent => {
            #[expect(clippy::print_stderr, reason = "install 的跳过报告按口径写标准错误")]
            {
                eprintln!(".mcp.json：{outcome}");
            }
        }
    }
}

#[expect(clippy::print_stdout, reason = "install 子命令的 stdout 放复制用命令")]
fn report_registry(outcome: &registry::Outcome) {
    match outcome {
        registry::Outcome::Registered => println!("MCP 服务已登记（claude mcp，forge）"),
        registry::Outcome::Skipped {
            reason,
            manual_command,
        } => {
            #[expect(clippy::print_stderr, reason = "install 的跳过报告按口径写标准错误")]
            {
                eprintln!("MCP 登记跳过：{reason}");
            }
            println!("{manual_command}");
        }
    }
}
