mod cli_aux_support;

use std::path::{Path, PathBuf};
use std::process::Output;

use cli_aux_support::{TestSandbox, forge_command};

#[cfg(test)]
#[cfg(windows)]
const FAKE_AGY_CMD: &str = "@echo off\n>> \"%RESULT_FILE%\" echo cwd=%CD%\n:loop\nif \"%~1\"==\"\" goto done\n>> \"%RESULT_FILE%\" echo arg=%~1\nshift\ngoto loop\n:done\nexit /b 0\n";

#[cfg(test)]
#[cfg(unix)]
const FAKE_AGY_SH: &str = "#!/bin/sh\nprintf 'cwd=%s\\n' \"$(pwd)\" >> \"$RESULT_FILE\"\nfor a in \"$@\"; do\n  printf 'arg=%s\\n' \"$a\" >> \"$RESULT_FILE\"\ndone\nexit 0\n";

#[cfg(test)]
#[cfg(windows)]
fn write_fake_agy(dir: &Path) -> PathBuf {
    let script = dir.join("agy.cmd");
    let crlf = FAKE_AGY_CMD.replace('\n', "\r\n");
    std::fs::write(&script, crlf).expect("write fake agy.cmd");
    script
}

#[cfg(test)]
#[cfg(unix)]
fn write_fake_agy(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let script = dir.join("agy");
    std::fs::write(&script, FAKE_AGY_SH).expect("write fake agy");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
        .expect("chmod fake agy");
    script
}

#[cfg(test)]
fn read_result(result_file: &Path) -> Vec<String> {
    let raw = match std::fs::read_to_string(result_file) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => panic!("read fake agy result file: {err}"),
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
        .expect("fake agy must record its working directory")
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
fn run_agy(sandbox: &TestSandbox, args: &[String]) -> Output {
    let result_file = sandbox.root.join("result.txt");
    let mut cmd = forge_command(&sandbox.root, Some(&result_file), None);
    cmd.arg("agy");
    for arg in args {
        cmd.arg(arg);
    }
    let out = cmd.output().expect("run forge agy");
    assert_eq!(
        out.status.code(),
        Some(0),
        "fake agy must exit 0 for passthrough capture"
    );
    out
}

#[cfg(test)]
#[test]
fn help_prints_usage_exits_zero_and_never_starts_agy() {
    let sandbox = TestSandbox::new();
    let result_file = sandbox.root.join("result.txt");
    let mut cmd = forge_command(&sandbox.root, Some(&result_file), None);
    cmd.arg("agy").arg("--help");
    let out = cmd.output().expect("run forge agy --help");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "--help must exit 0");
    assert!(
        stdout.contains("Usage: forge agy") || stdout.contains("Usage: forge.exe agy"),
        "stdout must carry forge agy usage: {stdout}"
    );
    assert!(
        !stdout.contains("forge-cli"),
        "stdout must not contain legacy forge-cli name: {stdout}"
    );
    assert!(
        stdout.contains("--dir"),
        "usage must document --dir: {stdout}"
    );
    assert!(!result_file.exists(), "--help must not launch the fake agy");
}

#[cfg(test)]
#[test]
fn trailing_args_without_double_dash_pass_through_in_order_without_injection() {
    let sandbox = TestSandbox::new();
    write_fake_agy(&sandbox.root);
    let args: Vec<String> = ["-p", "hello world", "--model=opus", "extra"]
        .iter()
        .map(ToString::to_string)
        .collect();
    run_agy(&sandbox, &args);
    let result_file = sandbox.root.join("result.txt");
    let captured = captured_args(&result_file);
    assert_eq!(captured, vec!["-p", "hello world", "--model=opus", "extra"]);
    assert!(
        !captured
            .iter()
            .any(|arg| arg == "--dangerously-skip-permissions"),
        "agy launcher must not inject permission flags"
    );
}

#[cfg(test)]
#[test]
fn double_dash_args_pass_through_verbatim_in_order() {
    let sandbox = TestSandbox::new();
    write_fake_agy(&sandbox.root);
    let args: Vec<String> = ["--", "--help", "--dir", "/some/path", "-p", "ok"]
        .iter()
        .map(ToString::to_string)
        .collect();
    run_agy(&sandbox, &args);
    let result_file = sandbox.root.join("result.txt");
    let captured = captured_args(&result_file);
    assert_eq!(
        captured,
        vec!["--help", "--dir", "/some/path", "-p", "ok"],
        "same-name flags after -- reach agy verbatim in original order"
    );
    assert!(
        !captured.iter().any(|arg| arg == "--"),
        "-- itself must not reach agy"
    );
}

#[cfg(test)]
#[test]
fn existing_dir_becomes_working_directory_of_agy() {
    let sandbox = TestSandbox::new();
    write_fake_agy(&sandbox.root);
    let work_dir = sandbox.root.join("work");
    std::fs::create_dir(&work_dir).expect("create work dir");
    let args = vec![
        "--dir".to_string(),
        work_dir.to_string_lossy().to_string(),
        "chat".to_string(),
    ];
    run_agy(&sandbox, &args);
    let result_file = sandbox.root.join("result.txt");
    assert_eq!(
        normalize(Path::new(&captured_cwd(&result_file))),
        normalize(&work_dir),
        "agy must start with --dir target as its working directory"
    );
}

#[cfg(test)]
#[test]
fn missing_dir_defaults_to_launcher_working_directory() {
    let sandbox = TestSandbox::new();
    write_fake_agy(&sandbox.root);
    run_agy(&sandbox, &[]);
    let result_file = sandbox.root.join("result.txt");
    let expected = std::env::current_dir().expect("test process cwd");
    assert_eq!(
        normalize(Path::new(&captured_cwd(&result_file))),
        normalize(&expected),
        "without --dir agy must start in the launcher's working directory"
    );
}
