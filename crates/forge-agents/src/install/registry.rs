//! 用户级 MCP 登记：经 forge-infra 的命令执行器缝调 `claude mcp add/remove`；
//! claude 不在 PATH 上时不静默降级，显式报错并给出可复制的完整手工命令。

use std::fmt;
use std::path::Path;

use forge_infra::ports::CommandRunner;

pub(crate) const SERVICE: &str = "forge";
const MCP_ARG: &str = "mcp";
const ENV_FORGE_HOME: &str = "FORGE_HOME";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Registered,
    Removed,
    Skipped {
        reason: String,
        manual_command: String,
    },
}

#[derive(Debug)]
pub enum RegistryError {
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
pub(crate) fn add_command(exe: &Path, forge_home: &Path) -> String {
    format!(
        "claude mcp add --scope user {SERVICE} -e \"{ENV_FORGE_HOME}={}\" -- \"{}\" {MCP_ARG}",
        forge_home.display(),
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
    claude_command: Option<&str>,
    forge_home: &Path,
) -> Result<Outcome, RegistryError> {
    let exe_text = exe.to_string_lossy().into_owned();
    let forge_home_env = format!("{ENV_FORGE_HOME}={}", forge_home.to_string_lossy());
    let args = [
        "mcp",
        "add",
        "--scope",
        "user",
        SERVICE,
        "-e",
        forge_home_env.as_str(),
        "--",
        exe_text.as_str(),
        MCP_ARG,
    ];
    dispatch(
        runner,
        claude_command,
        &args,
        &add_command(exe, forge_home),
        Outcome::Registered,
    )
}

pub(crate) fn uninstall(
    runner: &dyn CommandRunner,
    claude_command: Option<&str>,
) -> Result<Outcome, RegistryError> {
    let args = ["mcp", "remove", SERVICE];
    dispatch(
        runner,
        claude_command,
        &args,
        &remove_command(),
        Outcome::Removed,
    )
}

fn dispatch(
    runner: &dyn CommandRunner,
    claude_command: Option<&str>,
    args: &[&str],
    manual_command: &str,
    success: Outcome,
) -> Result<Outcome, RegistryError> {
    let Some(program) = claude_command else {
        return Err(RegistryError::ClaudeMissing {
            manual_command: manual_command.to_owned(),
        });
    };
    match runner.run(program, args, None) {
        Ok(output) if output.code == 0 => Ok(success),
        Ok(output) => Ok(Outcome::Skipped {
            reason: format!("claude mcp 退出码 {}", output.code),
            manual_command: manual_command.to_owned(),
        }),
        Err(err) => Err(RegistryError::Failed(err.message)),
    }
}

#[cfg(test)]
mod tests {
    use forge_infra::ports::{RunError, RunOutput};
    use std::path::Path;

    use super::*;

    struct RecordingRunner {
        fail_message: Option<String>,
    }

    impl RecordingRunner {
        fn failing(message: &str) -> Self {
            Self {
                fail_message: Some(message.to_owned()),
            }
        }
    }

    impl CommandRunner for RecordingRunner {
        fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
            if let Some(message) = &self.fail_message {
                return Err(RunError {
                    message: message.clone(),
                    timed_out: false,
                });
            }
            Ok(RunOutput {
                stdout: String::new(),
                stderr: String::new(),
                code: 0,
            })
        }
    }

    #[test]
    fn missing_claude_errors_and_prints_copyable_command() {
        let runner = RecordingRunner { fail_message: None };
        let exe = std::env::current_exe().expect("测试进程应有可执行路径");
        let forge_home = Path::new("/tmp/forge root");
        match install(&runner, Path::new(&exe), None, forge_home) {
            Err(RegistryError::ClaudeMissing { manual_command }) => {
                assert_eq!(
                    manual_command,
                    format!(
                        "claude mcp add --scope user forge -e \"FORGE_HOME=/tmp/forge root\" -- \"{}\" mcp",
                        exe.display()
                    ),
                    "可复制的完整登记命令"
                );
            }
            other => unreachable!("claude 缺席应报 ClaudeMissing：{other:?}"),
        }
        match uninstall(&runner, None) {
            Err(RegistryError::ClaudeMissing { manual_command }) => {
                assert_eq!(
                    manual_command, "claude mcp remove forge",
                    "卸载缺席时给手工移除命令"
                );
            }
            other => unreachable!("卸载缺席应报 ClaudeMissing：{other:?}"),
        }
    }

    #[test]
    fn runner_failure_surfaces_as_registry_error() {
        let runner = RecordingRunner::failing("spawn 失败");
        let outcome = install(
            &runner,
            Path::new("forge.exe"),
            Some("claude"),
            Path::new("/tmp/forge"),
        );
        assert!(
            matches!(outcome, Err(RegistryError::Failed(_))),
            "命令执行失败应原样上抛"
        );
    }
}
