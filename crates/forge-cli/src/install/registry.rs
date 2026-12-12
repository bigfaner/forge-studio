//! 用户级 MCP 登记：经 forge-infra 的命令执行器缝调 `claude mcp add/remove`；
//! claude 不在 PATH 上时不静默降级，显式报错并给出可复制的完整手工命令。

use std::fmt;
use std::path::Path;

use forge_infra::ports::CommandRunner;

pub(crate) const SERVICE: &str = "forge";
const MCP_ARG: &str = "mcp";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Registered,
    Skipped {
        reason: String,
        manual_command: String,
    },
}

#[derive(Debug)]
pub(crate) enum RegistryError {
    Failed(String),
    ClaudeMissing { manual_command: String },
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegistryError::Failed(message) => write!(f, "MCP 登记命令执行失败：{message}"),
            RegistryError::ClaudeMissing { manual_command } => write!(
                f,
                "claude 不在 PATH 上，MCP 未登记；请手工执行：{manual_command}"
            ),
        }
    }
}

/// 可复制的手工登记命令全文。
pub(crate) fn add_command(exe: &Path) -> String {
    format!(
        "claude mcp add --scope user {SERVICE} -- {} {MCP_ARG}",
        exe.display()
    )
}

/// 可复制的手工移除命令全文。
pub(crate) fn remove_command() -> String {
    format!("claude mcp remove {SERVICE}")
}

pub(crate) fn install(
    runner: &dyn CommandRunner,
    exe: &Path,
    claude: Option<&str>,
) -> Result<Outcome, RegistryError> {
    let exe_text = exe.to_string_lossy().into_owned();
    let args = [
        "mcp",
        "add",
        "--scope",
        "user",
        SERVICE,
        "--",
        exe_text.as_str(),
        MCP_ARG,
    ];
    dispatch(runner, claude, &args, &add_command(exe))
}

pub(crate) fn uninstall(
    runner: &dyn CommandRunner,
    claude: Option<&str>,
) -> Result<Outcome, RegistryError> {
    let args = ["mcp", "remove", SERVICE];
    dispatch(runner, claude, &args, &remove_command())
}

fn dispatch(
    runner: &dyn CommandRunner,
    claude: Option<&str>,
    args: &[&str],
    manual_command: &str,
) -> Result<Outcome, RegistryError> {
    let Some(program) = claude else {
        return Err(RegistryError::ClaudeMissing {
            manual_command: manual_command.to_owned(),
        });
    };
    match runner.run(program, args, None) {
        Ok(output) if output.code == 0 => Ok(Outcome::Registered),
        Ok(output) => Ok(Outcome::Skipped {
            reason: format!("claude mcp 退出码 {}", output.code),
            manual_command: manual_command.to_owned(),
        }),
        Err(err) => Err(RegistryError::Failed(err.message)),
    }
}
