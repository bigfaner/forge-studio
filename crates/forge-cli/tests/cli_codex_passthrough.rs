mod cli_aux_support;

use std::path::{Path, PathBuf};
use std::process::Output;

use cli_aux_support::{TestSandbox, forge_command};

#[cfg(test)]
#[cfg(windows)]
const FAKE_CODEX_CMD: &str = "@echo off\n>> \"%RESULT_FILE%\" echo cwd=%CD%\n:loop\nif \"%~1\"==\"\" goto done\n>> \"%RESULT_FILE%\" echo arg=%~1\nshift\ngoto loop\n:done\nexit /b 0\n";

#[cfg(test)]
#[cfg(unix)]
const FAKE_CODEX_SH: &str = "#!/bin/sh\nprintf 'cwd=%s\\n' \"$(pwd)\" >> \"$RESULT_FILE\"\nfor a in \"$@\"; do\n  printf 'arg=%s\\n' \"$a\" >> \"$RESULT_FILE\"\ndone\nexit 0\n";

#[cfg(test)]
#[cfg(windows)]
fn write_fake_codex(dir: &Path) -> PathBuf {
    let script = dir.join("codex.cmd");
    let crlf = FAKE_CODEX_CMD.replace('\n', "\r\n");
    std::fs::write(&script, crlf).expect("write fake codex.cmd");
    script
}

#[cfg(test)]
#[cfg(unix)]
fn write_fake_codex(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let script = dir.join("codex");
    std::fs::write(&script, FAKE_CODEX_SH).expect("write fake codex");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
        .expect("chmod fake codex");
    script
}

#[cfg(test)]
fn read_result(result_file: &Path) -> Vec<String> {
    let raw = match std::fs::read_to_string(result_file) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => panic!("read fake codex result file: {err}"),
    };
    raw.lines().map(str::to_owned).collect()
}

#[cfg(test)]
fn captured_args(result_file: &Path) -> Vec<String> {
    read_result(result_file)
        .iter()
        .filter_map(|line| line.strip_prefix("arg=").map(str::to_owned))
        .collect()
}

#[cfg(test)]
fn captured_cwd(result_file: &Path) -> String {
    read_result(result_file)
        .into_iter()
        .find_map(|line| line.strip_prefix("cwd=").map(str::to_owned))
        .expect("fake codex must record its working directory")
}

#[cfg(test)]
fn normalize(path: &Path) -> String {
    let raw = path
        .canonicalize()
        .expect("canonicalize path")
        .to_string_lossy()
        .to_string();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    stripped.to_lowercase()
}

#[cfg(test)]
fn run_codex(sandbox: &TestSandbox, args: &[String]) -> Output {
    let result_file = sandbox.root.join("result.txt");
    let mut cmd = forge_command(&sandbox.root, Some(&result_file), None);
    cmd.arg("codex");
    for arg in args {
        cmd.arg(arg);
    }
    let out = cmd.output().expect("run forge codex");
    assert_eq!(
        out.status.code(),
        Some(0),
        "fake codex must exit 0 for passthrough capture"
    );
    out
}

#[cfg(test)]
#[test]
fn help_prints_usage_exits_zero_and_never_starts_codex() {
    let sandbox = TestSandbox::new();
    let result_file = sandbox.root.join("result.txt");
    let mut cmd = forge_command(&sandbox.root, Some(&result_file), None);
    cmd.arg("codex").arg("--help");
    let out = cmd.output().expect("run forge codex --help");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "--help must exit 0");
    assert!(
        stdout.contains("Usage: forge codex") || stdout.contains("Usage: forge.exe codex"),
        "stdout must carry forge codex usage: {stdout}"
    );
    assert!(
        !stdout.contains("forge-cli"),
        "stdout must not contain legacy forge-cli name: {stdout}"
    );
    assert!(
        stdout.contains("--dir"),
        "usage must document --dir: {stdout}"
    );
    assert!(
        !result_file.exists(),
        "--help must not launch the fake codex"
    );
}

#[cfg(test)]
#[test]
fn trailing_args_without_double_dash_pass_through_in_order_without_injection() {
    let sandbox = TestSandbox::new();
    write_fake_codex(&sandbox.root);
    let args: Vec<String> = ["-m", "o3", "hello world", "--sandbox=read-only"]
        .iter()
        .map(ToString::to_string)
        .collect();
    run_codex(&sandbox, &args);
    let result_file = sandbox.root.join("result.txt");
    let captured = captured_args(&result_file);
    assert_eq!(
        captured,
        vec!["-m", "o3", "hello world", "--sandbox=read-only"]
    );
    assert!(
        !captured
            .iter()
            .any(|arg| arg == "--dangerously-bypass-approvals-and-sandbox"),
        "codex launcher must not inject permission bypass flags"
    );
}

#[cfg(test)]
#[test]
fn double_dash_args_pass_through_verbatim_in_order() {
    let sandbox = TestSandbox::new();
    write_fake_codex(&sandbox.root);
    let args: Vec<String> = ["--", "--help", "--dir", "/some/path", "-m", "o3"]
        .iter()
        .map(ToString::to_string)
        .collect();
    run_codex(&sandbox, &args);
    let result_file = sandbox.root.join("result.txt");
    let captured = captured_args(&result_file);
    assert_eq!(
        captured,
        vec!["--help", "--dir", "/some/path", "-m", "o3"],
        "same-name flags after -- reach codex verbatim in original order"
    );
    assert!(
        !captured.iter().any(|arg| arg == "--"),
        "-- itself must not reach codex"
    );
}

#[cfg(test)]
#[test]
fn existing_dir_becomes_working_directory_of_codex() {
    let sandbox = TestSandbox::new();
    write_fake_codex(&sandbox.root);
    let work_dir = sandbox.root.join("work");
    std::fs::create_dir(&work_dir).expect("create work dir");
    let args = vec![
        "--dir".to_string(),
        work_dir.to_string_lossy().to_string(),
        "exec".to_string(),
    ];
    run_codex(&sandbox, &args);
    let result_file = sandbox.root.join("result.txt");
    assert_eq!(
        normalize(Path::new(&captured_cwd(&result_file))),
        normalize(&work_dir),
        "codex must start with --dir target as its working directory"
    );
}

#[cfg(test)]
#[test]
fn missing_dir_defaults_to_launcher_working_directory() {
    let sandbox = TestSandbox::new();
    write_fake_codex(&sandbox.root);
    run_codex(&sandbox, &[]);
    let result_file = sandbox.root.join("result.txt");
    let expected = std::env::current_dir().expect("test process cwd");
    assert_eq!(
        normalize(Path::new(&captured_cwd(&result_file))),
        normalize(&expected),
        "without --dir codex must start in the launcher's working directory"
    );
}
