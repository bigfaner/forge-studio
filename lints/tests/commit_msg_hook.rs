use std::path::PathBuf;
use std::process::{Command, Output};

#[cfg(test)]
fn repo_root() -> PathBuf {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("manifest dir has parent")
        .to_path_buf();
    assert!(
        root.join("Cargo.toml").is_file() && root.join("githooks").is_dir(),
        "workspace root not found at {}",
        root.display()
    );
    root
}

#[cfg(test)]
fn hook_path() -> PathBuf {
    repo_root().join("githooks").join("commit-msg")
}

#[cfg(test)]
fn run_hook(cwd: &std::path::Path, msg_path: &std::path::Path, clear_path: bool) -> Option<Output> {
    let mut command = Command::new("sh");
    command
        .arg(hook_path())
        .arg(msg_path)
        .current_dir(cwd)
        .env_remove("RUSTUP_HOME")
        .env_remove("CARGO_HOME");
    if clear_path {
        command.env("PATH", "");
    }
    match command.output() {
        Ok(output) => Some(output),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => panic!("failed to run sh for hook: {err}"),
    }
}

#[cfg(test)]
fn write_msg_file(name: &str, line: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("commit-msg-hook-{}-{name}", std::process::id()));
    std::fs::write(&path, line).expect("write msg file");
    path
}

#[cfg(test)]
fn stderr_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
#[ignore = "只在校验器二进制或 githooks/commit-msg 变动后手动执行：cargo test -p forge-lints --test commit_msg_hook -- --ignored"]
fn hook_rejects_non_conforming_message_with_reason() {
    let msg = write_msg_file("bad.txt", "feat(nope): not allowed\n");
    let Some(output) = run_hook(&repo_root(), &msg, false) else {
        eprintln!("SKIP: sh unavailable on this host");
        return;
    };
    assert_ne!(output.status.code(), Some(0), "hook must reject");
    let stderr = stderr_text(&output);
    assert!(stderr.contains("提交被拒"), "stderr: {stderr}");
}

#[test]
#[ignore = "只在校验器二进制或 githooks/commit-msg 变动后手动执行：cargo test -p forge-lints --test commit_msg_hook -- --ignored"]
fn hook_rejects_when_validator_unavailable() {
    let msg = write_msg_file("unavailable.txt", "feat(forge-db): fine but no validator\n");
    let scratch = std::env::temp_dir().join(format!("commit-msg-hook-cwd-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("create scratch cwd");
    let Some(output) = run_hook(&scratch, &msg, true) else {
        eprintln!("SKIP: sh unavailable on this host");
        return;
    };
    assert_ne!(
        output.status.code(),
        Some(0),
        "fail-closed: missing validator must reject, not pass"
    );
    let stderr = stderr_text(&output);
    assert!(stderr.contains("提交被拒"), "stderr: {stderr}");
}

#[test]
#[ignore = "只在校验器二进制或 githooks/commit-msg 变动后手动执行：cargo test -p forge-lints --test commit_msg_hook -- --ignored"]
fn hook_accepts_conforming_message_via_prebuilt_binary() {
    let msg = write_msg_file("good.txt", "fix(forge-db): hook smoke probe\n");
    let Some(output) = run_hook(&repo_root(), &msg, false) else {
        eprintln!("SKIP: sh unavailable on this host");
        return;
    };
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        stderr_text(&output)
    );
}
