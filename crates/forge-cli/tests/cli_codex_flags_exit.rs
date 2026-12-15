mod cli_aux_support;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use cli_aux_support::{TestSandbox, forge_command};

#[cfg(test)]
#[cfg(windows)]
const FAKE_CODEX_CMD: &str =
    "@echo off\n>> \"%RESULT_FILE%\" echo started\nexit /b %CODEX_FAKE_EXIT%\n";

#[cfg(test)]
#[cfg(windows)]
const BROKEN_CODEX_BYTES: &[u8] = b"MZ not-a-real-executable";

#[cfg(test)]
#[cfg(unix)]
const FAKE_CODEX_SH: &str =
    "#!/bin/sh\nprintf 'started\\n' >> \"$RESULT_FILE\"\nexit \"$CODEX_FAKE_EXIT\"\n";

#[cfg(test)]
#[cfg(unix)]
const BROKEN_CODEX_SH: &str = "#!/nonexistent/forge-test-interpreter\n";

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
#[cfg(windows)]
fn write_broken_codex(dir: &Path) -> PathBuf {
    let script = dir.join("codex.exe");
    std::fs::write(&script, BROKEN_CODEX_BYTES).expect("write broken codex.exe");
    script
}

#[cfg(test)]
#[cfg(unix)]
fn write_broken_codex(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let script = dir.join("codex");
    std::fs::write(&script, BROKEN_CODEX_SH).expect("write broken codex");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
        .expect("chmod broken codex");
    script
}

#[cfg(test)]
fn base_command(sandbox: &TestSandbox, result_file: &Path) -> std::process::Command {
    let mut cmd = forge_command(&sandbox.root, Some(result_file), None);
    cmd.env("CODEX_FAKE_EXIT", "0");
    cmd
}

#[cfg(test)]
fn run_codex(sandbox: &TestSandbox, args: &[&str]) -> Output {
    let mut cmd = base_command(sandbox, &sandbox.root.join("result.txt"));
    cmd.arg("codex");
    for arg in args {
        cmd.arg(arg);
    }
    cmd.output().expect("run forge codex")
}

#[cfg(test)]
#[cfg(windows)]
fn run_codex_resolving_exe(sandbox: &TestSandbox) -> Output {
    let mut cmd = base_command(sandbox, &sandbox.root.join("result.txt"));
    cmd.env("PATHEXT", ".COM;.EXE;.BAT;.CMD");
    cmd.arg("codex");
    cmd.output().expect("run forge codex")
}

#[cfg(test)]
#[cfg(not(windows))]
fn run_codex_resolving_exe(sandbox: &TestSandbox) -> Output {
    run_codex(sandbox, &[])
}

#[cfg(test)]
fn stderr_text(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).to_string()
}

#[cfg(test)]
fn assert_codex_not_started(sandbox: &TestSandbox, out: &Output, why: &str) {
    let result_file = sandbox.root.join("result.txt");
    assert!(
        !result_file.exists(),
        "{why}: fake codex must not run, result file exists: {}",
        result_file.display()
    );
    assert_ne!(out.status.code(), Some(0), "{why}: must exit non-zero");
}

#[cfg(test)]
fn run_install_cmd(home: &Path, project: &Path, path_dir: &Path, args: &[&str]) -> Output {
    let mut cmd = forge_command(path_dir, None, None);
    cmd.current_dir(project);
    cmd.env("USERPROFILE", home).env("HOME", home);
    cmd.args(args);
    cmd.output().expect("run forge install/uninstall")
}

#[cfg(test)]
#[test]
fn missing_dir_fails_without_starting_codex() {
    let sandbox = TestSandbox::new();
    write_fake_codex(&sandbox.root);
    let missing = sandbox.root.join("no-such-dir");
    let arg = missing.to_string_lossy().to_string();
    let out = run_codex(&sandbox, &["--dir", &arg]);
    assert_codex_not_started(&sandbox, &out, "--dir pointing at a missing path");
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
fn dir_pointing_at_file_fails_without_starting_codex() {
    let sandbox = TestSandbox::new();
    write_fake_codex(&sandbox.root);
    let file = sandbox.root.join("plain-file.txt");
    std::fs::write(&file, b"x").expect("write plain file");
    let arg = file.to_string_lossy().to_string();
    let out = run_codex(&sandbox, &["--dir", &arg]);
    assert_codex_not_started(&sandbox, &out, "--dir pointing at a non-directory");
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
fn codex_missing_from_path_and_pathext_fails_without_starting_any_process() {
    let sandbox = TestSandbox::new();
    let out = run_codex(&sandbox, &[]);
    assert_codex_not_started(&sandbox, &out, "codex absent from PATH and PATHEXT");
    let stderr = stderr_text(&out);
    assert!(
        stderr.contains("Codex CLI"),
        "missing-codex error must prompt installing Codex CLI: {stderr}"
    );
}

#[cfg(test)]
#[test]
fn codex_missing_with_dir_fails_before_any_process() {
    let sandbox = TestSandbox::new();
    let work = sandbox.root.join("work");
    std::fs::create_dir(&work).expect("create work dir");
    let arg = work.to_string_lossy().to_string();
    let out = run_codex(&sandbox, &["--dir", &arg]);
    assert_codex_not_started(&sandbox, &out, "valid --dir but codex absent from PATH");
    assert!(
        stderr_text(&out).contains("Codex CLI"),
        "missing-codex error must prompt installing Codex CLI"
    );
}

#[cfg(test)]
#[test]
fn exit_code_zero_passes_through_verbatim() {
    let sandbox = TestSandbox::new();
    write_fake_codex(&sandbox.root);
    let result_file = sandbox.root.join("result.txt");
    let mut cmd = base_command(&sandbox, &result_file);
    cmd.arg("codex");
    let out = cmd.output().expect("run forge codex");
    assert_eq!(
        out.status.code(),
        Some(0),
        "codex exit 0 must be returned unchanged, stderr: {}",
        stderr_text(&out)
    );
    assert!(result_file.exists(), "fake codex must have run");
}

#[cfg(test)]
#[test]
fn exit_code_42_passes_through_verbatim() {
    let sandbox = TestSandbox::new();
    write_fake_codex(&sandbox.root);
    let result_file = sandbox.root.join("result.txt");
    let mut cmd = base_command(&sandbox, &result_file);
    cmd.env("CODEX_FAKE_EXIT", "42");
    cmd.arg("codex");
    let out = cmd.output().expect("run forge codex");
    assert_eq!(
        out.status.code(),
        Some(42),
        "codex exit 42 must be returned unchanged, stderr: {}",
        stderr_text(&out)
    );
    assert!(
        stderr_text(&out).trim().is_empty(),
        "forge must stay silent when codex exits normally, stderr: {}",
        stderr_text(&out)
    );
}

#[cfg(test)]
#[test]
fn exit_code_255_passes_through_verbatim() {
    let sandbox = TestSandbox::new();
    write_fake_codex(&sandbox.root);
    let result_file = sandbox.root.join("result.txt");
    let mut cmd = base_command(&sandbox, &result_file);
    cmd.env("CODEX_FAKE_EXIT", "255");
    cmd.arg("codex");
    let out = cmd.output().expect("run forge codex");
    assert_eq!(
        out.status.code(),
        Some(255),
        "codex exit 255 must be returned unchanged, stderr: {}",
        stderr_text(&out)
    );
    assert!(
        stderr_text(&out).trim().is_empty(),
        "forge must stay silent when codex exits normally, stderr: {}",
        stderr_text(&out)
    );
}

#[cfg(test)]
#[test]
fn spawn_failure_exits_non_zero_with_reason() {
    let sandbox = TestSandbox::new();
    write_broken_codex(&sandbox.root);
    let out = run_codex_resolving_exe(&sandbox);
    let stderr = stderr_text(&out);
    assert_ne!(
        out.status.code(),
        Some(0),
        "spawn failure must exit non-zero, stderr: {stderr}"
    );
    assert!(
        stderr.contains("codex failed:"),
        "spawn failure must report through the launcher's error channel: {stderr}"
    );
    assert!(
        stderr.contains("启动") && stderr.contains("失败"),
        "spawn failure must state that starting codex failed, with the cause: {stderr}"
    );
    let result_file = sandbox.root.join("result.txt");
    assert!(
        !result_file.exists(),
        "broken codex must never run, result file exists: {}",
        result_file.display()
    );
}

#[cfg(test)]
#[test]
fn spawn_failure_reason_names_the_resolved_program() {
    let sandbox = TestSandbox::new();
    let broken = write_broken_codex(&sandbox.root);
    let out = run_codex_resolving_exe(&sandbox);
    let stderr = stderr_text(&out);
    let expected_name = broken
        .file_name()
        .expect("broken codex file name")
        .to_string_lossy()
        .to_string();
    assert!(
        stderr.contains(&expected_name),
        "spawn failure stderr must name the resolved codex program {expected_name}: {stderr}"
    );
}

#[cfg(test)]
#[test]
fn install_and_uninstall_codex_accept_user_and_project_scopes() {
    let sandbox = TestSandbox::new();
    let home = sandbox.root.join("home");
    let project = sandbox.root.join("project");
    std::fs::create_dir_all(&home).expect("create home dir");
    std::fs::create_dir_all(&project).expect("create project dir");

    let user_install = run_install_cmd(
        &home,
        &project,
        &sandbox.root,
        &["install", "--agent", "codex", "--scope", "user"],
    );
    assert_eq!(
        user_install.status.code(),
        Some(0),
        "user install failed: {}",
        stderr_text(&user_install)
    );
    assert!(home.join(".codex").join("config.toml").is_file());
    assert!(home.join(".codex").join("AGENTS.md").is_file());

    let user_uninstall = run_install_cmd(
        &home,
        &project,
        &sandbox.root,
        &["uninstall", "--agent", "codex", "--scope", "user"],
    );
    assert_eq!(
        user_uninstall.status.code(),
        Some(0),
        "user uninstall failed: {}",
        stderr_text(&user_uninstall)
    );
    assert!(!home.join(".codex").join("AGENTS.md").exists());

    let project_install = run_install_cmd(
        &home,
        &project,
        &sandbox.root,
        &["install", "--agent", "codex", "--scope", "project"],
    );
    assert_eq!(
        project_install.status.code(),
        Some(0),
        "project install failed: {}",
        stderr_text(&project_install)
    );
    assert!(project.join(".codex").join("config.toml").is_file());
    assert!(
        project
            .join(".agents")
            .join("skills")
            .join("grilling")
            .join("SKILL.md")
            .is_file()
    );
    assert!(
        project
            .join(".codex")
            .join("agents")
            .join("task-reviewer.toml")
            .is_file()
    );

    let project_uninstall = run_install_cmd(
        &home,
        &project,
        &sandbox.root,
        &["uninstall", "--agent", "codex", "--scope", "project"],
    );
    assert_eq!(
        project_uninstall.status.code(),
        Some(0),
        "project uninstall failed: {}",
        stderr_text(&project_uninstall)
    );
    assert!(
        !project
            .join(".agents")
            .join("skills")
            .join("grilling")
            .exists()
    );
    assert!(
        !project
            .join(".codex")
            .join("agents")
            .join("task-reviewer.toml")
            .exists()
    );
}

#[cfg(test)]
#[test]
fn hook_codex_short_circuits_all_four_entries_with_zero_exit_and_empty_stdout() {
    let sandbox = TestSandbox::new();
    let forge_home = sandbox.root.join("uncreated-forge-home");
    for entry in ["pre-tool-use", "worker-start", "worker-stop", "stop"] {
        let mut cmd = forge_command(&sandbox.root, None, None);
        cmd.args(["hook", entry, "--agent", "codex"])
            .env("FORGE_HOME", &forge_home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().expect("spawn forge hook");
        {
            let mut pipe = child.stdin.take().expect("stdin piped");
            pipe.write_all(b"not-json").expect("write invalid stdin");
        }
        let out = child.wait_with_output().expect("wait forge hook");
        assert_eq!(
            out.status.code(),
            Some(0),
            "hook {entry} --agent codex must exit 0, stderr: {}",
            stderr_text(&out)
        );
        assert!(
            out.stdout.is_empty(),
            "hook {entry} --agent codex stdout must be empty, got: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        let stderr = stderr_text(&out);
        assert!(
            stderr.contains("Codex") && stderr.contains("尚未接入"),
            "hook {entry} --agent codex stderr must explain Codex hooks are unsupported: {stderr}"
        );
    }
    assert!(
        !forge_home.exists(),
        "hook --agent codex must short-circuit before creating or opening FORGE_HOME"
    );
}
