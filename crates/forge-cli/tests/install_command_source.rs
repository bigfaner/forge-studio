//! `forge install` 写入各宿主的 `command` 只取进程可执行路径：
//! 不读 `studio-settings.json` 的 `forge_cli_path`，不看 `FORGE_CLI_PATH`。

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

struct Sandbox {
    home: TempDir,
    project: TempDir,
    forge_root: TempDir,
}

impl Sandbox {
    fn new() -> Self {
        let sandbox = Self {
            home: tempdir("home"),
            project: tempdir("project"),
            forge_root: tempdir("forge-root"),
        };
        let db_dir = sandbox.forge_root.path().join("db").join("forge");
        must(std::fs::create_dir_all(&db_dir));
        must(std::fs::write(db_dir.join("forge.db"), []));
        sandbox
    }

    fn decoy_forge(&self) -> PathBuf {
        let path = self.forge_root.path().join("decoy").join(forge_exe_name());
        must(std::fs::create_dir_all(must_opt(path.parent())));
        must(std::fs::write(&path, b"decoy"));
        assert_ne!(must(std::fs::canonicalize(&path)), expected_command());
        path
    }

    fn preset_settings_forge_cli_path(&self) {
        must(std::fs::write(
            self.forge_root.path().join("studio-settings.json"),
            serde_json::json!({ "forge_cli_path": self.decoy_forge() }).to_string(),
        ));
    }

    fn install(&self, env_forge_cli_path: Option<&Path>) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_forge"));
        cmd.env_clear();
        #[cfg(windows)]
        for key in ["SystemRoot", "SystemDrive", "COMSPEC"] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        cmd.env("HOME", self.home.path())
            .env("USERPROFILE", self.home.path())
            .env("FORGE_HOME", self.forge_root.path())
            .current_dir(self.project.path())
            .args(["install", "--agent", "agy", "--scope", "project"]);
        if let Some(decoy) = env_forge_cli_path {
            cmd.env("FORGE_CLI_PATH", decoy);
        }
        must(cmd.output())
    }

    fn written_command(&self) -> String {
        let text = must(std::fs::read_to_string(
            self.project.path().join(".agents").join("mcp_config.json"),
        ));
        let json: serde_json::Value = must(serde_json::from_str(&text));
        must_opt(json["mcpServers"]["forge"]["command"].as_str()).to_owned()
    }
}

fn must<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => unreachable!("前置步骤失败：{error:?}"),
    }
}

fn must_opt<T>(value: Option<T>) -> T {
    value.unwrap_or_else(|| unreachable!("前置步骤返回空值"))
}

fn tempdir(label: &str) -> TempDir {
    must(tempfile::Builder::new().prefix(label).tempdir())
}

fn forge_exe_name() -> &'static str {
    if cfg!(windows) { "forge.exe" } else { "forge" }
}

fn expected_command() -> PathBuf {
    must(std::fs::canonicalize(env!("CARGO_BIN_EXE_forge")))
}

fn assert_success(out: &Output) {
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn assert_command_is_current_exe(written: &str) {
    assert_eq!(must(std::fs::canonicalize(written)), expected_command());
}

#[test]
fn baseline_command_is_current_exe() {
    let sandbox = Sandbox::new();
    let out = sandbox.install(None);
    assert_success(&out);
    assert_command_is_current_exe(&sandbox.written_command());
}

#[test]
fn settings_forge_cli_path_pointing_to_another_forge_leaves_command_unchanged() {
    let sandbox = Sandbox::new();
    sandbox.preset_settings_forge_cli_path();
    let out = sandbox.install(None);
    assert_success(&out);
    assert_command_is_current_exe(&sandbox.written_command());
}

#[test]
fn forge_cli_path_env_pointing_to_another_forge_leaves_command_unchanged() {
    let sandbox = Sandbox::new();
    let out = sandbox.install(Some(&sandbox.decoy_forge()));
    assert_success(&out);
    assert_command_is_current_exe(&sandbox.written_command());
}
