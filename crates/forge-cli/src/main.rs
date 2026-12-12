//! 二进制入口：`mcp` 与 `install` 两个子命令的装配。

mod install;
#[path = "install/resolve.rs"]
mod resolve;

use std::env;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use forge_infra::ports::{FsCanonicalize, SystemClock, SystemProbe, SystemRunner as McpRunner};
use forge_mcp::ServerDeps;
use install::{CommandRunner, RunError, RunOutput};

#[derive(Debug, Parser)]
#[command(name = "forge-studio")]
enum Cli {
    /// MCP 服务（stdio 传输）
    Mcp,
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
        match resolve::spawn_from_process(program, args) {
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

#[expect(
    clippy::print_stderr,
    reason = "启动失败与安装失败都向标准错误输出原因"
)]
fn fail(message: &str) -> ExitCode {
    eprintln!("{message}");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    match Cli::parse() {
        Cli::Mcp => {
            let deps = ServerDeps {
                probe: std::sync::Arc::new(SystemProbe),
                canonicalize: std::sync::Arc::new(FsCanonicalize),
                runner: std::sync::Arc::new(McpRunner),
                clock: std::sync::Arc::new(SystemClock),
            };
            match forge_mcp::serve_stdio(deps) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => fail(&err.to_string()),
            }
        }
        Cli::Install(args) => {
            let Some(home) = user_home_root() else {
                return fail("install failed: 找不到用户目录（USERPROFILE/HOME 均未设置）");
            };
            let project = env::current_dir().unwrap_or_default();
            match install::run(&args, &home, &project, &SystemRunner) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => fail(&format!("install failed: {err}")),
            }
        }
    }
}
