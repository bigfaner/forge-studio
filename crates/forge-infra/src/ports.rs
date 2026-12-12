use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::{DateTime, Utc};
use thiserror::Error;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[derive(Debug, Clone)]
pub struct RunOutput {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
}

#[derive(Debug, Error)]
#[error("命令执行失败：{message}")]
pub struct RunError {
    pub message: String,
}

pub trait EnvProbe: Send + Sync {
    fn env_var(&self, name: &str) -> Option<String>;
    fn path_exists(&self, path: &Path) -> bool;
    fn cwd(&self) -> PathBuf;
}

pub trait CommandRunner: Send + Sync {
    fn run(&self, program: &str, args: &[&str], cwd: Option<&Path>) -> Result<RunOutput, RunError>;
}

pub trait Canonicalize: Send + Sync {
    fn canonical(&self, path: &Path) -> io::Result<PathBuf>;
}

pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemProbe;

impl EnvProbe for SystemProbe {
    fn env_var(&self, name: &str) -> Option<String> {
        let value = std::env::var(name).ok()?;
        (!value.trim().is_empty()).then_some(value)
    }

    fn path_exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn cwd(&self) -> PathBuf {
        std::env::current_dir().unwrap_or_default()
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemRunner;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

impl CommandRunner for SystemRunner {
    fn run(&self, program: &str, args: &[&str], cwd: Option<&Path>) -> Result<RunOutput, RunError> {
        let mut command = Command::new(program);
        command.args(args);
        if let Some(dir) = cwd {
            command.current_dir(dir);
        }
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        let output = command.output().map_err(|e| RunError {
            message: e.to_string(),
        })?;
        Ok(RunOutput {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            code: output.status.code().unwrap_or(-1),
        })
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct FsCanonicalize;

impl Canonicalize for FsCanonicalize {
    fn canonical(&self, path: &Path) -> io::Result<PathBuf> {
        let canonical = std::fs::canonicalize(path)?;
        Ok(strip_windows_verbatim(canonical))
    }
}

// Windows canonicalize 带 \\?\ 前缀，须剥回普通盘符/UNC 以对齐 Node realpath 的项目键口径，设备路径不剥。
#[cfg(windows)]
fn strip_windows_verbatim(canonical: PathBuf) -> PathBuf {
    let text = canonical.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        let drive_form = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
        if drive_form {
            return PathBuf::from(rest.to_owned());
        }
    }
    canonical
}

#[cfg(not(windows))]
fn strip_windows_verbatim(canonical: PathBuf) -> PathBuf {
    canonical
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn verbatim_drive_prefix_is_stripped() {
        let stripped = strip_windows_verbatim(PathBuf::from(r"\\?\Z:\project\dsh\forge-studio"));
        assert_eq!(stripped, PathBuf::from(r"Z:\project\dsh\forge-studio"));
    }

    #[test]
    #[cfg(windows)]
    fn verbatim_unc_prefix_becomes_unc_spelling() {
        let stripped = strip_windows_verbatim(PathBuf::from(r"\\?\UNC\server\share\repo"));
        assert_eq!(stripped, PathBuf::from(r"\\server\share\repo"));
    }

    #[test]
    #[cfg(windows)]
    fn device_namespace_verbatim_is_kept() {
        let original = PathBuf::from(r"\\?\PhysicalDrive0");
        assert_eq!(strip_windows_verbatim(original.clone()), original);
    }

    #[test]
    #[cfg(windows)]
    fn plain_drive_and_unc_are_kept() {
        let drive = PathBuf::from(r"Z:\project\dsh\forge-studio");
        assert_eq!(strip_windows_verbatim(drive.clone()), drive);
        let unc = PathBuf::from(r"\\server\share\repo");
        assert_eq!(strip_windows_verbatim(unc.clone()), unc);
    }
}
