//! `forge install` 的组合根以 `discover_forge_home` 发现的根驱动 MCP 登记与自定义条目：
//! `command` 只取进程可执行路径（不读 `studio-settings.json` 的 `forge_cli_path`、不看 `FORGE_CLI_PATH`），
//! env `FORGE_HOME` 取 forge 根而非 HOME，自定义技能只从 forge 根读取，根定位失败零落盘。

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
        let mut cmd = self.forge_command(&["install", "--agent", "agy", "--scope", "project"]);
        if let Some(decoy) = env_forge_cli_path {
            cmd.env("FORGE_CLI_PATH", decoy);
        }
        must(cmd.output())
    }

    fn forge_command(&self, args: &[&str]) -> Command {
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
            .args(args);
        cmd
    }

    fn command_env(&self, key: &str) -> String {
        let text = must(std::fs::read_to_string(
            self.project.path().join(".agents").join("mcp_config.json"),
        ));
        let json: serde_json::Value = must(serde_json::from_str(&text));
        must_opt(json["mcpServers"]["forge"]["env"][key].as_str()).to_owned()
    }

    fn written_command(&self) -> String {
        let text = must(std::fs::read_to_string(
            self.project.path().join(".agents").join("mcp_config.json"),
        ));
        let json: serde_json::Value = must(serde_json::from_str(&text));
        must_opt(json["mcpServers"]["forge"]["command"].as_str()).to_owned()
    }
}

fn custom_skill(root: &Path, name: &str) {
    let dir = root.join("capabilities").join("skills").join(name);
    must(std::fs::create_dir_all(&dir));
    must(std::fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: 示例\n---\n正文\n"),
    ));
}

fn skill_installed(root: &Path, name: &str) -> bool {
    root.join(".agents")
        .join("skills")
        .join(name)
        .join("SKILL.md")
        .is_file()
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

#[test]
fn mcp_env_forge_home_is_discovered_forge_root() {
    let sandbox = Sandbox::new();
    let out = sandbox.install(None);
    assert_success(&out);
    assert_eq!(
        sandbox.command_env("FORGE_HOME"),
        sandbox.forge_root.path().to_string_lossy()
    );
    assert_ne!(
        sandbox.command_env("FORGE_HOME"),
        sandbox.home.path().to_string_lossy()
    );
}

#[test]
fn forge_root_failure_is_typed_and_writes_nothing() {
    let sandbox = Sandbox::new();
    let not_a_dir = sandbox.home.path().join("blocker");
    must(std::fs::write(&not_a_dir, b"file"));
    let out = must(
        sandbox
            .forge_command(&["install", "--agent", "agy", "--scope", "project"])
            .env_remove("FORGE_HOME")
            .env_remove("DSH_HOME")
            .env("HOME", &not_a_dir)
            .env("USERPROFILE", &not_a_dir)
            .output(),
    );
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("forge 根目录定位失败"), "{stderr}");
    assert!(!sandbox.project.path().join(".agents").exists(), "{stderr}");
}

#[test]
fn enabled_custom_skill_is_read_from_forge_root_not_home() {
    let sandbox = Sandbox::new();
    custom_skill(sandbox.forge_root.path(), "from-forge-root");
    custom_skill(sandbox.home.path(), "from-home");
    let out = sandbox.install(None);
    assert_success(&out);
    assert!(skill_installed(sandbox.project.path(), "from-forge-root"));
    assert!(!skill_installed(sandbox.project.path(), "from-home"));
}
