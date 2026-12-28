use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use forge_agents::{Agent, EXPERTS, render_expert};
use tempfile::TempDir;

struct IsolatedInstallSandbox {
    home: TempDir,
    project: TempDir,
    forge_root: TempDir,
    bin_dir: TempDir,
    claude_log: PathBuf,
}

impl IsolatedInstallSandbox {
    fn new() -> Self {
        let home = tempdir("forge-install-home-");
        let project = tempdir("forge-install-project-");
        let forge_root = tempdir("forge-install-root-");
        let bin_dir = tempdir("forge-install-bin-");

        let db_dir = forge_root.path().join("db").join("forge");
        must(fs::create_dir_all(&db_dir));
        must(fs::write(db_dir.join("forge.db"), []));

        let claude_log = bin_dir.path().join("claude-invocations.log");
        write_fake_claude(bin_dir.path());

        Self {
            home,
            project,
            forge_root,
            bin_dir,
            claude_log,
        }
    }

    fn run_install(&self, agent: &str) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_forge"));
        cmd.env_clear();
        #[cfg(windows)]
        for key in ["SystemRoot", "SystemDrive", "COMSPEC"] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        #[cfg(windows)]
        cmd.env("PATHEXT", ".CMD");
        cmd.env("PATH", self.bin_dir.path())
            .env("HOME", self.home.path())
            .env("USERPROFILE", self.home.path())
            .env("FORGE_HOME", self.forge_root.path())
            .env("CLAUDE_LOG", &self.claude_log)
            .current_dir(self.project.path())
            .args(["install", "--agent", agent]);
        must(cmd.output())
    }

    fn home_path(&self) -> &Path {
        self.home.path()
    }

    fn project_is_empty(&self) -> bool {
        must(fs::read_dir(self.project.path())).next().is_none()
    }

    fn claude_invocations(&self) -> String {
        match fs::read_to_string(&self.claude_log) {
            Ok(content) => content,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(err) => unreachable!("读取伪造 claude 日志失败：{err}"),
        }
    }
}

#[cfg(unix)]
fn write_fake_claude(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;

    let script = dir.join("claude");
    let body = "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$CLAUDE_LOG\"\nexit 0\n";
    must(fs::write(&script, body));
    must(fs::set_permissions(
        &script,
        fs::Permissions::from_mode(0o755),
    ));
}

#[cfg(windows)]
fn write_fake_claude(dir: &Path) {
    let script = dir.join("claude.cmd");
    let body = "@echo off\r\n>> \"%CLAUDE_LOG%\" echo %*\r\nexit /b 0\r\n";
    must(fs::write(&script, body));
}

fn code_reviewer_source() -> &'static str {
    match EXPERTS.iter().find(|(name, _)| *name == "code-reviewer") {
        Some((_, source)) => source,
        None => unreachable!("内置专家清单缺少 code-reviewer"),
    }
}

fn assert_install_succeeded(output: &Output, agent: &str) {
    assert_eq!(
        output.status.code(),
        Some(0),
        "forge install --agent {agent} 应成功退出；stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn must<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => unreachable!("前置步骤失败：{error:?}"),
    }
}

fn tempdir(prefix: &str) -> TempDir {
    must(tempfile::Builder::new().prefix(prefix).tempdir())
}

#[test]
fn install_claude_writes_code_reviewer_expert_in_isolated_home() {
    let sandbox = IsolatedInstallSandbox::new();
    let output = sandbox.run_install("claude");
    assert_install_succeeded(&output, "claude");

    let target = sandbox
        .home_path()
        .join(".claude")
        .join("agents")
        .join("code-reviewer.md");
    assert!(target.is_file(), "缺少目标文件：{}", target.display());

    let actual = must(fs::read_to_string(&target));
    let expected = must(render_expert(
        Agent::ClaudeCode.definition(),
        code_reviewer_source(),
    ));
    assert_eq!(actual, expected);

    let claude_log = sandbox.claude_invocations();
    assert!(
        claude_log.contains("mcp add --scope user forge"),
        "应通过隔离 claude shim 完成 MCP 登记，实际记录：{claude_log}"
    );
    assert!(!sandbox.home_path().join(".gemini").exists());
    assert!(!sandbox.home_path().join(".codex").exists());
    assert!(sandbox.project_is_empty());
}

#[test]
fn install_agy_writes_code_reviewer_expert_in_isolated_home() {
    let sandbox = IsolatedInstallSandbox::new();
    let output = sandbox.run_install("agy");
    assert_install_succeeded(&output, "agy");

    let target = sandbox
        .home_path()
        .join(".gemini")
        .join("config")
        .join("agents")
        .join("code-reviewer")
        .join("agent.md");
    assert!(target.is_file(), "缺少目标文件：{}", target.display());

    let actual = must(fs::read_to_string(&target));
    let expected = must(render_expert(
        Agent::Antigravity.definition(),
        code_reviewer_source(),
    ));
    assert_eq!(actual, expected);

    assert_eq!(sandbox.claude_invocations(), "");
    assert!(!sandbox.home_path().join(".claude").exists());
    assert!(!sandbox.home_path().join(".codex").exists());
    assert!(sandbox.project_is_empty());
}

#[test]
fn install_codex_writes_code_reviewer_expert_in_isolated_home() {
    let sandbox = IsolatedInstallSandbox::new();
    let output = sandbox.run_install("codex");
    assert_install_succeeded(&output, "codex");

    let target = sandbox
        .home_path()
        .join(".codex")
        .join("agents")
        .join("code-reviewer.toml");
    assert!(target.is_file(), "缺少目标文件：{}", target.display());

    let actual = must(fs::read_to_string(&target));
    let expected = must(render_expert(
        Agent::Codex.definition(),
        code_reviewer_source(),
    ));
    assert_eq!(actual, expected);

    assert_eq!(sandbox.claude_invocations(), "");
    assert!(!sandbox.home_path().join(".claude").exists());
    assert!(!sandbox.home_path().join(".gemini").exists());
    assert!(sandbox.project_is_empty());
}
