#![cfg(test)]

//! 命令执行器生产实现真机测试：真实子进程经唯一缝跑通排空与超时路径。

use std::time::Duration;

use forge_infra::ports::{CommandRunner, RunError, RunOutput, RunSpec, SystemRunner};

const STDOUT_BYTES: usize = 70_000;
const STDERR_BYTES: usize = 70_000;

#[test]
#[ignore = "真机取证，仅人手工点名运行"]
#[cfg(windows)]
fn system_runner_runs_git_through_the_single_seam() {
    let output = SystemRunner
        .run("git", &["--version"], None)
        .expect("git 应可启动并收集输出");
    assert_eq!(output.code, 0);
    assert!(output.stdout.starts_with("git version"));
}

#[test]
#[ignore = "真机取证，仅人手工点名运行"]
#[cfg(windows)]
fn large_output_within_timeout_returns_real_exit_code() {
    let script = format!(
        "$s='x'*{STDOUT_BYTES};[Console]::Out.Write($s+'STDOUT-TAIL');$e='y'*{STDERR_BYTES};[Console]::Error.Write($e+'STDERR-TAIL');exit 3"
    );
    let output = run_with_timeout(&script, Duration::from_secs(30));
    assert_eq!(output.code, 3, "须按真实退出码返回：{}", output.stderr);
    assert!(output.stdout.contains("STDOUT-TAIL"), "stdout 须完整读出");
    assert!(output.stderr.contains("STDERR-TAIL"), "stderr 须完整读出");
}

#[test]
#[ignore = "真机取证，仅人手工点名运行"]
#[cfg(unix)]
fn large_output_within_timeout_returns_real_exit_code() {
    let script = format!(
        "awk 'BEGIN{{s=\"\";for(i=0;i<{STDOUT_BYTES};i++)s=s \"x\";printf \"%sSTDOUT-TAIL\",s;s=\"\";for(i=0;i<{STDERR_BYTES};i++)s=s \"y\";printf \"%sSTDERR-TAIL\",s>\"/dev/stderr\";exit 3}}'"
    );
    let output = run_with_timeout(&script, Duration::from_secs(30));
    assert_eq!(output.code, 3, "须按真实退出码返回：{}", output.stderr);
    assert!(output.stdout.contains("STDOUT-TAIL"), "stdout 须完整读出");
    assert!(output.stderr.contains("STDERR-TAIL"), "stderr 须完整读出");
}

#[test]
#[ignore = "真机取证，仅人手工点名运行"]
#[cfg(windows)]
fn timeout_run_error_carries_stderr_summary() {
    let script = "[Console]::Error.Write('STDERR-DIAG-MARKER');Start-Sleep -Seconds 30;exit 0";
    let err = expect_timeout_error(script, Duration::from_secs(2));
    assert!(
        err.message.contains("STDERR-DIAG-MARKER"),
        "超时错误须携带 stderr 摘要：{}",
        err.message
    );
}

#[test]
#[ignore = "真机取证，仅人手工点名运行"]
#[cfg(unix)]
fn timeout_run_error_carries_stderr_summary() {
    let script = "printf '%s' 'STDERR-DIAG-MARKER' > /dev/stderr; sleep 30";
    let err = expect_timeout_error(script, Duration::from_secs(2));
    assert!(
        err.message.contains("STDERR-DIAG-MARKER"),
        "超时错误须携带 stderr 摘要：{}",
        err.message
    );
}

fn run_with_timeout(script: &str, timeout: Duration) -> RunOutput {
    SystemRunner
        .run_spec(&RunSpec {
            program: interpreter(),
            args: &interpreter_args(script),
            cwd: None,
            timeout: Some(timeout),
            env_overrides: &[],
        })
        .expect("子进程应可启动并收集输出")
}

fn expect_timeout_error(script: &str, timeout: Duration) -> RunError {
    SystemRunner
        .run_spec(&RunSpec {
            program: interpreter(),
            args: &interpreter_args(script),
            cwd: None,
            timeout: Some(timeout),
            env_overrides: &[],
        })
        .expect_err("超时须返回 RunError")
}

fn interpreter() -> &'static str {
    if cfg!(windows) { "powershell" } else { "sh" }
}

fn interpreter_args(script: &str) -> Vec<&str> {
    if cfg!(windows) {
        vec!["-NoProfile", "-NonInteractive", "-Command", script]
    } else {
        vec!["-c", script]
    }
}
