mod agy;
mod claude;
mod codex;
mod completions;
mod expert_probe;
mod hook;
mod install;
mod resolve;
mod version;
mod worktree;

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{CommandFactory, Parser};
use clap_complete::CompleteEnv;
use forge_infra::ports::{
    FsCanonicalize, RunError, RunOutput, SystemClock, SystemProbe, SystemRunner as McpRunner,
};
use forge_mcp::ServerDeps;

#[derive(Debug, Parser)]
#[command(name = "forge")]
enum Cli {
    #[command(about = "MCP 服务（stdio 传输）")]
    Mcp,
    #[command(
        about = "安装方法文本、专家档案与 MCP 登记",
        long_about = "安装方法文本、专家档案与 MCP 登记。\n\n落盘成功后逐条记录自定义条目的渲染摘要；若某条摘要记录失败，命令整体报错退出，但文件落盘已完成——界面显示未知，重新执行 install 即可收敛。"
    )]
    Install(install::InstallArgs),
    #[command(about = "宿主 hook 入口（pre-tool-use / worker-start / worker-stop / stop）")]
    Hook(hook::HookArgs),
    #[command(about = "卸载方法文本、专家档案、MCP 登记与放行规则")]
    Uninstall(install::InstallArgs),
    #[command(about = "打印 forge 版本号")]
    Version(version::VersionArgs),
    #[command(about = "在指定目录启动 Claude Code 会话")]
    Claude(claude::ClaudeArgs),
    #[command(about = "在指定目录启动 agy 会话")]
    Agy(agy::AgyArgs),
    #[command(about = "在指定目录启动 Codex CLI 会话")]
    Codex(codex::CodexArgs),
    #[command(about = "worktree 管理（完整单词子命令）")]
    Worktree(worktree::WorktreeArgs),
    #[command(about = "输出动态 Tab 补全注册脚本")]
    Completions(completions::CompletionsArgs),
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
            timed_out: false,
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
    let forge_home = match install::forge_root() {
        Ok(root) => root,
        Err(err) => return fail(&format!("install failed: {err}")),
    };
    let Some(home) = user_home_root() else {
        return fail("install failed: 找不到用户目录（USERPROFILE/HOME 均未设置）");
    };
    let project = match env::current_dir() {
        Ok(dir) => dir,
        Err(error) => {
            return fail(&format!("install failed: 无法读取进程当前目录：{error}"));
        }
    };
    let claude = match resolve::SearchEnv::from_process() {
        Ok(search) => resolve::locate("claude", &search).map(|p| p.to_string_lossy().into_owned()),
        Err(message) => return fail(&format!("install failed: {message}")),
    };
    match install::run_with_reporter_at(
        args,
        &forge_home,
        &home,
        &project,
        &InstallRunner,
        claude.as_deref(),
        chrono::Utc::now(),
        &mut |stdout, line| {
            #[expect(clippy::print_stdout, reason = "install 子命令的报告写标准输出")]
            #[expect(clippy::print_stderr, reason = "install 的跳过报告按口径写标准错误")]
            if stdout {
                println!("{line}");
            } else {
                eprintln!("{line}");
            }
        },
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => fail(&format!("install failed: {err}")),
    }
}

fn main() -> ExitCode {
    CompleteEnv::with_factory(Cli::command).complete();
    match Cli::parse() {
        Cli::Mcp => {
            let probe = std::sync::Arc::new(SystemProbe);
            let deps = ServerDeps {
                expert_probe: std::sync::Arc::new(expert_probe::HostAgentDirProbe::from_env(
                    probe.as_ref(),
                )),
                probe,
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
        Cli::Hook(args) => hook::run(&args),
        Cli::Uninstall(mut args) => {
            args.uninstall = true;
            install_exit_code(&args)
        }
        Cli::Version(args) => version::run(&args),
        Cli::Claude(args) => claude::run(&args),
        Cli::Agy(args) => agy::run(&args),
        Cli::Codex(args) => codex::run(&args),
        Cli::Worktree(args) => args.run(),
        Cli::Completions(args) => {
            let mut command = Cli::command();
            completions::run(&args, &mut command)
        }
    }
}
