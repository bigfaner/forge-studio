//! 跨平台 PATH 解析：Windows 按 `;` 与 PATHEXT 解析 `.cmd`/`.bat` shim 再经参数数组 spawn；Unix 按 `:` 与可执行位判定。

use std::env;
#[cfg(windows)]
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const SPAWNABLE_EXTENSIONS: [&str; 4] = [".com", ".exe", ".bat", ".cmd"];

#[cfg(windows)]
const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug)]
pub(crate) struct SearchEnv {
    dirs: Vec<PathBuf>,
    #[cfg(windows)]
    extensions: Vec<&'static str>,
}

fn split_path_entries(path: &str, sep: char) -> Vec<PathBuf> {
    path.split(sep)
        .filter(|entry| !entry.trim().is_empty())
        .map(PathBuf::from)
        .collect()
}

impl SearchEnv {
    pub(crate) fn from_process() -> Result<Self, String> {
        let path = env::var_os("PATH").unwrap_or_default();
        #[cfg(windows)]
        let pathext = env::var_os("PATHEXT").map_or_else(
            || DEFAULT_PATHEXT.to_owned(),
            |value| value.to_string_lossy().into_owned(),
        );
        #[cfg(not(windows))]
        let pathext = String::new();
        Self::new(&path.to_string_lossy(), &pathext)
    }

    #[cfg_attr(
        not(windows),
        expect(
            clippy::unnecessary_wraps,
            reason = "Windows 分支需校验 PATHEXT 并返回 Err，保持跨平台统一签名"
        )
    )]
    pub(crate) fn new(path: &str, pathext: &str) -> Result<Self, String> {
        #[cfg(not(windows))]
        let _ = pathext;
        let sep = if cfg!(windows) { ';' } else { ':' };
        Ok(Self {
            dirs: split_path_entries(path, sep),
            #[cfg(windows)]
            extensions: parse_extensions(pathext)?,
        })
    }
}

#[cfg(windows)]
fn parse_extensions(pathext: &str) -> Result<Vec<&'static str>, String> {
    let mut parsed: Vec<&'static str> = Vec::new();
    let mut saw_entry = false;
    for entry in pathext.split(';') {
        let ext = entry.trim().to_ascii_lowercase();
        if ext.is_empty() {
            continue;
        }
        saw_entry = true;
        if let Some(matched) = SPAWNABLE_EXTENSIONS.into_iter().find(|s| *s == ext)
            && !parsed.contains(&matched)
        {
            parsed.push(matched);
        }
    }
    // PATHEXT 显式非空却无合法扩展名时按命令解释器口径拒开，不静默回退。
    if !saw_entry {
        Ok(SPAWNABLE_EXTENSIONS.to_vec())
    } else if parsed.is_empty() {
        Err(format!(
            "PATHEXT={pathext} 不含任何可直接启动的扩展名（.com/.exe/.bat/.cmd），无法解析程序名"
        ))
    } else {
        Ok(parsed)
    }
}

#[cfg(windows)]
fn find_in_dir(dir: &Path, name: &OsStr, env: &SearchEnv) -> Option<PathBuf> {
    let base = dir.join(name);
    let spawnable = base.extension().is_some_and(|ext| {
        let dotted = format!(".{}", ext.to_string_lossy().to_ascii_lowercase());
        SPAWNABLE_EXTENSIONS.contains(&dotted.as_str())
    });
    if spawnable && base.is_file() {
        return Some(base);
    }
    env.extensions.iter().find_map(|ext| {
        let mut name_with_ext = name.to_os_string();
        name_with_ext.push(ext);
        let candidate = dir.join(name_with_ext);
        candidate.is_file().then_some(candidate)
    })
}

#[cfg(windows)]
pub(crate) fn resolve(program: &str, env: &SearchEnv) -> Option<PathBuf> {
    let candidate = Path::new(program);
    if candidate.components().count() > 1 {
        let dir = candidate.parent().filter(|p| !p.as_os_str().is_empty())?;
        find_in_dir(dir, candidate.file_name()?, env)
    } else {
        env.dirs
            .iter()
            .find_map(|dir| find_in_dir(dir, OsStr::new(program), env))
    }
}

pub(crate) fn locate(program: &str, env: &SearchEnv) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        resolve(program, env)
    }
    #[cfg(not(windows))]
    {
        let candidate = Path::new(program);
        if candidate.components().count() > 1 {
            return candidate.is_file().then(|| candidate.to_path_buf());
        }
        env.dirs.iter().find_map(|dir| {
            let full = dir.join(program);
            #[cfg(unix)]
            let executable = std::fs::metadata(&full).is_ok_and(|m| {
                use std::os::unix::fs::PermissionsExt;
                m.permissions().mode() & 0o111 != 0
            });
            #[cfg(not(unix))]
            let executable = full.is_file();
            executable.then_some(full)
        })
    }
}

pub(crate) fn spawn(program: &str, args: &[&str], env: &SearchEnv) -> io::Result<Output> {
    #[cfg(windows)]
    {
        let Some(resolved) = resolve(program, env) else {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        };
        Command::new(&resolved)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
    }
    #[cfg(not(windows))]
    {
        let _ = env;
        Command::new(program).args(args).output()
    }
}

pub(crate) fn spawn_from_process(program: &str, args: &[&str]) -> io::Result<Output> {
    let env = SearchEnv::from_process()
        .map_err(|message| io::Error::new(io::ErrorKind::InvalidData, message))?;
    spawn(program, args, &env)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_filters_empty_segments_for_both_separators() {
        assert_eq!(
            split_path_entries("C:\\a;;C:\\b", ';'),
            vec![PathBuf::from("C:\\a"), PathBuf::from("C:\\b")]
        );
        assert_eq!(
            split_path_entries("/usr/bin::/usr/local/bin", ':'),
            vec![PathBuf::from("/usr/bin"), PathBuf::from("/usr/local/bin")]
        );
    }

    #[test]
    fn split_keeps_other_separator_inside_entries() {
        assert_eq!(
            split_path_entries("/a;b:/c", ':'),
            vec![PathBuf::from("/a;b"), PathBuf::from("/c")]
        );
        assert_eq!(split_path_entries("/a:b", ';'), vec![PathBuf::from("/a:b")]);
    }

    #[cfg(windows)]
    mod windows_tests {
        use super::*;

        #[test]
        fn semicolon_splits_multiple_dirs_and_colon_does_not() {
            let env = SearchEnv::new("C:\\one;C:\\two", "").unwrap();
            assert_eq!(
                env.dirs,
                vec![PathBuf::from("C:\\one"), PathBuf::from("C:\\two")]
            );
            let env = SearchEnv::new("C:\\one:C:\\two", "").unwrap();
            assert_eq!(env.dirs, vec![PathBuf::from("C:\\one:C:\\two")]);
        }

        #[test]
        fn empty_segments_are_filtered() {
            let env = SearchEnv::new("  ;;C:\\only;;", "").unwrap();
            assert_eq!(env.dirs, vec![PathBuf::from("C:\\only")]);
        }

        #[test]
        fn empty_path_and_pathext_resolve_to_none_without_error() {
            let env = SearchEnv::new("", "").unwrap();
            assert_eq!(resolve("claude", &env), None);
            assert_eq!(locate("claude", &env), None);
        }
    }

    #[cfg(unix)]
    mod unix_tests {
        use super::*;
        use std::os::unix::fs::PermissionsExt;
        use tempfile::tempdir;

        #[test]
        fn colon_splits_multiple_dirs_and_semicolon_does_not() {
            let env = SearchEnv::new("/one:/two", "").unwrap();
            assert_eq!(env.dirs, vec![PathBuf::from("/one"), PathBuf::from("/two")]);
            let env = SearchEnv::new("/one;/two", "").unwrap();
            assert_eq!(env.dirs, vec![PathBuf::from("/one;/two")]);
        }

        #[test]
        fn empty_segments_are_filtered() {
            let env = SearchEnv::new("  ::/only::", "").unwrap();
            assert_eq!(env.dirs, vec![PathBuf::from("/only")]);
        }

        #[test]
        fn empty_path_and_pathext_resolve_to_none_without_error() {
            let env = SearchEnv::new("", "").unwrap();
            assert_eq!(locate("claude", &env), None);
        }

        #[test]
        fn locates_by_executable_bit_without_pathext() {
            let dir = tempdir().unwrap();
            let executable = dir.path().join("claude");
            std::fs::write(&executable, b"#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();

            let plain = dir.path().join("plain");
            std::fs::write(&plain, b"data").unwrap();

            let env = SearchEnv::new(&dir.path().display().to_string(), "").unwrap();
            assert_eq!(locate("claude", &env), Some(executable));
            assert_eq!(locate("plain", &env), None);
        }

        #[test]
        fn explicit_path_resolves_by_file_existence() {
            let dir = tempdir().unwrap();
            let target = dir.path().join("claude");
            std::fs::write(&target, b"").unwrap();

            let env = SearchEnv::new("", "").unwrap();
            assert_eq!(locate(&target.display().to_string(), &env), Some(target));
        }
    }
}
