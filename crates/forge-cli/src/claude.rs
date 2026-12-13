use std::ffi::OsString;
#[cfg(unix)]
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus};

use clap::Parser;

use crate::resolve::{SearchEnv, locate};

const SKIP_PERMISSIONS_FLAG: &str = "--dangerously-skip-permissions";

#[derive(Debug, Parser)]
#[command(name = "claude")]
pub(crate) struct ClaudeArgs {
    #[arg(long, value_name = "PATH")]
    dir: Option<PathBuf>,

    #[arg(long)]
    no_skip_permissions: bool,

    #[arg(
        id = "claude_args",
        trailing_var_arg = true,
        allow_hyphen_values = true
    )]
    passthrough: Vec<OsString>,
}

pub(crate) fn build_claude_argv(skip_permissions: bool, passthrough: &[OsString]) -> Vec<OsString> {
    let mut argv = Vec::with_capacity(passthrough.len() + 1);
    if skip_permissions {
        argv.push(OsString::from(SKIP_PERMISSIONS_FLAG));
    }
    argv.extend(passthrough.iter().cloned());
    argv
}

pub(crate) fn validate_dir(dir: &Path) -> Result<(), String> {
    if dir.as_os_str().is_empty() {
        return Err(format!(
            "--dir {:?} 校验失败：路径为空",
            dir.to_string_lossy()
        ));
    }
    match dir.metadata() {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(format!(
            "--dir {} 校验失败：路径存在但不是目录",
            dir.display()
        )),
        Err(err) => Err(format!(
            "--dir {} 校验失败：路径不存在或不可访问（{err}）",
            dir.display()
        )),
    }
}

pub(crate) fn map_exit_code(code: Option<i32>, signal: Option<i32>) -> ExitCode {
    match code {
        Some(code @ 0..=255) => u8::try_from(code).map_or(ExitCode::FAILURE, ExitCode::from),
        Some(_) => ExitCode::FAILURE,
        None => match signal {
            Some(sig) if (1..=127).contains(&sig) => {
                u8::try_from(128 + sig).map_or(ExitCode::FAILURE, ExitCode::from)
            }
            _ => ExitCode::FAILURE,
        },
    }
}

pub(crate) fn exit_code_from_status(status: ExitStatus) -> ExitCode {
    #[cfg(unix)]
    let signal = status.signal();
    #[cfg(not(unix))]
    let signal = None;
    map_exit_code(status.code(), signal)
}

#[expect(
    clippy::print_stderr,
    reason = "目录校验、预检与 spawn 失败都向标准错误输出明确原因"
)]
fn fail(message: &str) -> ExitCode {
    eprintln!("claude failed: {message}");
    ExitCode::from(2)
}

pub(crate) fn run(args: &ClaudeArgs) -> ExitCode {
    if let Some(err) = args.dir.as_deref().and_then(|d| validate_dir(d).err()) {
        return fail(&err);
    }
    let search = match SearchEnv::from_process() {
        Ok(search) => search,
        Err(err) => return fail(&format!("解析 PATH 失败：{err}")),
    };
    let Some(resolved) = locate("claude", &search) else {
        return fail("在 PATH（含 PATHEXT）中找不到可执行的 claude");
    };
    let command_args = build_claude_argv(!args.no_skip_permissions, &args.passthrough);
    let mut cmd = Command::new(&resolved);
    cmd.args(command_args);
    if let Some(dir) = &args.dir {
        cmd.current_dir(dir);
    }
    match cmd.status() {
        Ok(status) => exit_code_from_status(status),
        Err(err) => fail(&format!("启动 {} 失败：{err}", resolved.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn parsed(args: &[&str]) -> ClaudeArgs {
        ClaudeArgs::try_parse_from(std::iter::once("claude").chain(args.iter().copied()))
            .expect("parse")
    }

    fn argv_strings(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn default_injects_skip_permissions() {
        let args = parsed(&["-p", "hello", "--foo=bar"]);
        assert_eq!(
            build_claude_argv(!args.no_skip_permissions, &args.passthrough),
            argv_strings(&["--dangerously-skip-permissions", "-p", "hello", "--foo=bar"])
        );
    }

    #[test]
    fn no_skip_permissions_omits_injection() {
        let args = parsed(&["--no-skip-permissions", "-p", "hi"]);
        assert_eq!(
            build_claude_argv(!args.no_skip_permissions, &args.passthrough),
            argv_strings(&["-p", "hi"])
        );
    }

    #[test]
    fn double_dash_truncates_self_options() {
        let args = parsed(&["--", "--help", "--dir", "x", "--no-skip-permissions"]);
        assert_eq!(args.passthrough.len(), 4);
        assert!(!args.no_skip_permissions);
        assert_eq!(
            build_claude_argv(true, &args.passthrough),
            argv_strings(&[
                "--dangerously-skip-permissions",
                "--help",
                "--dir",
                "x",
                "--no-skip-permissions"
            ])
        );
    }

    #[test]
    fn empty_passthrough_only_injection() {
        let args = parsed(&[]);
        assert_eq!(
            build_claude_argv(true, &args.passthrough),
            argv_strings(&["--dangerously-skip-permissions"])
        );
    }

    #[test]
    fn empty_and_blank_args_preserved() {
        let passthrough = argv_strings(&["", " "]);
        assert_eq!(
            build_claude_argv(true, &passthrough),
            argv_strings(&["--dangerously-skip-permissions", "", " "])
        );
    }

    #[test]
    fn shell_metacharacters_preserved_verbatim() {
        let passthrough = argv_strings(&["%VAR%", "a&b", "x^y", "\"q\"", "|", "<", ">"]);
        assert_eq!(
            build_claude_argv(false, &passthrough),
            argv_strings(&["%VAR%", "a&b", "x^y", "\"q\"", "|", "<", ">"])
        );
    }

    #[test]
    fn validate_dir_accepts_existing_directory() {
        let dir = tempdir().expect("tempdir");
        assert_eq!(validate_dir(dir.path()), Ok(()));
    }

    #[test]
    fn validate_dir_rejects_file() {
        let dir = tempdir().expect("tempdir");
        let file = dir.path().join("file.txt");
        std::fs::write(&file, b"x").expect("write");
        let err = validate_dir(&file).expect_err("file path must be rejected");
        assert!(err.contains("不是目录"), "actual: {err}");
    }

    #[test]
    fn validate_dir_rejects_missing_path() {
        let dir = tempdir().expect("tempdir");
        let missing = dir.path().join("no-such-dir");
        let err = validate_dir(&missing).expect_err("missing path must be rejected");
        assert!(err.contains("路径不存在"), "actual: {err}");
    }

    #[test]
    fn validate_dir_rejects_empty_path() {
        assert_eq!(
            validate_dir(Path::new("")).expect_err("empty path must be rejected"),
            "--dir \"\" 校验失败：路径为空"
        );
    }

    #[test]
    fn map_exit_code_passthrough() {
        assert_eq!(map_exit_code(Some(0), None), ExitCode::SUCCESS);
        assert_eq!(map_exit_code(Some(42), None), ExitCode::from(42));
        assert_eq!(map_exit_code(Some(255), None), ExitCode::from(255));
    }

    #[test]
    fn map_exit_code_out_of_range_falls_back() {
        assert_eq!(map_exit_code(Some(256), None), ExitCode::FAILURE);
        assert_eq!(map_exit_code(Some(-1), None), ExitCode::FAILURE);
    }

    #[test]
    fn map_exit_code_signal_mapping() {
        assert_eq!(map_exit_code(None, Some(2)), ExitCode::from(130));
        assert_eq!(map_exit_code(None, Some(127)), ExitCode::from(255));
        assert_eq!(map_exit_code(None, Some(128)), ExitCode::FAILURE);
        assert_eq!(map_exit_code(None, None), ExitCode::FAILURE);
    }
}
