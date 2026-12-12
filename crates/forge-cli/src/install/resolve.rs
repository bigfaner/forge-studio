//! Windows `CreateProcess` 只认 `.exe`，须按 PATH/PATHEXT 先解析 `.cmd`/`.bat` shim 再经参数数组 spawn。

use std::env;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const SPAWNABLE_EXTENSIONS: [&str; 4] = [".com", ".exe", ".bat", ".cmd"];

const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug)]
pub(crate) struct SearchEnv {
    dirs: Vec<PathBuf>,
    extensions: Vec<&'static str>,
}

impl SearchEnv {
    pub(crate) fn from_process() -> Result<Self, String> {
        let path = env::var_os("PATH").unwrap_or_default();
        let pathext = env::var_os("PATHEXT").map_or_else(
            || DEFAULT_PATHEXT.to_owned(),
            |value| value.to_string_lossy().into_owned(),
        );
        Self::new(&path.to_string_lossy(), &pathext)
    }

    pub(crate) fn new(path: &str, pathext: &str) -> Result<Self, String> {
        let dirs = path
            .split(';')
            .filter(|entry| !entry.trim().is_empty())
            .map(PathBuf::from)
            .collect();
        Ok(Self {
            dirs,
            extensions: parse_extensions(pathext)?,
        })
    }
}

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
            let executable = std::fs::metadata(&full)
                .map(|m| {
                    use std::os::unix::fs::PermissionsExt;
                    m.permissions().mode() & 0o111 != 0
                })
                .unwrap_or(false);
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
