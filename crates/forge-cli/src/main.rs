mod agy;
mod claude;
mod install;
mod resolve;
mod version;

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use forge_infra::ports::{
    FsCanonicalize, RunError, RunOutput, SystemClock, SystemProbe, SystemRunner as McpRunner,
};
use forge_mcp::ServerDeps;

#[derive(Debug, Parser)]
#[command(name = "forge-cli")]
enum Cli {
    #[command(about = "MCP 服务（stdio 传输）")]
    Mcp,
    #[command(about = "安装或卸载方法文本与托管块")]
    Install(install::InstallArgs),
    #[command(about = "打印 forge-cli 版本号")]
    Version(version::VersionArgs),
    #[command(about = "在指定目录启动 Claude Code 会话")]
    Claude(claude::ClaudeArgs),
    #[command(about = "在指定目录启动 agy 会话")]
    Agy(agy::AgyArgs),
}

// 独立于 SystemRunner：Windows 下 `claude` 可能是 npm `.cmd` shim，须经 PATH/PATHEXT 解析再 spawn。
struct InstallRunner;

impl forge_infra::ports::CommandRunner for InstallRunner {
    fn run(
        &self,
        program: &str,
        args: &[&str],
        _cwd: Option<&std::path::Path>,
    ) -> Result<RunOutput, RunError> {
        let out = resolve::spawn_from_process(program, args).map_err(|e| RunError {
            message: e.to_string(),
        })?;
        Ok(RunOutput {
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            code: out.status.code().unwrap_or(-1),
        })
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

fn install_exit_code(args: &install::InstallArgs) -> ExitCode {
    let Some(home) = user_home_root() else {
        return fail("install failed: 找不到用户目录（USERPROFILE/HOME 均未设置）");
    };
    let project = env::current_dir().unwrap_or_default();
    let claude = match resolve::SearchEnv::from_process() {
        Ok(search) => resolve::locate("claude", &search).map(|p| p.to_string_lossy().into_owned()),
        Err(message) => return fail(&format!("install failed: {message}")),
    };
    match install::run(args, &home, &project, &InstallRunner, claude.as_deref()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => fail(&format!("install failed: {err}")),
    }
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
        Cli::Install(args) => install_exit_code(&args),
        Cli::Version(args) => version::run(&args),
        Cli::Claude(args) => claude::run(&args),
        Cli::Agy(args) => agy::run(&args),
    }
}
