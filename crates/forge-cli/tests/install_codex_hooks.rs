mod install {
    use std::path::Path;

    pub(crate) use forge_agents::install::{InstallError, InstallRequest};

    pub(crate) use forge_infra::ports::CommandRunner;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum AgentArg {
        #[expect(
            dead_code,
            reason = "测试装配 shim 保留完整枚举形状，本文件用例不构造该变体"
        )]
        Claude,
        #[expect(
            dead_code,
            reason = "测试装配 shim 保留完整枚举形状，本文件用例不构造该变体"
        )]
        Antigravity,
        Codex,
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

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use tempfile::tempdir;

use forge_infra::ports::{RunError, RunOutput};

use install::{
    CommandRunner, InstallArgs, InstallError,
    args::{AgentArg, Scope},
};

use forge_agents::{Agent, Outcome, install as hooks_install, uninstall as hooks_uninstall};

const CODEX_PRE_TOOL_USE_MATCHER: &str = "mcp__forge__.*";

struct RejectAnyCallRunner {
    calls: AtomicUsize,
}

impl RejectAnyCallRunner {
    fn new() -> Self {
        Self {
            calls: AtomicUsize::new(0),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl CommandRunner for RejectAnyCallRunner {
    fn run(&self, program: &str, args: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        unreachable!("Codex 安装卸载不应调用外部命令，实际收到：{program} {args:?}");
    }
}

fn must<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(e) => unreachable!("前置步骤失败：{e:?}"),
    }
}

fn must_ref<T>(value: Option<T>, message: &str) -> T {
    match value {
        Some(value) => value,
        None => unreachable!("{message}"),
    }
}

fn codex_args(scope: Scope, uninstall: bool) -> InstallArgs {
    InstallArgs {
        agent: AgentArg::Codex,
        scope,
        uninstall,
    }
}

fn run_with_log(
    args: &InstallArgs,
    home: &Path,
    project: &Path,
) -> Result<Vec<(bool, String)>, InstallError> {
    let runner = RejectAnyCallRunner::new();
    let mut lines = Vec::new();
    let res =
        install::run_with_reporter(args, home, project, &runner, None, &mut |stdout, line| {
            lines.push((stdout, line.to_string()));
        });
    assert_eq!(runner.call_count(), 0);
    res.map(|()| lines)
}

fn read_json(file: &Path) -> Value {
    must(serde_json::from_str(&must(fs::read_to_string(file))))
}

fn codex_command(exe: &Path, cli: &str) -> String {
    let call_operator = if cfg!(windows) { "& " } else { "" };
    format!(
        "{call_operator}\"{}\" hook {cli} --agent codex",
        exe.display()
    )
}

fn assert_four_codex_entries(hooks: &Value, expected_exe: Option<&Path>) {
    let pre = must_ref(hooks["PreToolUse"].as_array(), "PreToolUse 应为数组");
    assert_eq!(pre.len(), 1);
    assert_eq!(pre[0]["matcher"], json!(CODEX_PRE_TOOL_USE_MATCHER));
    assert_eq!(pre[0]["hooks"][0]["type"], json!("command"));
    assert_eq!(pre[0]["hooks"][0]["timeout"], json!(10));
    let pre_cmd = must_ref(pre[0]["hooks"][0]["command"].as_str(), "command 应为字符串");
    assert!(pre_cmd.ends_with("hook pre-tool-use --agent codex"));
    if let Some(exe) = expected_exe {
        assert_eq!(pre_cmd, codex_command(exe, "pre-tool-use"));
    }

    for (event, cli) in [
        ("SubagentStart", "worker-start"),
        ("SubagentStop", "worker-stop"),
        ("Stop", "stop"),
    ] {
        let groups = must_ref(hooks[event].as_array(), "无 matcher 事件应为组数组");
        assert_eq!(groups.len(), 1, "{event} 应恰有 1 组");
        assert!(groups[0].get("matcher").is_none(), "{event} 不应带 matcher");
        assert_eq!(groups[0]["hooks"][0]["type"], json!("command"));
        assert_eq!(groups[0]["hooks"][0]["timeout"], json!(10));
        let cmd = must_ref(
            groups[0]["hooks"][0]["command"].as_str(),
            "command 应为字符串",
        );
        assert!(cmd.ends_with(&format!("hook {cli} --agent codex")));
        if let Some(exe) = expected_exe {
            assert_eq!(cmd, codex_command(exe, cli));
        }
    }
}

#[test]
fn user_install_writes_four_entries_and_emits_trust_hint() {
    let home = must(tempdir());
    let project = must(tempdir());

    let lines = must(run_with_log(
        &codex_args(Scope::User, false),
        home.path(),
        project.path(),
    ));

    let hooks_file = home.path().join(".codex").join("hooks.json");
    let root = read_json(&hooks_file);
    assert!(root["hooks"].is_object());
    let current_exe = must(std::env::current_exe());
    assert_four_codex_entries(&root["hooks"], Some(&current_exe));
    assert!(!project.path().join(".codex").join("hooks.json").exists());

    let stdout_lines: Vec<&str> = lines
        .iter()
        .filter(|(out, _)| *out)
        .map(|(_, line)| line.as_str())
        .collect();
    assert!(
        stdout_lines
            .iter()
            .any(|line| line.contains("/hooks") && line.contains("信任"))
    );
}

#[test]
fn project_install_writes_four_entries_and_emits_trust_hint() {
    let home = must(tempdir());
    let project = must(tempdir());

    let lines = must(run_with_log(
        &codex_args(Scope::Project, false),
        home.path(),
        project.path(),
    ));

    let hooks_file = project.path().join(".codex").join("hooks.json");
    let root = read_json(&hooks_file);
    assert!(root["hooks"].is_object());
    let current_exe = must(std::env::current_exe());
    assert_four_codex_entries(&root["hooks"], Some(&current_exe));
    assert!(!home.path().join(".codex").join("hooks.json").exists());

    let stdout_lines: Vec<&str> = lines
        .iter()
        .filter(|(out, _)| *out)
        .map(|(_, line)| line.as_str())
        .collect();
    assert!(
        stdout_lines
            .iter()
            .any(|line| line.contains("/hooks") && line.contains("信任"))
    );
}

#[test]
fn install_and_uninstall_preserve_foreign_entries_and_keep_empty_hooks_object() {
    let home = must(tempdir());
    let project = must(tempdir());
    let hooks_file = home.path().join(".codex").join("hooks.json");
    must(fs::create_dir_all(
        hooks_file.parent().unwrap_or(home.path()),
    ));

    let foreign_session = json!([{
        "hooks": [{ "type": "command", "command": "other-session-init" }]
    }]);
    let foreign_pre_tool = json!({
        "matcher": "Write",
        "hooks": [{ "type": "command", "command": "other-pre-write" }]
    });
    let initial = json!({
        "extra": { "keep": 42 },
        "hooks": {
            "SessionStart": foreign_session,
            "PreToolUse": [foreign_pre_tool.clone()]
        }
    });
    must(fs::write(
        &hooks_file,
        must(serde_json::to_string_pretty(&initial)),
    ));

    must(run_with_log(
        &codex_args(Scope::User, false),
        home.path(),
        project.path(),
    ));

    let after_install = read_json(&hooks_file);
    assert_eq!(after_install["extra"], json!({ "keep": 42 }));
    assert_eq!(after_install["hooks"]["SessionStart"], foreign_session);
    let pre = must_ref(
        after_install["hooks"]["PreToolUse"].as_array(),
        "PreToolUse 数组",
    );
    assert_eq!(pre.len(), 2);
    assert_eq!(pre[0], foreign_pre_tool);
    assert_eq!(pre[1]["matcher"], json!(CODEX_PRE_TOOL_USE_MATCHER));

    must(run_with_log(
        &codex_args(Scope::User, true),
        home.path(),
        project.path(),
    ));

    let after_uninstall = read_json(&hooks_file);
    assert_eq!(after_uninstall["extra"], json!({ "keep": 42 }));
    assert_eq!(after_uninstall["hooks"]["SessionStart"], foreign_session);
    assert_eq!(
        after_uninstall["hooks"]["PreToolUse"],
        json!([foreign_pre_tool])
    );
    for event in ["SubagentStart", "SubagentStop", "Stop"] {
        assert!(after_uninstall["hooks"].get(event).is_none());
    }

    let clean_file = project.path().join(".codex").join("hooks.json");
    must(run_with_log(
        &codex_args(Scope::Project, false),
        home.path(),
        project.path(),
    ));
    must(run_with_log(
        &codex_args(Scope::Project, true),
        home.path(),
        project.path(),
    ));
    let after_clean_uninstall = read_json(&clean_file);
    assert_eq!(after_clean_uninstall, json!({ "hooks": {} }));
}

#[test]
fn repeat_install_with_changed_exe_replaces_idempotently() {
    let dir = must(tempdir());
    let hooks_file = dir.path().join("hooks.json");
    let old_exe = PathBuf::from("/old/bin/forge");
    let new_exe = PathBuf::from("/new/bin/forge");

    must(fs::write(
        &hooks_file,
        must(serde_json::to_string_pretty(&json!({
            "hooks": {
                "SessionStart": [{ "hooks": [{ "type": "command", "command": "keep-me" }] }],
                "PreToolUse": [{ "matcher": "Bash", "hooks": [{ "type": "command", "command": "keep-bash" }] }]
            }
        }))),
    ));

    assert_eq!(
        must(hooks_install(
            Agent::Codex.definition(),
            &hooks_file,
            &old_exe
        )),
        Outcome::Written
    );
    assert_eq!(
        must(hooks_install(
            Agent::Codex.definition(),
            &hooks_file,
            &new_exe
        )),
        Outcome::Written
    );

    let root = read_json(&hooks_file);
    assert_eq!(
        root["hooks"]["SessionStart"],
        json!([{ "hooks": [{ "type": "command", "command": "keep-me" }] }])
    );
    let pre = must_ref(root["hooks"]["PreToolUse"].as_array(), "PreToolUse 数组");
    assert_eq!(pre.len(), 2);
    assert_eq!(pre[0]["matcher"], json!("Bash"));
    assert_eq!(
        pre[1]["hooks"][0]["command"],
        json!(codex_command(Path::new("/new/bin/forge"), "pre-tool-use"))
    );
    for (event, cli) in [
        ("SubagentStart", "worker-start"),
        ("SubagentStop", "worker-stop"),
        ("Stop", "stop"),
    ] {
        let groups = must_ref(root["hooks"][event].as_array(), "event 数组");
        assert_eq!(groups.len(), 1);
        assert_eq!(
            groups[0]["hooks"][0]["command"],
            json!(codex_command(Path::new("/new/bin/forge"), cli))
        );
    }

    let serialized = must(serde_json::to_string(&root));
    assert!(!serialized.contains("/old/bin/forge"));
}

#[test]
fn empty_or_whitespace_hooks_file_is_treated_as_empty_object() {
    for content in ["", "   \n\t  "] {
        let home = must(tempdir());
        let project = must(tempdir());
        let hooks_file = home.path().join(".codex").join("hooks.json");
        must(fs::create_dir_all(
            hooks_file.parent().unwrap_or(home.path()),
        ));
        must(fs::write(&hooks_file, content));

        must(run_with_log(
            &codex_args(Scope::User, false),
            home.path(),
            project.path(),
        ));

        let root = read_json(&hooks_file);
        assert_four_codex_entries(&root["hooks"], None);
    }
}

#[test]
fn invalid_hooks_json_aborts_install_with_zero_writes() {
    for raw in [
        "{broken",
        "[]",
        r#"{"hooks":[]}"#,
        r#"{"hooks":{"PreToolUse":{}}}"#,
    ] {
        let home = must(tempdir());
        let project = must(tempdir());
        let hooks_file = home.path().join(".codex").join("hooks.json");
        must(fs::create_dir_all(
            hooks_file.parent().unwrap_or(home.path()),
        ));
        must(fs::write(&hooks_file, raw));

        let err = run_with_log(&codex_args(Scope::User, false), home.path(), project.path());
        assert!(
            matches!(&err, Err(InstallError::Io(e)) if e.kind() == io::ErrorKind::InvalidData),
            "期望 InvalidData 错误，实际：{err:?}"
        );
        assert_eq!(must(fs::read_to_string(&hooks_file)), raw);
        assert!(!home.path().join(".codex").join("config.toml").exists());
        assert!(!home.path().join(".codex").join("AGENTS.md").exists());
        assert!(!home.path().join(".codex").join("skills").exists());
        assert!(!home.path().join(".codex").join("agents").exists());
    }
}

#[test]
fn uninstall_when_absent_returns_absent_without_creating_file() {
    let dir = must(tempdir());
    let missing = dir.path().join(".codex").join("hooks.json");
    let outcome = must(hooks_uninstall(Agent::Codex.definition(), &missing));
    assert_eq!(outcome, Outcome::Absent);
    assert!(!missing.exists());

    let home = must(tempdir());
    let project = must(tempdir());
    let lines = must(run_with_log(
        &codex_args(Scope::User, true),
        home.path(),
        project.path(),
    ));
    assert!(!home.path().join(".codex").join("hooks.json").exists());
    assert!(
        lines
            .iter()
            .any(|(out, line)| !out && line.contains("无本应用 hook 条目"))
    );
}
