//! Windows .cmd shim 解析与真实 spawn 的可红性测试：PATH/PATHEXT 解析、
//! 带空格路径、`--` 参数原样传递、缺失报错；全程临时目录，不触真实 ~/.claude。
#![cfg(windows)]
#[path = "../src/install/resolve.rs"]
mod resolve;

use std::fs;
use std::io::ErrorKind;
use tempfile::tempdir;

use resolve::{SearchEnv, resolve};

/// 生产装配入口（进程 PATH/PATHEXT 驱动）的缺失报错路径：程序名在任何机器 PATH 上都不存在，判定机器无关。
#[test]
fn spawn_from_process_reports_not_found_for_absent_program() {
    let outcome = resolve::spawn_from_process("forge-studio-probe-absent-cmd", &["mcp"]);
    assert!(
        matches!(&outcome, Err(e) if e.kind() == ErrorKind::NotFound),
        "进程 PATH 上不存在的程序名应报 NotFound：{outcome:?}"
    );
}

/// 测试里的确定性取值：失败即视为用例前置步骤被破坏。
fn must<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(e) => unreachable!("前置步骤失败：{e:?}"),
    }
}

fn some<T>(value: Option<T>) -> T {
    match value {
        Some(v) => v,
        None => unreachable!("前置步骤失败：缺值"),
    }
}

/// echo 收到的参数行，供断言参数数组原样传递。
const ECHO_ARGS_CMD: &str = "@echo off\r\necho args=%*\r\n";

fn dir_with_claude_cmd(name: &str) -> tempfile::TempDir {
    let dir = must(tempdir());
    let sub = dir.path().join(name);
    must(fs::create_dir_all(&sub));
    must(fs::write(sub.join("claude.cmd"), ECHO_ARGS_CMD));
    dir
}

#[test]
fn pathext_without_spawnable_extension_errors_explicitly() {
    let dir = dir_with_claude_cmd("tools");
    let sub = dir.path().join("tools");
    let outcome = SearchEnv::new(&sub.display().to_string(), ".PS1;.TXT");
    let Err(message) = outcome else {
        unreachable!("PATHEXT 无可启动扩展名应显式报错，不静默回退缺省序");
    };
    assert!(
        message.contains("PATHEXT") && message.contains(".cmd"),
        "报错应说明原因与可启动扩展名口径：{message}"
    );
}

#[test]
fn empty_pathext_keeps_factory_default_order() {
    let dir = dir_with_claude_cmd("bin");
    let sub = dir.path().join("bin");
    must(fs::write(sub.join("claude.exe"), "MZ"));
    let env = must(SearchEnv::new(&sub.display().to_string(), ""));

    assert_eq!(
        some(resolve("claude", &env)),
        sub.join("claude.exe"),
        "PATHEXT 整串为空按出厂缺省序"
    );
    assert_eq!(
        some(resolve::locate("claude", &env)),
        sub.join("claude.exe"),
        "缺席判定与解析同源"
    );
}

#[test]
fn resolves_cmd_shim_ignoring_ps1_by_pathext() {
    let dir = dir_with_claude_cmd("tools");
    let sub = dir.path().join("tools");
    must(fs::write(sub.join("claude.ps1"), "@echo off\r\n"));
    let env = must(SearchEnv::new(&sub.display().to_string(), ".PS1;.CMD;.EXE"));

    let resolved = some(resolve("claude", &env));
    assert_eq!(
        resolved,
        sub.join("claude.cmd"),
        "PATHEXT 过滤掉 .ps1 后解析到 .cmd"
    );
}

#[test]
fn resolves_program_with_explicit_extension_in_path_dir() {
    let dir = dir_with_claude_cmd("bin");
    let sub = dir.path().join("bin");
    // 解析只做文件存在性判定，占位文件即可。
    must(fs::write(sub.join("claude.exe"), "MZ"));
    let env = must(SearchEnv::new(&sub.display().to_string(), ""));

    assert_eq!(
        some(resolve("claude.exe", &env)),
        sub.join("claude.exe"),
        "PATH 目录下带扩展名的程序名直接命中"
    );
    assert_eq!(
        some(resolve("claude", &env)),
        sub.join("claude.exe"),
        "裸程序名按 PATHEXT 顺序解析，.exe 先于 .cmd"
    );
}

#[test]
fn resolves_explicit_path_containing_spaces() {
    let dir = dir_with_claude_cmd("dir with space");
    let sub = dir.path().join("dir with space");
    let env = must(SearchEnv::new("C:\\nowhere", ""));

    let explicit = format!("{}\\claude", sub.display());
    assert_eq!(
        some(resolve(&explicit, &env)),
        sub.join("claude.cmd"),
        "显式路径含空格时按路径解析"
    );
    let ps1 = format!("{}\\claude.ps1", sub.display());
    assert!(
        resolve(&ps1, &env).is_none(),
        ".ps1 不可直接 spawn，显式给出也不解析"
    );
}

#[test]
fn spawn_passes_arg_array_through_with_spaces() {
    let dir = dir_with_claude_cmd("path with space");
    let sub = dir.path().join("path with space");
    let env = must(SearchEnv::new(&sub.display().to_string(), ".CMD"));

    let output = must(resolve::spawn(
        "claude",
        &["mcp", "--scope", "arg with space", "--", "x y"],
        &env,
    ));
    assert_eq!(output.status.code(), Some(0), "cmd shim 应成功退出");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("args=mcp --scope \"arg with space\" -- \"x y\""),
        "`--` 与带空格参数应经参数数组原样传递（cmd 回显对含空格参数加引号）：{stdout}"
    );
}

#[test]
fn spawn_reports_not_found_when_nothing_resolves() {
    let dir = must(tempdir());
    let env = must(SearchEnv::new(&dir.path().display().to_string(), ".CMD"));

    let outcome = resolve::spawn("claude", &["mcp"], &env);
    assert!(
        matches!(&outcome, Err(e) if e.kind() == ErrorKind::NotFound),
        "PATH 上无可解析可执行文件应报 NotFound：{outcome:?}"
    );
    assert!(
        resolve::locate("claude", &env).is_none(),
        "无可解析可执行文件时缺席判定应为 None"
    );
}
