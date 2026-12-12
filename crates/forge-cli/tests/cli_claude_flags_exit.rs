mod cli_aux_support;

use std::path::Path;
use std::process::Output;

use cli_aux_support::{TestSandbox, forge_cli_command, write_fake_claude};

const INJECTED_FLAG: &str = "--dangerously-skip-permissions";

#[cfg(test)]
fn captured_args(result_file: &Path) -> Vec<String> {
    let raw = match std::fs::read_to_string(result_file) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => panic!("read fake claude result file: {err}"),
    };
    raw.lines()
        .filter(|line| line.starts_with("arg="))
        .map(|line| line[4..].to_string())
        .collect()
}

#[cfg(test)]
fn run_claude(sandbox: &TestSandbox, fake_exit: Option<u32>, args: &[&str]) -> Output {
    let result_file = sandbox.root.join("result.txt");
    let mut cmd = forge_cli_command(&sandbox.root, Some(&result_file), fake_exit);
    cmd.arg("claude");
    for arg in args {
        cmd.arg(arg);
    }
    cmd.output().expect("run forge-cli claude")
}

#[cfg(test)]
#[test]
fn default_injects_skip_permissions_flag_without_args() {
    let sandbox = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    let out = run_claude(&sandbox, None, &[]);
    assert_eq!(out.status.code(), Some(0));
    let args = captured_args(&sandbox.root.join("result.txt"));
    assert_eq!(
        args.first(),
        Some(&INJECTED_FLAG.to_string()),
        "first captured arg must be the injected permission flag"
    );
    assert_eq!(args.len(), 1, "no extra args besides the injected flag");
}

#[cfg(test)]
#[test]
fn default_injects_skip_permissions_flag_before_user_args() {
    let sandbox = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    let out = run_claude(&sandbox, None, &["-p", "hi"]);
    assert_eq!(out.status.code(), Some(0));
    let args = captured_args(&sandbox.root.join("result.txt"));
    assert_eq!(args.first().map(String::as_str), Some(INJECTED_FLAG));
    assert_eq!(&args[1..], &["-p", "hi"]);
}

#[cfg(test)]
#[test]
fn no_skip_flag_disables_injection_without_args() {
    let sandbox = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    let out = run_claude(&sandbox, None, &["--no-skip-permissions"]);
    assert_eq!(out.status.code(), Some(0));
    let args = captured_args(&sandbox.root.join("result.txt"));
    assert!(
        !args.iter().any(|arg| arg == INJECTED_FLAG),
        "injected flag must not reach claude process"
    );
    assert!(args.is_empty(), "arg= list must be empty, got {args:?}");
}

#[cfg(test)]
#[test]
fn no_skip_flag_disables_injection_with_user_args() {
    let sandbox = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    let out = run_claude(&sandbox, None, &["--no-skip-permissions", "-p", "hi"]);
    assert_eq!(out.status.code(), Some(0));
    let args = captured_args(&sandbox.root.join("result.txt"));
    assert!(!args.iter().any(|arg| arg == INJECTED_FLAG));
    assert_eq!(args, vec!["-p", "hi"]);
}

#[cfg(test)]
#[test]
fn exit_code_zero_passes_through_verbatim() {
    let sandbox = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    let out = run_claude(&sandbox, Some(0), &[]);
    assert_eq!(out.status.code(), Some(0));
    assert!(
        out.stderr.is_empty(),
        "forge-cli must stay silent when child exits normally, stderr: {:?}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(test)]
#[test]
fn exit_code_42_passes_through_verbatim() {
    let sandbox = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    let out = run_claude(&sandbox, Some(42), &[]);
    assert_eq!(
        out.status.code(),
        Some(42),
        "forge-cli must return child exit code 42 unchanged"
    );
    assert!(
        out.stderr.is_empty(),
        "forge-cli must not add stderr noise on child exit, stderr: {:?}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(test)]
#[test]
fn exit_code_255_passes_through_verbatim() {
    let sandbox = TestSandbox::new();
    write_fake_claude(&sandbox.root);
    let out = run_claude(&sandbox, Some(255), &[]);
    assert_eq!(
        out.status.code(),
        Some(255),
        "forge-cli must return child exit code 255 unchanged"
    );
    assert!(
        out.stderr.is_empty(),
        "forge-cli must not add stderr noise on child exit, stderr: {:?}",
        String::from_utf8_lossy(&out.stderr)
    );
}
