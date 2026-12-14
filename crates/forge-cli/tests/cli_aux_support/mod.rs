#![allow(dead_code, reason = "共用支撑模块，各测试目标按需取用")]

#[cfg(windows)]
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::{TempDir, tempdir};

#[cfg(test)]
pub(crate) struct TestSandbox {
    _dir: TempDir,
    pub root: PathBuf,
}

#[cfg(test)]
impl TestSandbox {
    pub(crate) fn new() -> Self {
        let dir = tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        Self { _dir: dir, root }
    }
}

#[cfg(test)]
#[cfg(windows)]
const FAKE_CLAUDE_CMD: &str = "@echo off\n:loop\nif \"%~1\"==\"\" goto done\n>> \"%RESULT_FILE%\" echo cwd=%CD%\n>> \"%RESULT_FILE%\" echo arg=%~1\nshift\ngoto loop\n:done\nexit /b %CLAUDE_FAKE_EXIT%\n";

#[cfg(test)]
#[cfg(unix)]
const FAKE_CLAUDE_SH: &str = "#!/bin/sh\nprintf 'cwd=%s\\n' \"$(pwd)\" >> \"$RESULT_FILE\"\nfor a in \"$@\"; do\n  printf 'arg=%s\\n' \"$a\" >> \"$RESULT_FILE\"\ndone\nexit \"${CLAUDE_FAKE_EXIT:-0}\"\n";

#[cfg(test)]
#[cfg(windows)]
pub(crate) fn write_fake_claude(dir: &Path) -> PathBuf {
    let script = dir.join("claude.cmd");
    let crlf = FAKE_CLAUDE_CMD.replace('\n', "\r\n");
    std::fs::write(&script, crlf).expect("write fake claude.cmd");
    script
}

#[cfg(test)]
#[cfg(unix)]
pub(crate) fn write_fake_claude(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let script = dir.join("claude");
    std::fs::write(&script, FAKE_CLAUDE_SH).expect("write fake claude");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
        .expect("chmod fake claude");
    script
}

#[cfg(test)]
#[cfg(windows)]
fn windows_system_vars() -> Vec<(&'static str, OsString)> {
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
pub(crate) fn forge_command(
    path_dir: &Path,
    result_file: Option<&Path>,
    fake_exit: Option<u32>,
) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_forge"));
    cmd.env_clear();
    #[cfg(windows)]
    cmd.envs(windows_system_vars());
    cmd.env("PATH", path_dir);
    #[cfg(windows)]
    cmd.env("PATHEXT", ".CMD");
    #[cfg(not(windows))]
    cmd.env("HOME", path_dir);
    if let Some(file) = result_file {
        cmd.env("RESULT_FILE", file);
    }
    if let Some(exit) = fake_exit {
        cmd.env("CLAUDE_FAKE_EXIT", exit.to_string());
    }
    cmd
}

#[cfg(test)]
pub(crate) fn captured_args(result_file: &Path) -> Vec<String> {
    let raw = match std::fs::read_to_string(result_file) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => panic!("read fake claude result file: {err}"),
    };
    raw.lines()
        .filter_map(|line| line.strip_prefix("arg=").map(str::to_owned))
        .collect()
}
