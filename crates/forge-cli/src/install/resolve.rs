//! Windows 下按 PATH 与 PATHEXT 把程序名解析成可执行文件绝对路径再 spawn；
//! `CreateProcess` 只解析 `.exe`，npm 安装的 `.cmd`/`.bat` shim 必须先解析出来。
//! 解析出的绝对路径仍经参数数组 spawn，不走 `cmd /c` 壳包装。

use std::env;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// 可直接 spawn 的扩展名；`.ps1` 等脚本不可直接 spawn，一律忽略。
const SPAWNABLE_EXTENSIONS: [&str; 4] = [".com", ".exe", ".bat", ".cmd"];

/// PATHEXT 缺省值（Windows 出厂口径）。
const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD";

/// 无控制台父进程下启动子进程须隐藏窗口。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 搜索环境：PATH 目录序，与 PATHEXT 过滤到可 spawn 扩展名后的顺序。
#[derive(Debug)]
pub(crate) struct SearchEnv {
    dirs: Vec<PathBuf>,
    extensions: Vec<&'static str>,
}

impl SearchEnv {
    /// 取当前进程的 PATH 与 PATHEXT。
    pub(crate) fn from_process() -> Self {
        let path = env::var_os("PATH").unwrap_or_default();
        let pathext = env::var_os("PATHEXT").map_or_else(
            || DEFAULT_PATHEXT.to_owned(),
            |value| value.to_string_lossy().into_owned(),
        );
        Self::new(&path.to_string_lossy(), &pathext)
    }

    /// 显式给定 PATH 与 PATHEXT，测试据此注入临时目录。
    pub(crate) fn new(path: &str, pathext: &str) -> Self {
        let dirs = path
            .split(';')
            .filter(|entry| !entry.trim().is_empty())
            .map(PathBuf::from)
            .collect();
        Self {
            dirs,
            extensions: parse_extensions(pathext),
        }
    }
}

fn parse_extensions(pathext: &str) -> Vec<&'static str> {
    let mut parsed: Vec<&'static str> = Vec::new();
    for entry in pathext.split(';') {
        let ext = entry.trim().to_ascii_lowercase();
        if let Some(matched) = SPAWNABLE_EXTENSIONS.into_iter().find(|s| *s == ext)
            && !parsed.contains(&matched)
        {
            parsed.push(matched);
        }
    }
    if parsed.is_empty() {
        SPAWNABLE_EXTENSIONS.to_vec()
    } else {
        parsed
    }
}

/// 按程序名在搜索环境里找可执行文件；带目录部分的程序名按显式路径解析。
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

/// 解析后经参数数组 spawn；`NotFound` 表示 PATH 上无可解析的可执行文件。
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

/// 生产路径：用当前进程的 PATH 与 PATHEXT 解析并 spawn。
pub(crate) fn spawn_from_process(program: &str, args: &[&str]) -> io::Result<Output> {
    spawn(program, args, &SearchEnv::from_process())
}
