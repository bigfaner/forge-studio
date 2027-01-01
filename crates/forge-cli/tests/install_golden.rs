//! 六格安装产物金样：整目录树文件集合相等 + 每文件内容相等，exe 绝对路径两侧统一替换为 `<EXE>`。
//! 基线由改动前实现的真实 forge install 产出（stub claude 吞 `claude mcp add`），来源见
//! fixture/golden/ORIGIN.md；任何落点、渲染或 hooks 形状的内容漂移即红。
//!
//! exe 归一：对两侧字节流扫描 `target\release\forge.exe` 与 `target\debug\forge.exe`
//! 尾缀（含反斜杠翻倍的 JSON 转义形态），命中后回溯到路径起点整段替换为 `<EXE>`，与检出位置无关；
//! 实际产物内嵌测试进程 `current_exe` 绝对路径，按运行时推导的完整路径针替换；
//! forge 根绝对路径（原始与 JSON 转义两种形态）同理整段替换为 `<FORGE_HOME>`。
//!
//! JSON 产物按键序无关的值比较：workspace 统一构建启用 serde_json preserve_order，
//! 单独构建则不带，产物键序随构建所选包集合变化，硬编码任一键序都会在另一种调用方式下复发；
//! golden 基线仍保留原字节形态。解析失败的产物（无 JSON 语义的纯文本）保持字节比较。
mod install {
    use std::path::Path;

    pub(crate) use forge_agents::install::{InstallError, InstallRequest};

    pub(crate) use forge_infra::ports::CommandRunner;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum AgentArg {
        Claude,
        Antigravity,
        Codex,
        Pi,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) enum Scope {
        #[default]
        User,
        Project,
    }

    impl std::fmt::Display for Scope {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Scope::User => write!(f, "user"),
                Scope::Project => write!(f, "project"),
            }
        }
    }

    pub(crate) mod args {
        pub(crate) use super::{AgentArg, Scope};
    }

    #[derive(Debug)]
    pub(crate) struct InstallArgs {
        pub(crate) agent: AgentArg,
        pub(crate) scope: Scope,
        pub(crate) uninstall: bool,
    }

    #[cfg(test)]
    fn dispatch(
        args: &InstallArgs,
        home_root: &Path,
        project_root: &Path,
        runner: &dyn CommandRunner,
        claude_command: Option<&str>,
        now_utc: chrono::DateTime<chrono::Utc>,
        emit: &mut dyn FnMut(bool, &str),
    ) -> Result<(), InstallError> {
        let agent = match args.agent {
            AgentArg::Claude => forge_agents::Agent::ClaudeCode,
            AgentArg::Antigravity => forge_agents::Agent::Antigravity,
            AgentArg::Codex => forge_agents::Agent::Codex,
            AgentArg::Pi => forge_agents::Agent::Pi,
        };
        let scope = match args.scope {
            Scope::User => forge_agents::Scope::User,
            Scope::Project => forge_agents::Scope::Project,
        };
        let exe = std::env::current_exe().map_err(InstallError::Io)?;
        let request = InstallRequest {
            scope,
            uninstall: args.uninstall,
            forge_home: home_root,
            home_root,
            project_root,
            exe: &exe,
            runner,
            claude_command,
            now_utc,
            eager_tool_names: &forge_mcp::tools::TOOL_NAMES,
            duplicate_override: None,
            custom_skills: &[],
            custom_experts: &[],
        };
        forge_agents::install::run(agent, &request, emit)
    }

    #[cfg(test)]
    pub(crate) fn run(
        args: &InstallArgs,
        home_root: &Path,
        project_root: &Path,
        runner: &dyn CommandRunner,
        claude_command: Option<&str>,
    ) -> Result<(), InstallError> {
        dispatch(
            args,
            home_root,
            project_root,
            runner,
            claude_command,
            chrono::Utc::now(),
            &mut |stdout, line| {
                if stdout {
                    println!("{line}");
                } else {
                    eprintln!("{line}");
                }
            },
        )
    }

    #[cfg(test)]
    pub(crate) fn run_with_reporter(
        args: &InstallArgs,
        home_root: &Path,
        project_root: &Path,
        runner: &dyn CommandRunner,
        claude_command: Option<&str>,
        emit: &mut dyn FnMut(bool, &str),
    ) -> Result<(), InstallError> {
        dispatch(
            args,
            home_root,
            project_root,
            runner,
            claude_command,
            chrono::Utc::now(),
            emit,
        )
    }
}

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use install::args::{AgentArg, Scope};
use install::{CommandRunner, InstallArgs};

const GOLDEN_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/golden");

#[cfg(test)]
struct NoopRunner;

#[cfg(test)]
impl CommandRunner for NoopRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Ok(RunOutput {
            stdout: String::new(),
            stderr: String::new(),
            code: 0,
        })
    }
}

#[cfg(test)]
use forge_infra::ports::{RunError, RunOutput};
#[cfg(test)]
use tempfile::tempdir;

#[cfg(test)]
fn must<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => unreachable!("前置步骤失败：{error:?}"),
    }
}

#[cfg(test)]
fn walk(dir: &Path, prefix: &Path, out: &mut BTreeSet<PathBuf>) {
    for entry in must(fs::read_dir(dir)) {
        let entry = must(entry);
        let path = entry.path();
        let rel = prefix.join(entry.file_name());
        if path.is_dir() {
            walk(&path, &rel, out);
        } else {
            out.insert(rel);
        }
    }
}

#[cfg(test)]
fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if haystack.len() < needle.len() {
        return None;
    }
    (0..=haystack.len() - needle.len()).find(|&i| &haystack[i..i + needle.len()] == needle)
}

/// exe 归一尾缀：不绑定采集时检出的绝对路径，对任意检出位置的
/// `target\<profile>\forge.exe` 尾缀回溯归一（Root cause: 旧实现从 CARGO_MANIFEST_DIR
/// 推导唯一绝对路径，金样内嵌主检出路径，worktree 检出下两侧路径永不相等）。
const EXE_TAILS: [&str; 2] = ["target\\release\\forge.exe", "target\\debug\\forge.exe"];

#[cfg(test)]
fn exe_needles() -> Vec<String> {
    let mut needles: Vec<String> = EXE_TAILS
        .iter()
        .flat_map(|tail| [tail.replace('\\', "\\\\"), (*tail).to_string()])
        .collect();
    let test_exe = std::env::current_exe()
        .expect("当前测试二进制路径")
        .to_string_lossy()
        .into_owned();
    needles.push(test_exe.replace('\\', "\\\\"));
    needles.push(test_exe);
    needles
}

#[cfg(test)]
fn is_path_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'\\' | b'/' | b'.' | b'_' | b'-' | b':')
}

/// 命中尾缀后向前回溯到路径起点（前一个字节不再是路径字符，即引号/空白/串边界），
/// 从起点到尾缀末尾整段替换——对盘符、UNC 与任意检出深度均成立。
#[cfg(test)]
fn replace_tail_from_path_start(haystack: &[u8], needle: &[u8], replacement: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(haystack.len());
    let mut rest = haystack;
    while let Some(index) = find_subslice(rest, needle) {
        out.extend_from_slice(&rest[..index]);
        let mut start = out.len();
        while start > 0 && is_path_byte(out[start - 1]) {
            start -= 1;
        }
        out.truncate(start);
        out.extend_from_slice(replacement);
        rest = &rest[index + needle.len()..];
    }
    out.extend_from_slice(rest);
    out
}

#[cfg(test)]
fn with_exe_placeholder(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    for needle in exe_needles() {
        out = replace_tail_from_path_start(&out, needle.as_bytes(), b"<EXE>");
    }
    out
}

#[cfg(test)]
fn with_forge_home_placeholder(bytes: &[u8], forge_home: &Path) -> Vec<u8> {
    let raw = forge_home.to_string_lossy().into_owned();
    let mut out = bytes.to_vec();
    for needle in [raw.replace('\\', "\\\\"), raw] {
        out = replace_tail_from_path_start(&out, needle.as_bytes(), b"<FORGE_HOME>");
    }
    out
}

#[cfg(test)]
fn normalized_artifact(rel: &Path, bytes: &[u8], forge_home: &Path) -> Vec<u8> {
    let mut normalized = with_forge_home_placeholder(&with_exe_placeholder(bytes), forge_home);
    if rel == Path::new(".codex").join("config.toml") {
        for line in normalized.split_mut(|b| *b == b'\n') {
            if line == b"command = '<EXE>'" {
                line.copy_from_slice(br#"command = "<EXE>""#);
            }
            if line == b"FORGE_HOME = '<FORGE_HOME>'" {
                line.copy_from_slice(br#"FORGE_HOME = "<FORGE_HOME>""#);
            }
        }
    }
    normalized
}

#[test]
fn codex_executable_quotes_normalize_only_the_complete_command_line() {
    let path = Path::new(".codex").join("config.toml");
    let forge_home = Path::new("/tmp/forge-home");
    let expected = b"command = \"<EXE>\"\nargs = [\"mcp\"]\nFORGE_HOME = \"<FORGE_HOME>\"\n";
    let literal = b"command = '<EXE>'\nargs = [\"mcp\"]\nFORGE_HOME = '/tmp/forge-home'\n";
    assert_eq!(normalized_artifact(&path, literal, forge_home), expected);
    assert_eq!(
        normalized_artifact(Path::new("other.toml"), literal, forge_home),
        b"command = '<EXE>'\nargs = [\"mcp\"]\nFORGE_HOME = '<FORGE_HOME>'\n"
    );
    for changed in [
        b"command = 'other'\nargs = [\"mcp\"]\n".as_slice(),
        b"command = '<EXE>'\nargs = [\"mcp\"]\nextra = true\n",
        b"command = '<EXE>' # comment\nargs = [\"mcp\"]\n",
        b"command = \"<EXE>\"\nargs = [\"mcp\"]\nFORGE_HOME = '<FORGE_HOME>' # comment\n",
    ] {
        assert_ne!(normalized_artifact(&path, changed, forge_home), expected);
    }
}

#[cfg(test)]
fn compare_tree(golden_cell: &Path, actual_root: &Path, forge_home: &Path, label: &str) {
    let (mut golden_files, mut actual_files) = (BTreeSet::new(), BTreeSet::new());
    walk(golden_cell, Path::new(""), &mut golden_files);
    walk(actual_root, Path::new(""), &mut actual_files);
    if golden_files != actual_files {
        let golden_only: Vec<_> = golden_files.difference(&actual_files).collect();
        let actual_only: Vec<_> = actual_files.difference(&golden_files).collect();
        panic!(
            "[{label}] 文件集合不一致：golden 独有 {golden_only:?}，actual 独有 {actual_only:?}"
        );
    }
    for rel in &golden_files {
        let golden = normalized_artifact(rel, &must(fs::read(golden_cell.join(rel))), forge_home);
        let actual = normalized_artifact(rel, &must(fs::read(actual_root.join(rel))), forge_home);
        let golden_json = serde_json::from_slice::<serde_json::Value>(&golden).ok();
        let actual_json = serde_json::from_slice::<serde_json::Value>(&actual).ok();
        match (golden_json, actual_json) {
            (Some(golden_value), Some(actual_value)) => assert_eq!(
                golden_value, actual_value,
                "[{label}] JSON 值不一致：{rel:?}"
            ),
            _ => assert_eq!(golden, actual, "[{label}] 字节不一致：{rel:?}"),
        }
    }
}

use forge_agents::Agent;
fn arg_of(agent: Agent) -> AgentArg {
    match agent {
        Agent::ClaudeCode => AgentArg::Claude,
        Agent::Antigravity => AgentArg::Antigravity,
        Agent::Codex => AgentArg::Codex,
        Agent::Pi => AgentArg::Pi,
        Agent::OpenCode => unreachable!("opencode CLI 参数暂未接入"),
    }
}
#[cfg(test)]
fn run_golden_cell(agent: Agent, scope: Scope) {
    let home = must(tempdir());
    let args = InstallArgs {
        agent: arg_of(agent),
        scope,
        uninstall: false,
    };
    must(install::run(
        &args,
        home.path(),
        home.path(),
        &NoopRunner,
        Some("claude"),
    ));
    let cell = format!("{}-{}", agent.definition().identity.cli_name, scope);
    compare_tree(
        &Path::new(GOLDEN_ROOT).join(&cell),
        home.path(),
        home.path(),
        &cell,
    );
}

/// 可红反例：归一不得绑定采集时主检出的绝对路径——任意检出位置内嵌的
/// `target\<profile>\forge.exe` 尾缀路径（原始与 JSON 转义两种形态）都应整段替换为 `<EXE>`。
#[test]
fn exe_normalization_is_independent_of_checkout_location() {
    let json_escaped =
        br#"{"command": "Y:\\other-checkout\\target\\release\\forge.exe\" hook pre"}"#;
    let raw = br#"{"command": "Y:\other-checkout\target\release\forge.exe hook pre"}"#;
    for bytes in [json_escaped.as_slice(), raw.as_slice()] {
        let normalized =
            String::from_utf8(with_exe_placeholder(bytes)).expect("归一后的产物仍是 UTF-8 文本");
        assert!(
            !normalized.contains("other-checkout"),
            "检出绝对路径未被归一：{normalized}"
        );
        assert!(
            normalized.contains("<EXE>"),
            "归一后缺少 <EXE> 占位：{normalized}"
        );
    }
}

#[test]
fn golden_claude_user_tree_matches() {
    run_golden_cell(Agent::ClaudeCode, Scope::User);
}

#[test]
fn golden_claude_project_tree_matches() {
    run_golden_cell(Agent::ClaudeCode, Scope::Project);
}

#[test]
fn golden_agy_user_tree_matches() {
    run_golden_cell(Agent::Antigravity, Scope::User);
}

#[test]
fn golden_agy_project_tree_matches() {
    run_golden_cell(Agent::Antigravity, Scope::Project);
}

#[test]
fn golden_codex_user_tree_matches() {
    run_golden_cell(Agent::Codex, Scope::User);
}

#[test]
fn golden_codex_project_tree_matches() {
    run_golden_cell(Agent::Codex, Scope::Project);
}

#[cfg(test)]
fn install_stdout_lines(agent: Agent, scope: Scope) -> Vec<String> {
    let home = must(tempdir());
    let args = InstallArgs {
        agent: arg_of(agent),
        scope,
        uninstall: false,
    };
    let mut lines = Vec::new();
    must(install::run_with_reporter(
        &args,
        home.path(),
        home.path(),
        &NoopRunner,
        Some("claude"),
        &mut |stdout, line| {
            if stdout {
                lines.push(line.to_owned());
            }
        },
    ));
    lines
}

/// 提示行基线：逐字取自改动前实现的三个常量与两级分组顺序。
#[cfg(test)]
fn expected_hints(agent: Agent, scope: Scope) -> Vec<&'static str> {
    match (agent, scope) {
        (Agent::Antigravity, _) => vec![
            "提示：请在 Antigravity App 界面放行 forge 的 MCP 工具（App 侧权限不在本命令写入范围内）。",
            "提示：全局与项目级同时定义同名服务 forge 时会冲突，先运行的服务占住名字。",
        ],
        (Agent::Codex, Scope::User) => vec![
            "提示：用户级与项目级同时定义同名服务 forge 时会冲突，请避免两级同时安装。",
            "提示：Codex 对本地/项目 hooks.json 按内容哈希做信任审查，请在 Codex 交互界面中执行一次 /hooks 确认信任。",
        ],
        (Agent::Codex, Scope::Project) => vec![
            "提示：用户级与项目级同时定义同名服务 forge 时会冲突，请避免两级同时安装。",
            "提示：Codex 对本地/项目 hooks.json 按内容哈希做信任审查，请在 Codex 交互界面中执行一次 /hooks 确认信任。",
            "提示：项目级 .codex/config.toml 仅在 Codex 受信任项目中生效。",
            "提示：项目级 .agents/skills/ 与 Antigravity 项目级技能路径重合，请留意跨宿主覆盖冲突风险。",
        ],
        (Agent::ClaudeCode, _) => vec![],
        (Agent::Pi, Scope::User) => {
            vec!["提示：用户级与项目级同时定义同名服务 forge 时会冲突，请避免两级同时安装。"]
        }
        (Agent::Pi, Scope::Project) => vec![
            "提示：用户级与项目级同时定义同名服务 forge 时会冲突，请避免两级同时安装。",
            "提示：Pi 对未受信任项目的 .pi/ 扩展与配置默认不自动生效，请在项目目录执行 pi --approve 或在 Pi 交互界面确认项目信任。",
        ],
        (Agent::OpenCode, _) => vec![
            "提示：用户级与项目级同时定义同名服务 forge 时会冲突，请避免两级同时安装。",
            "提示：若目标为手写 opencode.jsonc，写回时将以标准格式化 JSON 覆盖且不保留手写注释。",
        ],
    }
}

#[test]
fn install_hints_line_sequence_matches_pre_change_output() {
    for (agent, scope) in [
        (Agent::ClaudeCode, Scope::User),
        (Agent::ClaudeCode, Scope::Project),
        (Agent::Antigravity, Scope::User),
        (Agent::Antigravity, Scope::Project),
        (Agent::Codex, Scope::User),
        (Agent::Codex, Scope::Project),
    ] {
        let lines = install_stdout_lines(agent, scope);
        let expected = expected_hints(agent, scope);
        assert!(
            lines.len() >= expected.len(),
            "{agent:?} {scope:?} stdout 行数少于提示行数：{lines:?}"
        );
        let tail = &lines[lines.len() - expected.len()..];
        assert_eq!(
            tail,
            expected.as_slice(),
            "{agent:?} {scope:?} 提示行序与改动前不一致"
        );
    }
}
