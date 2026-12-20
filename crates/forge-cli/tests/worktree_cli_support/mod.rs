#![allow(dead_code, reason = "共用支撑模块，各测试目标按需取用")]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[cfg(test)]
use tempfile::{TempDir, tempdir};

#[cfg(test)]
pub(crate) struct TestSandbox {
    _dir: TempDir,
    pub root: PathBuf,
    pub git_config_global: PathBuf,
}

#[cfg(test)]
pub(crate) fn windows_system_vars() -> Vec<(&'static str, OsString)> {
    let system_root =
        std::env::var_os("SystemRoot").unwrap_or_else(|| OsString::from("C:\\Windows"));
    let system_drive = std::env::var_os("SystemDrive").unwrap_or_else(|| OsString::from("C:"));
    let comspec = std::env::var_os("COMSPEC")
        .unwrap_or_else(|| OsString::from("C:\\Windows\\System32\\cmd.exe"));
    vec![
        ("SystemRoot", system_root),
        ("SystemDrive", system_drive),
        ("COMSPEC", comspec),
    ]
}

#[cfg(test)]
fn minimal_env(cmd: &mut Command, sandbox_root: &Path, git_config_global: &Path) {
    cmd.env_clear();
    #[cfg(windows)]
    cmd.envs(windows_system_vars());
    cmd.env("PATH", git_exec_dir());
    #[cfg(windows)]
    cmd.env("PATHEXT", ".CMD");
    cmd.env("GIT_CONFIG_GLOBAL", git_config_global);
    cmd.env("GIT_CONFIG_NOSYSTEM", "1");
    // TMP 的祖先目录可能是 git 仓库：让 git 向上查找时在 sandbox 边界停住，
    // 否则仓库外用例会把开发机临时目录上层误判为仓库。
    if let Some(ceiling) = sandbox_root.parent() {
        cmd.env("GIT_CEILING_DIRECTORIES", ceiling);
    }
}

#[cfg(test)]
fn git_exec_dir() -> PathBuf {
    let output = Command::new("git")
        .arg("--exec-path")
        .output()
        .expect("git --exec-path");
    PathBuf::from(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[cfg(test)]
impl TestSandbox {
    pub(crate) fn new() -> Self {
        let dir = tempdir().expect("tempdir");
        #[cfg(unix)]
        let root = std::fs::canonicalize(dir.path()).expect("canonicalize tempdir");
        #[cfg(not(unix))]
        let root = dir.path().to_path_buf();
        let git_config_global = root.join("empty.gitconfig");
        std::fs::write(&git_config_global, "").expect("write empty gitconfig");
        Self {
            _dir: dir,
            root,
            git_config_global,
        }
    }

    pub(crate) fn init_repo(&self) {
        self.git(&[
            "-c",
            "init.defaultBranch=main",
            "-c",
            "core.autocrlf=false",
            "init",
        ]);
        self.git(&["config", "user.name", "forge-test"]);
        self.git(&["config", "user.email", "forge-test@example.invalid"]);
        self.git(&["config", "commit.gpgsign", "false"]);
    }

    pub(crate) fn commit_all(&self, message: &str) {
        self.git(&["add", "."]);
        self.git(&["commit", "-m", message]);
    }

    pub(crate) fn add_remote_origin(&self, remote_root: &Path) {
        self.git(&[
            "remote",
            "add",
            "origin",
            remote_root.to_string_lossy().as_ref(),
        ]);
    }

    pub(crate) fn git(&self, args: &[&str]) {
        let mut cmd = Command::new("git");
        cmd.args(args).current_dir(&self.root);
        minimal_env(&mut cmd, &self.root, &self.git_config_global);
        let output = cmd.output().expect("git command");
        assert!(
            output.status.success(),
            "git {:?} failed in {:?}: {}",
            args,
            self.root,
            String::from_utf8_lossy(&output.stderr)
        );
    }

    pub(crate) fn forge(&self, args: &[&str]) -> Output {
        let mut cmd = forge_command(&self.root, &self.root, &self.git_config_global);
        cmd.args(args);
        cmd.output().expect("forge run")
    }

    pub(crate) fn forge_stdout(&self, args: &[&str]) -> String {
        let output = self.forge(args);
        assert!(
            output.status.success(),
            "forge {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    pub(crate) fn complete(&self, words: &[&str], current: &str) -> (i32, String) {
        let mut cmd = forge_command(&self.root, &self.root, &self.git_config_global);
        cmd.env("COMPLETE", "bash");
        cmd.env("_CLAP_COMPLETE_INDEX", (words.len() + 1).to_string());
        cmd.arg("--").arg("forge");
        cmd.args(words);
        cmd.arg(current);
        let output = cmd.output().expect("forge completion run");
        (
            output.status.code().expect("exit code"),
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    }

    pub(crate) fn completion_candidates(&self, words: &[&str], current: &str) -> Vec<String> {
        let (code, stdout) = self.complete(words, current);
        assert_eq!(code, 0, "completion exit code for {words:?}");
        stdout
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('-'))
            .map(str::to_owned)
            .collect()
    }
}

#[cfg(test)]
pub(crate) fn forge_command(cwd: &Path, sandbox_root: &Path, git_config_global: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_forge"));
    cmd.current_dir(cwd);
    minimal_env(&mut cmd, sandbox_root, git_config_global);
    cmd
}
