use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use clap::Parser;

use crate::claude::{exit_code_from_status, validate_dir};
use crate::resolve::{SearchEnv, locate};

#[derive(Debug, Parser)]
#[command(name = "codex")]
pub(crate) struct CodexArgs {
    #[arg(long, value_name = "PATH")]
    dir: Option<PathBuf>,

    #[arg(id = "codex_args", trailing_var_arg = true, allow_hyphen_values = true)]
    passthrough: Vec<OsString>,
}

pub(crate) fn build_codex_argv(passthrough: &[OsString]) -> Vec<OsString> {
    passthrough.to_vec()
}

#[expect(
    clippy::print_stderr,
    reason = "目录校验、定位与 spawn 失败都向标准错误输出明确原因"
)]
fn fail(message: &str) -> ExitCode {
    eprintln!("codex failed: {message}");
    ExitCode::from(2)
}

pub(crate) fn run(args: &CodexArgs) -> ExitCode {
    if let Some(err) = args.dir.as_deref().and_then(|d| validate_dir(d).err()) {
        return fail(&err);
    }
    let search = match SearchEnv::from_process() {
        Ok(search) => search,
        Err(err) => return fail(&format!("解析 PATH 失败：{err}")),
    };
    let Some(resolved) = locate("codex", &search) else {
        return fail("在 PATH（含 PATHEXT）中找不到可执行的 codex，请先安装 Codex CLI");
    };
    let mut cmd = Command::new(&resolved);
    cmd.args(build_codex_argv(&args.passthrough));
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

    fn parsed(args: &[&str]) -> CodexArgs {
        CodexArgs::try_parse_from(std::iter::once("codex").chain(args.iter().copied()))
            .expect("parse")
    }

    fn argv_strings(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn argv_is_verbatim_passthrough_without_injection() {
        let parsed_args = parsed(&["-m", "o3", "--foo=bar"]);
        let argv = build_codex_argv(&parsed_args.passthrough);
        assert_eq!(argv, argv_strings(&["-m", "o3", "--foo=bar"]));
        assert!(
            !argv.iter().any(|a| a
                .to_string_lossy()
                .contains("--dangerously-bypass-approvals-and-sandbox")),
            "codex 参数向量不得注入权限标志"
        );
    }

    #[test]
    fn argv_empty_passthrough_is_empty() {
        let args = parsed(&[]);
        assert_eq!(build_codex_argv(&args.passthrough), Vec::<OsString>::new());
    }

    #[test]
    fn argv_preserves_empty_blank_and_metacharacters() {
        let passthrough = argv_strings(&["", " ", "%VAR%", "a&b", "x^y", "\"q\"", "|", "<", ">"]);
        assert_eq!(build_codex_argv(&passthrough), passthrough);
    }

    #[test]
    fn double_dash_args_reach_passthrough_verbatim() {
        let args = parsed(&["--", "--help", "--dir", "x"]);
        assert_eq!(args.dir, None);
        assert_eq!(args.passthrough, argv_strings(&["--help", "--dir", "x"]));
    }

    #[test]
    fn trailing_args_reach_passthrough_in_order() {
        let args = parsed(&["exec", "--model", "o3"]);
        assert_eq!(
            build_codex_argv(&args.passthrough),
            argv_strings(&["exec", "--model", "o3"])
        );
    }

    #[test]
    fn dir_option_is_not_swallowed_from_passthrough() {
        let args = parsed(&["--dir", "some-dir"]);
        assert_eq!(args.dir, Some(PathBuf::from("some-dir")));
        assert_eq!(args.passthrough, [] as [OsString; 0]);
    }

    #[test]
    fn dir_is_set_as_current_dir_basis() {
        let args = parsed(&["--dir", "some-dir", "--", "--model", "o3"]);
        assert_eq!(args.dir, Some(PathBuf::from("some-dir")));
        assert_eq!(args.passthrough, argv_strings(&["--model", "o3"]));
    }

    #[test]
    fn argv_after_dir_validation_starts_codex_without_flags() {
        let args = parsed(&["--", "--json"]);
        let dir = tempdir().expect("tempdir");
        assert_eq!(validate_dir(dir.path()), Ok(()));
        assert_eq!(
            build_codex_argv(&args.passthrough),
            argv_strings(&["--json"])
        );
    }

    #[test]
    fn locate_finds_nothing_on_empty_search_env() {
        let env = SearchEnv::new("", "").unwrap();
        assert_eq!(locate("codex", &env), None);
    }
}
