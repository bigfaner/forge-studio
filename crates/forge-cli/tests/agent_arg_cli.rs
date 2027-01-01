//! `--agent` 的黑盒判据：非法值退出码 2，帮助文案逐项列出可取值（clap 文案变化即红）。
use std::process::Command;

const AGENT_ARG: &str = "--agent <AGENT>";
const AGENT_HELP: &str =
    "目标 agent，只接受 claude、agy、codex、pi 或 opencode，其余值报错退出码 2";
const POSSIBLE_VALUES: &str = "[possible values: claude, agy, codex, pi, opencode]";

#[cfg(test)]
fn forge() -> Command {
    Command::new(env!("CARGO_BIN_EXE_forge"))
}

#[test]
fn invalid_agent_value_exits_2() {
    let output = forge()
        .args(["install", "--agent", "vscode"])
        .output()
        .expect("启动 forge");
    assert_eq!(output.status.code(), Some(2), "非法 --agent 应退出码 2");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("error: invalid value 'vscode' for '--agent <AGENT>'"),
        "actual stderr: {stderr}"
    );
    assert!(stderr.contains(POSSIBLE_VALUES), "actual stderr: {stderr}");
}

#[test]
fn agent_help_lists_exact_values() {
    let output = forge()
        .args(["install", "--help"])
        .output()
        .expect("启动 forge");
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(AGENT_ARG), "actual help: {stdout}");
    assert!(stdout.contains(AGENT_HELP), "actual help: {stdout}");
    assert!(stdout.contains(POSSIBLE_VALUES), "actual help: {stdout}");
}
