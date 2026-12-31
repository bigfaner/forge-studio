use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use thiserror::Error;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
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
    pub timed_out: bool,
}

pub trait EnvProbe: Send + Sync {
    fn env_var(&self, name: &str) -> Option<String>;
    fn path_exists(&self, path: &Path) -> bool;
    fn path_is_executable(&self, path: &Path) -> bool {
        self.path_exists(path)
    }
    fn is_forge_cli(&self, path: &Path) -> bool {
        self.path_is_executable(path)
    }
    fn login_shell_path(&self) -> Option<String> {
        None
    }
    fn cwd(&self) -> PathBuf;
}

#[derive(Debug)]
pub struct RunSpec<'a> {
    pub program: &'a str,
    pub args: &'a [&'a str],
    pub cwd: Option<&'a Path>,
    pub timeout: Option<Duration>,
    pub env_overrides: &'a [(&'a str, Option<&'a str>)],
}

pub trait CommandRunner: Send + Sync {
    fn run(&self, program: &str, args: &[&str], cwd: Option<&Path>) -> Result<RunOutput, RunError>;
    fn run_spec(&self, spec: &RunSpec<'_>) -> Result<RunOutput, RunError> {
        if spec.timeout.is_some() || !spec.env_overrides.is_empty() {
            return Err(RunError {
                message: "run_spec 不支持超时或环境覆写".to_owned(),
                timed_out: false,
            });
        }
        self.run(spec.program, spec.args, spec.cwd)
    }
}

pub fn spawn_and_collect(
    mut command: Command,
    timeout: Option<Duration>,
) -> Result<RunOutput, RunError> {
    let Some(timeout) = timeout else {
        return Ok(collect_output(&command.output().map_err(|e| RunError {
            message: e.to_string(),
            timed_out: false,
        })?));
    };
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| RunError {
            message: e.to_string(),
            timed_out: false,
        })?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_reader = thread::spawn(move || read_pipe_to_string(stdout_pipe));
    let stderr_reader = thread::spawn(move || read_pipe_to_string(stderr_pipe));
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return Ok(RunOutput {
                    stdout: join_reader(stdout_reader),
                    stderr: join_reader(stderr_reader),
                    code: status.code().unwrap_or(-1),
                });
            }
            Ok(None) => {}
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout_reader.join();
                let _ = stderr_reader.join();
                return Err(RunError {
                    message: e.to_string(),
                    timed_out: false,
                });
            }
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let stderr = join_reader(stderr_reader);
            return Err(RunError {
                message: format!("子进程超时被终止：{}", summarize(&stderr)),
                timed_out: true,
            });
        }
        thread::sleep(Duration::from_millis(5));
    }
}

fn join_reader(reader: thread::JoinHandle<String>) -> String {
    reader.join().unwrap_or_default()
}

fn read_pipe_to_string(pipe: Option<impl io::Read>) -> String {
    let Some(mut pipe) = pipe else {
        return String::new();
    };
    let mut buffer = Vec::new();
    let _ = pipe.read_to_end(&mut buffer);
    String::from_utf8_lossy(&buffer).into_owned()
}

const STDERR_SUMMARY_LIMIT: usize = 2000;

fn summarize(stderr: &str) -> String {
    let trimmed = stderr.trim();
    if trimmed.chars().count() <= STDERR_SUMMARY_LIMIT {
        return trimmed.to_owned();
    }
    let truncated: String = trimmed.chars().take(STDERR_SUMMARY_LIMIT).collect();
    format!("{truncated}…（stderr 已截断）")
}

pub trait Canonicalize: Send + Sync {
    fn canonical(&self, path: &Path) -> io::Result<PathBuf>;
}

pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

/// 用户级 PATH 的持久化存储（Windows：`HKCU\Environment\Path`）。
/// 读写都是未展开的原始值：`%VAR%` 条目与注册表值类型原样保留。
pub trait UserPathStore: Send + Sync + fmt::Debug {
    /// `None` 表示值不存在，视作空 PATH。
    fn read_raw(&self) -> Result<Option<String>, UserPathError>;
    fn write_raw(&self, raw: &str) -> Result<(), UserPathError>;
}

#[derive(Debug, Error)]
pub enum UserPathError {
    #[error("打开注册表键失败：{0}")]
    Open(#[source] io::Error),
    #[error("读取用户 PATH 失败：{0}")]
    Read(#[source] io::Error),
    #[error("写入用户 PATH 失败：{0}")]
    Write(#[source] io::Error),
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

    #[cfg(unix)]
    fn path_is_executable(&self, path: &Path) -> bool {
        std::fs::metadata(path)
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    }

    #[cfg(feature = "paths")]
    fn is_forge_cli(&self, path: &Path) -> bool {
        self.path_is_executable(path) && crate::forge_home::probe_forge_cli_identity(path)
    }

    #[cfg(unix)]
    fn login_shell_path(&self) -> Option<String> {
        let shell = self.env_var("SHELL").unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                "/bin/zsh".to_owned()
            } else {
                "/bin/sh".to_owned()
            }
        });
        let mut command = Command::new(shell);
        command.args(["-lc", "printf '%s' \"$PATH\""]);
        let output = spawn_and_collect(command, Some(Duration::from_secs(2))).ok()?;
        let trimmed = output.stdout.trim();
        (output.code == 0 && !trimmed.is_empty()).then(|| trimmed.to_owned())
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
        execute(program, args, cwd, &[], None)
    }

    fn run_spec(&self, spec: &RunSpec<'_>) -> Result<RunOutput, RunError> {
        execute(
            spec.program,
            spec.args,
            spec.cwd,
            spec.env_overrides,
            spec.timeout,
        )
    }
}

fn execute(
    program: &str,
    args: &[&str],
    cwd: Option<&Path>,
    env_overrides: &[(&str, Option<&str>)],
    timeout: Option<Duration>,
) -> Result<RunOutput, RunError> {
    let mut command = Command::new(program);
    command.args(args);
    if let Some(dir) = cwd {
        command.current_dir(dir);
    }
    for (name, value) in env_overrides {
        match value {
            Some(value) => {
                command.env(name, value);
            }
            None => {
                command.env_remove(name);
            }
        }
    }
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    spawn_and_collect(command, timeout)
}

fn collect_output(output: &Output) -> RunOutput {
    RunOutput {
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        code: output.status.code().unwrap_or(-1),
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

    struct StubRunner;

    impl CommandRunner for StubRunner {
        fn run(
            &self,
            program: &str,
            args: &[&str],
            _cwd: Option<&Path>,
        ) -> Result<RunOutput, RunError> {
            Ok(RunOutput {
                stdout: format!("{program} {}", args.join(" ")),
                stderr: String::new(),
                code: 0,
            })
        }
    }

    #[test]
    fn run_spec_default_delegates_to_run_when_spec_is_empty() {
        let runner = StubRunner;
        let spec = RunSpec {
            program: "git",
            args: &["status", "--porcelain"],
            cwd: None,
            timeout: None,
            env_overrides: &[],
        };
        let output = runner.run_spec(&spec).expect("空 spec 须委托 run");
        assert_eq!(output.stdout, "git status --porcelain");
        assert_eq!(output.code, 0);
    }

    #[test]
    fn run_spec_default_fails_fast_on_timeout() {
        let runner = StubRunner;
        let spec = RunSpec {
            program: "git",
            args: &["fetch"],
            cwd: None,
            timeout: Some(Duration::from_secs(60)),
            env_overrides: &[],
        };
        let err = runner
            .run_spec(&spec)
            .expect_err("非空 timeout 须 fail-fast");
        assert_eq!(err.message, "run_spec 不支持超时或环境覆写");
    }

    #[test]
    fn run_spec_default_fails_fast_on_env_overrides() {
        let runner = StubRunner;
        let spec = RunSpec {
            program: "git",
            args: &["fetch"],
            cwd: None,
            timeout: None,
            env_overrides: &[("GIT_CONFIG_GLOBAL", Some("x"))],
        };
        let err = runner
            .run_spec(&spec)
            .expect_err("非空 env_overrides 须 fail-fast");
        assert_eq!(err.message, "run_spec 不支持超时或环境覆写");
    }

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
