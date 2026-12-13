mod cli_aux_support;

use std::path::{Path, PathBuf};
use std::process::Output;

use cli_aux_support::{TestSandbox, forge_cli_command};

#[cfg(test)]
#[cfg(windows)]
const FAKE_AGY_CMD: &str =
    "@echo off\n>> \"%RESULT_FILE%\" echo started\nexit /b %AGY_FAKE_EXIT%\n";

#[cfg(test)]
#[cfg(windows)]
const BROKEN_AGY_BYTES: &[u8] = b"MZ not-a-real-executable";

#[cfg(test)]
#[cfg(unix)]
const FAKE_AGY_SH: &str =
    "#!/bin/sh\nprintf 'started\\n' >> \"$RESULT_FILE\"\nexit \"$AGY_FAKE_EXIT\"\n";

#[cfg(test)]
#[cfg(unix)]
const BROKEN_AGY_SH: &str = "#!/nonexistent/forge-test-interpreter\n";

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
#[cfg(windows)]
fn write_broken_agy(dir: &Path) -> PathBuf {
    let script = dir.join("agy.exe");
    std::fs::write(&script, BROKEN_AGY_BYTES).expect("write broken agy.exe");
    script
}

#[cfg(test)]
#[cfg(unix)]
fn write_broken_agy(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let script = dir.join("agy");
    std::fs::write(&script, BROKEN_AGY_SH).expect("write broken agy");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
        .expect("chmod broken agy");
    script
}

#[cfg(test)]
fn base_command(sandbox: &TestSandbox, result_file: &Path) -> std::process::Command {
    let mut cmd = forge_cli_command(&sandbox.root, Some(result_file), None);
    cmd.env("AGY_FAKE_EXIT", "0");
    cmd
}

#[cfg(test)]
fn run_agy(sandbox: &TestSandbox, args: &[&str]) -> Output {
    let mut cmd = base_command(sandbox, &sandbox.root.join("result.txt"));
    cmd.arg("agy");
    for arg in args {
        cmd.arg(arg);
    }
    cmd.output().expect("run forge-cli agy")
}

#[cfg(test)]
#[cfg(windows)]
fn run_agy_resolving_exe(sandbox: &TestSandbox) -> Output {
    let mut cmd = base_command(sandbox, &sandbox.root.join("result.txt"));
    cmd.env("PATHEXT", ".COM;.EXE;.BAT;.CMD");
    cmd.arg("agy");
    cmd.output().expect("run forge-cli agy")
}

#[cfg(test)]
#[cfg(not(windows))]
fn run_agy_resolving_exe(sandbox: &TestSandbox) -> Output {
    run_agy(sandbox, &[])
}

#[cfg(test)]
fn stderr_text(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

#[cfg(test)]
fn assert_agy_not_started(sandbox: &TestSandbox, out: &Output, why: &str) {
    let result_file = sandbox.root.join("result.txt");
    assert!(
        !result_file.exists(),
        "{why}: fake agy must not run, result file exists: {}",
        result_file.display()
    );
    assert_ne!(out.status.code(), Some(0), "{why}: must exit non-zero");
}

#[cfg(test)]
#[test]
fn missing_dir_fails_without_starting_agy() {
    let sandbox = TestSandbox::new();
    write_fake_agy(&sandbox.root);
    let missing = sandbox.root.join("no-such-dir");
    let arg = missing.to_string_lossy().to_string();
    let out = run_agy(&sandbox, &["--dir", &arg]);
    assert_agy_not_started(&sandbox, &out, "--dir pointing at a missing path");
    let stderr = stderr_text(&out);
    assert!(
        stderr.contains(&arg),
        "stderr must name the rejected --dir path: {stderr}"
    );
    assert!(
        stderr.contains("不存在") || stderr.contains("No such") || stderr.contains("not"),
        "stderr must explain the path is missing: {stderr}"
    );
}

#[cfg(test)]
#[test]
fn dir_pointing_at_file_fails_without_starting_agy() {
    let sandbox = TestSandbox::new();
    write_fake_agy(&sandbox.root);
    let file = sandbox.root.join("plain-file.txt");
    std::fs::write(&file, b"x").expect("write plain file");
    let arg = file.to_string_lossy().to_string();
    let out = run_agy(&sandbox, &["--dir", &arg]);
    assert_agy_not_started(&sandbox, &out, "--dir pointing at a non-directory");
    let stderr = stderr_text(&out);
    assert!(
        stderr.contains(&arg),
        "stderr must name the rejected --dir path: {stderr}"
    );
    assert!(
        stderr.contains("不是目录") || stderr.contains("not a directory"),
        "stderr must explain the path is not a directory: {stderr}"
    );
}

#[cfg(test)]
#[test]
fn agy_missing_from_path_and_pathext_fails_without_starting_any_process() {
    let sandbox = TestSandbox::new();
    let out = run_agy(&sandbox, &[]);
    assert_agy_not_started(&sandbox, &out, "agy absent from PATH and PATHEXT");
    let stderr = stderr_text(&out);
    assert!(
        stderr.contains("agy install"),
        "missing-agy error must suggest running `agy install`: {stderr}"
    );
}

#[cfg(test)]
#[test]
fn agy_missing_with_dir_fails_before_any_process() {
    let sandbox = TestSandbox::new();
    let work = sandbox.root.join("work");
    std::fs::create_dir(&work).expect("create work dir");
    let arg = work.to_string_lossy().to_string();
    let out = run_agy(&sandbox, &["--dir", &arg]);
    assert_agy_not_started(&sandbox, &out, "valid --dir but agy absent from PATH");
    assert!(
        stderr_text(&out).contains("agy install"),
        "missing-agy error must suggest running `agy install`"
    );
}

#[cfg(test)]
#[test]
fn exit_code_zero_passes_through_verbatim() {
    let sandbox = TestSandbox::new();
    write_fake_agy(&sandbox.root);
    let result_file = sandbox.root.join("result.txt");
    let mut cmd = base_command(&sandbox, &result_file);
    cmd.arg("agy");
    let out = cmd.output().expect("run forge-cli agy");
    assert_eq!(
        out.status.code(),
        Some(0),
        "agy exit 0 must be returned unchanged, stderr: {}",
        stderr_text(&out)
    );
    assert!(result_file.exists(), "fake agy must have run");
}

#[cfg(test)]
#[test]
fn exit_code_42_passes_through_verbatim() {
    let sandbox = TestSandbox::new();
    write_fake_agy(&sandbox.root);
    let result_file = sandbox.root.join("result.txt");
    let mut cmd = base_command(&sandbox, &result_file);
    cmd.env("AGY_FAKE_EXIT", "42");
    cmd.arg("agy");
    let out = cmd.output().expect("run forge-cli agy");
    assert_eq!(
        out.status.code(),
        Some(42),
        "agy exit 42 must be returned unchanged, stderr: {}",
        stderr_text(&out)
    );
    assert!(
        stderr_text(&out).trim().is_empty(),
        "forge-cli must stay silent when agy exits normally, stderr: {}",
        stderr_text(&out)
    );
}

#[cfg(test)]
#[test]
fn exit_code_255_passes_through_verbatim() {
    let sandbox = TestSandbox::new();
    write_fake_agy(&sandbox.root);
    let result_file = sandbox.root.join("result.txt");
    let mut cmd = base_command(&sandbox, &result_file);
    cmd.env("AGY_FAKE_EXIT", "255");
    cmd.arg("agy");
    let out = cmd.output().expect("run forge-cli agy");
    assert_eq!(
        out.status.code(),
        Some(255),
        "agy exit 255 must be returned unchanged, stderr: {}",
        stderr_text(&out)
    );
    assert!(
        stderr_text(&out).trim().is_empty(),
        "forge-cli must stay silent when agy exits normally, stderr: {}",
        stderr_text(&out)
    );
}

#[cfg(test)]
#[test]
fn spawn_failure_exits_non_zero_with_reason() {
    let sandbox = TestSandbox::new();
    write_broken_agy(&sandbox.root);
    let out = run_agy_resolving_exe(&sandbox);
    let stderr = stderr_text(&out);
    assert_ne!(
        out.status.code(),
        Some(0),
        "spawn failure must exit non-zero, stderr: {stderr}"
    );
    assert!(
        stderr.contains("agy failed:"),
        "spawn failure must report through the launcher's error channel: {stderr}"
    );
    assert!(
        stderr.contains("启动") && stderr.contains("失败"),
        "spawn failure must state that starting agy failed, with the cause: {stderr}"
    );
    let result_file = sandbox.root.join("result.txt");
    assert!(
        !result_file.exists(),
        "broken agy must never run, result file exists: {}",
        result_file.display()
    );
}

#[cfg(test)]
#[test]
fn spawn_failure_reason_names_the_resolved_program() {
    let sandbox = TestSandbox::new();
    let broken = write_broken_agy(&sandbox.root);
    let out = run_agy_resolving_exe(&sandbox);
    let stderr = stderr_text(&out);
    let expected_name = broken
        .file_name()
        .expect("broken agy file name")
        .to_string_lossy()
        .to_string();
    assert!(
        stderr.contains(&expected_name),
        "spawn failure stderr must name the resolved agy program {expected_name}: {stderr}"
    );
}
