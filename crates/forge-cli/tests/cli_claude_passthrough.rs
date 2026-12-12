mod cli_aux_support;

use std::path::Path;
use std::process::Output;

use cli_aux_support::{TestSandbox, forge_cli_command, write_fake_claude};

#[cfg(test)]
fn captured_args(result_file: &Path) -> Vec<String> {
    let raw = std::fs::read_to_string(result_file).expect("read fake claude result file");
    raw.lines()
        .filter(|line| line.starts_with("arg="))
        .map(|line| line[4..].to_string())
        .collect()
}

#[cfg(test)]
fn run_claude(sandbox: &TestSandbox, passthrough_args: &[&str]) -> Output {
    let result_file = sandbox.root.join("result.txt");
    let mut cmd = forge_cli_command(&sandbox.root, Some(&result_file), None);
    cmd.arg("claude");
    for arg in passthrough_args {
        cmd.arg(arg);
    }
    let out = cmd.output().expect("run forge-cli claude");
    assert_eq!(
        out.status.code(),
        Some(0),
        "fake claude must exit 0 for passthrough capture"
    );
    out
}

#[cfg(test)]
#[test]
fn trailing_args_without_double_dash_pass_through_in_order_with_injection() {
    let sandbox = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    run_claude(&sandbox, &["-p", "hello world", "--model=opus", "extra"]);
    let result_file = sandbox.root.join("result.txt");
    let args = captured_args(&result_file);
    assert_eq!(
        args,
        vec![
            "--dangerously-skip-permissions",
            "-p",
            "hello world",
            "--model=opus",
            "extra",
        ]
    );
}

#[cfg(test)]
#[test]
fn double_dash_truncates_same_name_flags_and_passes_all_in_order() {
    let sandbox = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    run_claude(
        &sandbox,
        &[
            "--",
            "--help",
            "--dir",
            "/some/path",
            "--no-skip-permissions",
            "-p",
            "ok",
        ],
    );
    let result_file = sandbox.root.join("result.txt");
    let args = captured_args(&result_file);
    assert_eq!(
        args,
        vec![
            "--dangerously-skip-permissions",
            "--help",
            "--dir",
            "/some/path",
            "--no-skip-permissions",
            "-p",
            "ok",
        ]
    );
    assert!(
        !args.iter().any(|arg| arg == "--"),
        "-- itself must not reach the claude process"
    );
}

#[cfg(test)]
#[test]
fn combined_no_skip_then_double_dash_passes_all_as_user_args() {
    let sandbox = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    run_claude(
        &sandbox,
        &["--no-skip-permissions", "--", "--dir", "fake", "--help"],
    );
    let result_file = sandbox.root.join("result.txt");
    let args = captured_args(&result_file);
    assert_eq!(
        args,
        vec!["--dir", "fake", "--help"],
        "no injection flag and same-name flags pass through verbatim"
    );
    assert!(
        !args
            .iter()
            .any(|arg| arg == "--dangerously-skip-permissions")
    );
}
