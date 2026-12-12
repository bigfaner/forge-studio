//! 测试缝：外部依赖经构造参数注入，替身在测试进程内装配。
//!
//! 四个缝无 feature 归属、无条件编译，供 `paths` 与 `machine` 两组及下游共用；
//! 生产实现随缝同文件给出，装配点按需选用。

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::{DateTime, Utc};
use thiserror::Error;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// 命令执行结果。
#[derive(Debug, Clone)]
pub struct RunOutput {
    /// 标准输出全文。
    pub stdout: String,
    /// 标准错误全文。
    pub stderr: String,
    /// 退出码；进程被信号终止时为 -1。
    pub code: i32,
}

/// 命令执行失败（进程未起、IO 错误）。
#[derive(Debug, Error)]
#[error("命令执行失败：{message}")]
pub struct RunError {
    /// 失败原因。
    pub message: String,
}

/// 环境探针：forge 根候选、路径存在性、进程工作目录。
pub trait EnvProbe: Send + Sync {
    /// 读环境变量，未设或为空返回 `None`。
    fn env_var(&self, name: &str) -> Option<String>;
    /// 路径存在性判定。
    fn path_exists(&self, path: &Path) -> bool;
    /// 进程工作目录。
    fn cwd(&self) -> PathBuf;
}

/// 命令执行器：git porcelain、claude mcp add/remove 等外部命令唯一的出缝。
pub trait CommandRunner: Send + Sync {
    /// 执行一条命令并收集输出。
    ///
    /// # Errors
    ///
    /// 进程未能启动（如程序不在 PATH 上）时返回 [`RunError`]。
    fn run(&self, program: &str, args: &[&str], cwd: Option<&Path>) -> Result<RunOutput, RunError>;
}

/// 路径规范化：收敛真实路径、大小写、junction 与 8.3 名。
pub trait Canonicalize: Send + Sync {
    /// 返回规范路径。
    ///
    /// # Errors
    ///
    /// 路径不可达（不存在或权限不足）时报错。
    fn canonical(&self, path: &Path) -> io::Result<PathBuf>;
}

/// 时钟：时间戳与备份日期的单点取值。
pub trait Clock: Send + Sync {
    /// 当前 UTC 时间。
    fn now(&self) -> DateTime<Utc>;
}

/// 生产探针：读真实环境变量与文件系统。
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

/// 生产命令执行器：同步子进程，收集输出。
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

/// 生产规范化：`std::fs::canonicalize`，不可达报错。Windows 下返回值剥掉
/// verbatim 前缀，与 dsh（Node realpath）的普通路径口径一致。
#[derive(Debug, Default, Clone, Copy)]
pub struct FsCanonicalize;

impl Canonicalize for FsCanonicalize {
    fn canonical(&self, path: &Path) -> io::Result<PathBuf> {
        let canonical = std::fs::canonicalize(path)?;
        Ok(strip_windows_verbatim(canonical))
    }
}

/// Windows `std::fs::canonicalize` 返回 `\\?\` verbatim 路径；派生项目键前
/// 剥回普通拼写。普通盘符 `\\?\X:\...` → `X:\...`，UNC `\\?\UNC\server\share`
/// → `\\server\share`；设备命名空间等其余 verbatim 形态不剥。非 Windows 恒等。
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

/// 生产时钟：系统 UTC 当前时间。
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
