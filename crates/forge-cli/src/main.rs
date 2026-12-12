//! 二进制入口：`mcp` 与 `install` 两个子命令的装配。

mod install;

use std::env;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use clap::Parser;
use install::{CommandRunner, RunError, RunOutput};

#[derive(Debug, Parser)]
#[command(name = "forge-studio")]
enum Cli {
    /// 安装或卸载方法文本与托管块
    Install(install::InstallArgs),
}

struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn run(
        &self,
        program: &str,
        args: &[&str],
        _cwd: Option<&std::path::Path>,
    ) -> Result<RunOutput, RunError> {
        match Command::new(program).args(args).output() {
            Ok(out) => Ok(RunOutput {
                stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
                code: out.status.code().unwrap_or(-1),
            }),
            Err(e) if e.kind() == ErrorKind::NotFound => Err(RunError::NotFound),
            Err(e) => Err(RunError::Failed(e.to_string())),
        }
    }
}

fn user_home_root() -> Option<PathBuf> {
    env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(PathBuf::from))
}

fn install_failed(message: &str) -> ExitCode {
    #[expect(clippy::print_stderr, reason = "CLI 安装失败需向标准错误输出原因")]
    {
        eprintln!("install failed: {message}");
    }
    ExitCode::from(2)
}

fn main() -> ExitCode {
    match Cli::parse() {
        Cli::Install(args) => {
            let Some(home) = user_home_root() else {
                return install_failed("找不到用户目录（USERPROFILE/HOME 均未设置）");
            };
            let project = env::current_dir().unwrap_or_default();
            match install::run(&args, &home, &project, &SystemRunner) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => install_failed(&err.to_string()),
            }
        }
    }
}
