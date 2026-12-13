#![cfg(test)]

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use forge_infra::ports::{Canonicalize, CommandRunner, RunError, RunOutput, RunSpec};
use tempfile::TempDir;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub(crate) struct RecordedCall {
    pub(crate) program: String,
    pub(crate) args: Vec<String>,
    #[expect(
        dead_code,
        reason = "cwd 断言锚由后续任务卡的定位语义用例消费，先按替身规格记录"
    )]
    pub(crate) cwd: Option<PathBuf>,
    pub(crate) timeout: Option<Duration>,
}

#[derive(Debug, Clone)]
enum FailureInjection {
    Spawn {
        args_prefix: Vec<&'static str>,
        message: String,
    },
    Exit {
        args_prefix: Vec<&'static str>,
        code: i32,
        stderr: String,
    },
    Timeout {
        args_prefix: Vec<&'static str>,
    },
}

pub(crate) struct TestGitRunner {
    records: Mutex<Vec<RecordedCall>>,
    failures: Mutex<Vec<FailureInjection>>,
    global_config: PathBuf,
}

impl TestGitRunner {
    pub(crate) fn new(global_config: PathBuf) -> Self {
        Self {
            records: Mutex::new(Vec::new()),
            failures: Mutex::new(Vec::new()),
            global_config,
        }
    }

    pub(crate) fn records(&self) -> Vec<RecordedCall> {
        self.records.lock().expect("记录锁").clone()
    }

    pub(crate) fn clear_records(&self) {
        self.records.lock().expect("记录锁").clear();
    }

    pub(crate) fn fail_spawn(&self, args_prefix: Vec<&'static str>, message: &str) {
        self.failures
            .lock()
            .expect("注入锁")
            .push(FailureInjection::Spawn {
                args_prefix,
                message: message.to_owned(),
            });
    }

    pub(crate) fn fail_exit(&self, args_prefix: Vec<&'static str>, code: i32, stderr: &str) {
        self.failures
            .lock()
            .expect("注入锁")
            .push(FailureInjection::Exit {
                args_prefix,
                code,
                stderr: stderr.to_owned(),
            });
    }

    pub(crate) fn fail_timeout(&self, args_prefix: Vec<&'static str>) {
        self.failures
            .lock()
            .expect("注入锁")
            .push(FailureInjection::Timeout { args_prefix });
    }

    fn matching_injection(&self, args: &[&str]) -> Option<FailureInjection> {
        self.failures
            .lock()
            .expect("注入锁")
            .iter()
            .find(|failure| match failure {
                FailureInjection::Spawn { args_prefix, .. }
                | FailureInjection::Exit { args_prefix, .. }
                | FailureInjection::Timeout { args_prefix } => starts_with(args, args_prefix),
            })
            .cloned()
    }

    fn spawn_real(&self, spec: &RunSpec<'_>) -> Result<RunOutput, RunError> {
        let mut command = Command::new(spec.program);
        command.args(spec.args);
        if let Some(dir) = spec.cwd {
            command.current_dir(dir);
        }
        command.env("GIT_CONFIG_GLOBAL", &self.global_config);
        command.env("GIT_CONFIG_NOSYSTEM", "1");
        for (name, value) in spec.env_overrides {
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
        if let Some(timeout) = spec.timeout {
            wait_with_deadline(command, timeout)
        } else {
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
}

fn starts_with(args: &[&str], prefix: &[&str]) -> bool {
    args.len() >= prefix.len() && args[..prefix.len()] == *prefix
}

fn wait_with_deadline(mut command: Command, timeout: Duration) -> Result<RunOutput, RunError> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| RunError {
            message: e.to_string(),
        })?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| RunError {
            message: e.to_string(),
        })? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(RunError {
                message: "子进程超时被终止".to_owned(),
            });
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    Ok(RunOutput {
        stdout: drain_pipe(child.stdout.take()),
        stderr: drain_pipe(child.stderr.take()),
        code: status.code().unwrap_or(-1),
    })
}

fn drain_pipe(pipe: Option<impl Read>) -> String {
    let Some(mut pipe) = pipe else {
        return String::new();
    };
    let mut buffer = String::new();
    let _ = pipe.read_to_string(&mut buffer);
    buffer
}

impl CommandRunner for TestGitRunner {
    fn run(&self, program: &str, args: &[&str], cwd: Option<&Path>) -> Result<RunOutput, RunError> {
        self.run_spec(&RunSpec {
            program,
            args,
            cwd,
            timeout: None,
            env_overrides: &[],
        })
    }

    fn run_spec(&self, spec: &RunSpec<'_>) -> Result<RunOutput, RunError> {
        self.records.lock().expect("记录锁").push(RecordedCall {
            program: spec.program.to_owned(),
            args: spec.args.iter().map(|arg| (*arg).to_owned()).collect(),
            cwd: spec.cwd.map(Path::to_path_buf),
            timeout: spec.timeout,
        });
        if let Some(failure) = self.matching_injection(spec.args) {
            return match failure {
                FailureInjection::Spawn { message, .. } => Err(RunError { message }),
                FailureInjection::Exit { code, stderr, .. } => Ok(RunOutput {
                    stdout: String::new(),
                    stderr,
                    code,
                }),
                FailureInjection::Timeout { .. } => Err(RunError {
                    message: "注入超时".to_owned(),
                }),
            };
        }
        self.spawn_real(spec)
    }
}

pub(crate) struct TestCanonicalize;

impl Canonicalize for TestCanonicalize {
    fn canonical(&self, path: &Path) -> std::io::Result<PathBuf> {
        let canonical = std::fs::canonicalize(path)?;
        Ok(strip_verbatim(canonical))
    }
}

#[cfg(windows)]
fn strip_verbatim(canonical: PathBuf) -> PathBuf {
    let text = canonical.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return PathBuf::from(rest.to_owned());
        }
    }
    canonical
}

#[cfg(not(windows))]
fn strip_verbatim(canonical: PathBuf) -> PathBuf {
    canonical
}

pub(crate) struct TempRepo {
    pub(crate) dir: TempDir,
    pub(crate) runner: TestGitRunner,
    pub(crate) canonicalize: TestCanonicalize,
}

impl TempRepo {
    pub(crate) fn path(&self) -> &Path {
        self.dir.path()
    }

    pub(crate) fn write_file(&self, relative: &str, content: &str) {
        let target = self.dir.path().join(relative);
        std::fs::create_dir_all(target.parent().expect("父目录")).expect("建父目录");
        std::fs::write(target, content).expect("写文件");
    }

    pub(crate) fn commit_all(&self, message: &str) {
        run_git(self, &["add", "-A"]);
        run_git(self, &["commit", "-m", message]);
    }
}

pub(crate) fn init_repo() -> TempRepo {
    let dir = tempfile::tempdir().expect("tempdir");
    let global_config = dir.path().join("empty.gitconfig");
    std::fs::write(&global_config, "").expect("空全局 gitconfig");
    let repo = TempRepo {
        runner: TestGitRunner::new(global_config),
        canonicalize: TestCanonicalize,
        dir,
    };
    run_git(
        &repo,
        &[
            "-c",
            "init.defaultBranch=main",
            "-c",
            "core.autocrlf=false",
            "init",
        ],
    );
    run_git(&repo, &["config", "user.name", "Forge Test"]);
    run_git(
        &repo,
        &["config", "user.email", "forge-test@example.invalid"],
    );
    repo
}

pub(crate) fn run_git(repo: &TempRepo, args: &[&str]) {
    let output = repo
        .runner
        .run("git", args, Some(repo.dir.path()))
        .expect("git 子进程应可启动");
    assert_eq!(output.code, 0, "git {args:?} 失败：{}", output.stderr);
}

pub(crate) fn init_bare_remote() -> TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let global_config = dir.path().join("empty.gitconfig");
    std::fs::write(&global_config, "").expect("空全局 gitconfig");
    let runner = TestGitRunner::new(global_config);
    let output = runner
        .run(
            "git",
            &[
                "-c",
                "init.defaultBranch=main",
                "-c",
                "core.autocrlf=false",
                "init",
                "--bare",
            ],
            Some(dir.path()),
        )
        .expect("git 子进程应可启动");
    assert_eq!(output.code, 0, "bare 远程初始化失败：{}", output.stderr);
    dir
}

pub(crate) fn add_origin(repo: &TempRepo, remote_dir: &Path) {
    let remote = remote_dir.to_string_lossy().into_owned();
    run_git(repo, &["remote", "add", "origin", &remote]);
}

#[cfg(test)]
mod remote_fixture_tests {
    use super::*;

    #[test]
    fn bare_remote_fixture_supports_push_flow() {
        let remote = init_bare_remote();
        let repo = init_repo();
        repo.write_file("README.md", "hello");
        repo.commit_all("init");
        add_origin(&repo, remote.path());
        run_git(&repo, &["push", "origin", "main"]);
        let refs = repo
            .runner
            .run(
                "git",
                &["rev-parse", "refs/remotes/origin/main"],
                Some(repo.path()),
            )
            .expect("git 子进程应可启动");
        assert_eq!(refs.code, 0, "推送后主仓应有 origin/main：{}", refs.stderr);
    }
}
