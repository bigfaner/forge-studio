//! hook 配置的写入、幂等与按标记摘除：两个宿主的落点形状、重复安装去重、卸载只摘自己的。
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
}

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tempfile::tempdir;

use forge_infra::ports::{RunError, RunOutput};

use install::{
    InstallArgs,
    args::{AgentArg, Scope},
};

use forge_agents::Agent;

const CLAUDE_PRE_TOOL_USE_MATCHER: &str = "mcp__forge__|^Agent$|^Task$";
const AGY_PRE_TOOL_USE_MATCHER: &str = "call_mcp_tool|mcp_forge_.*|invoke_subagent";

struct NoopRunner;

impl forge_infra::ports::CommandRunner for NoopRunner {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Ok(RunOutput {
            stdout: String::new(),
            stderr: String::new(),
            code: 0,
        })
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

fn arg_of(agent: Agent) -> AgentArg {
    match agent {
        Agent::ClaudeCode => AgentArg::Claude,
        Agent::Antigravity => AgentArg::Antigravity,
        Agent::Codex => AgentArg::Codex,
        Agent::Pi => AgentArg::Pi,
        Agent::OpenCode => unreachable!("opencode CLI 参数暂未接入"),
    }
}
fn install_args(agent: Agent) -> InstallArgs {
    InstallArgs {
        agent: arg_of(agent),
        scope: Scope::User,
        uninstall: false,
    }
}

fn uninstall_args(agent: Agent) -> InstallArgs {
    InstallArgs {
        agent: arg_of(agent),
        scope: Scope::User,
        uninstall: true,
    }
}

fn read_json(file: &Path) -> Value {
    must(serde_json::from_str(&must(fs::read_to_string(file))))
}

fn run_home(agent: Agent, uninstall: bool, home: &Path) {
    let args = if uninstall {
        uninstall_args(agent)
    } else {
        install_args(agent)
    };
    must(install::run(&args, home, home, &NoopRunner, Some("claude")));
}

fn assert_command(handler: &Value, suffix: &str) {
    let command = must_ref(handler["command"].as_str(), "command 应为字符串");
    assert!(
        command.ends_with(suffix),
        "命令应以 {suffix} 结尾：{command}"
    );
}

#[test]
fn claude_install_writes_four_entries_into_user_settings() {
    let home = must(tempdir());
    run_home(Agent::ClaudeCode, false, home.path());

    let file = home.path().join(".claude").join("settings.json");
    let root = read_json(&file);
    let hooks = &root["hooks"];
    assert!(hooks.is_object(), "hooks 应为对象：{root}");

    let pre = must_ref(hooks["PreToolUse"].as_array(), "PreToolUse 组数组");
    assert_eq!(pre.len(), 1);
    assert_eq!(pre[0]["matcher"], json!(CLAUDE_PRE_TOOL_USE_MATCHER));
    assert_eq!(pre[0]["hooks"][0]["type"], "command");
    assert_command(&pre[0]["hooks"][0], "hook pre-tool-use --agent claude");
    for (event, cli) in [
        ("SubagentStart", "worker-start"),
        ("SubagentStop", "worker-stop"),
        ("Stop", "stop"),
    ] {
        let groups = must_ref(hooks[event].as_array(), "无 matcher 组数组");
        assert_eq!(groups.len(), 1, "{event} 应恰一组");
        assert!(groups[0].get("matcher").is_none(), "{event} 不带 matcher");
        assert_command(
            &groups[0]["hooks"][0],
            &format!("hook {cli} --agent claude"),
        );
    }
}

#[test]
fn agy_install_writes_three_entries_without_worker_stop() {
    let home = must(tempdir());
    run_home(Agent::Antigravity, false, home.path());

    let file = home
        .path()
        .join(".gemini")
        .join("config")
        .join("hooks.json");
    let root = read_json(&file);
    let forge = &root["forge-studio"];
    assert!(forge.is_object(), "forge-studio 键应为事件映射：{root}");

    let pre = must_ref(forge["PreToolUse"].as_array(), "带 matcher 组");
    assert_eq!(pre.len(), 1);
    assert_eq!(pre[0]["matcher"], json!(AGY_PRE_TOOL_USE_MATCHER));
    assert_command(&pre[0]["hooks"][0], "hook pre-tool-use --agent agy");
    for (event, cli) in [("SessionStart", "worker-start"), ("Stop", "stop")] {
        let handlers = must_ref(forge[event].as_array(), "直接 handler 数组");
        assert_eq!(handlers.len(), 1, "{event} 应为直接 handler 数组");
        assert!(handlers[0].get("matcher").is_none());
        assert_command(&handlers[0], &format!("hook {cli} --agent agy"));
    }
    assert!(
        forge.get("SubagentStop").is_none() && forge.get("SubagentStart").is_none(),
        "Antigravity 不挂 worker-stop：{forge}"
    );
}

#[test]
fn repeated_install_is_idempotent_for_both_hosts() {
    let home = must(tempdir());
    for agent in [Agent::ClaudeCode, Agent::Antigravity] {
        run_home(agent, false, home.path());
        run_home(agent, false, home.path());

        let file = match agent {
            Agent::ClaudeCode => home.path().join(".claude").join("settings.json"),
            Agent::Antigravity => home
                .path()
                .join(".gemini")
                .join("config")
                .join("hooks.json"),
            Agent::Codex | Agent::Pi | Agent::OpenCode => continue,
        };
        let root = read_json(&file);
        let text = must(serde_json::to_string(&root));
        let needle = match agent {
            Agent::ClaudeCode => "hook stop --agent claude",
            Agent::Antigravity => "hook stop --agent agy",
            Agent::Codex | Agent::Pi | Agent::OpenCode => continue,
        };
        assert_eq!(
            text.matches(needle).count(),
            1,
            "重复安装不产生重复条目：{text}"
        );
    }
}

#[test]
fn uninstall_removes_only_own_entries_and_keeps_foreign_content() {
    let home = must(tempdir());
    let file = home.path().join(".claude").join("settings.json");
    run_home(Agent::ClaudeCode, false, home.path());

    let mut root = read_json(&file);
    root["model"] = json!("opus");
    let pre_groups = must_ref(
        root["hooks"]["PreToolUse"].as_array_mut(),
        "PreToolUse 组数组",
    );
    pre_groups.push(json!({
        "matcher": "Write",
        "hooks": [{"type": "command", "command": "other-tool lint"}]
    }));
    let stop_groups = must_ref(root["hooks"]["Stop"].as_array_mut(), "Stop 组数组");
    stop_groups.push(json!({
        "matcher": "Bash",
        "hooks": [{"type": "command", "command": "other-tool stop"}]
    }));
    let other = root["hooks"]["PreToolUse"][1].clone();
    let other_stop = root["hooks"]["Stop"][1].clone();
    must(fs::write(&file, must(serde_json::to_string_pretty(&root))));

    run_home(Agent::ClaudeCode, true, home.path());

    let after = read_json(&file);
    assert_eq!(after["model"], json!("opus"), "hooks 之外的键不动");
    let pre = must_ref(after["hooks"]["PreToolUse"].as_array(), "剩余组");
    assert_eq!(pre, &[other], "只摘本应用条目，他人条目保留");
    let stop = must_ref(after["hooks"]["Stop"].as_array(), "剩余组");
    assert_eq!(stop, &[other_stop]);
    for event in ["SubagentStart", "SubagentStop"] {
        assert!(
            after["hooks"].get(event).is_none(),
            "本应用独占事件应整组摘除：{event}"
        );
    }
    assert!(
        !must(serde_json::to_string(&after)).contains("forge hook"),
        "卸载后不应残留 forge 命令"
    );
}

#[test]
fn agy_uninstall_removes_own_key_and_keeps_others() {
    let home = must(tempdir());
    run_home(Agent::Antigravity, false, home.path());
    let file = home
        .path()
        .join(".gemini")
        .join("config")
        .join("hooks.json");

    let mut root = read_json(&file);
    root["other-app"] = json!({"Stop": [{"type": "command", "command": "other"}]});
    must(fs::write(&file, must(serde_json::to_string_pretty(&root))));

    run_home(Agent::Antigravity, true, home.path());

    let after = read_json(&file);
    assert!(after.get("forge-studio").is_none(), "本应用顶层键应摘除");
    assert_eq!(after["other-app"]["Stop"][0]["command"], json!("other"));
}

#[test]
fn uninstall_without_files_is_noop() {
    let home = must(tempdir());
    for agent in [Agent::ClaudeCode, Agent::Antigravity] {
        run_home(agent, true, home.path());
    }
    assert!(
        !home.path().join(".claude").join("settings.json").exists(),
        "文件不存在时卸载不落盘"
    );
}

#[test]
fn agy_project_scope_lands_in_agents_hooks_json() {
    let home = must(tempdir());
    let project = must(tempdir());
    let args = InstallArgs {
        agent: AgentArg::Antigravity,
        scope: Scope::Project,
        uninstall: false,
    };
    must(install::run(
        &args,
        home.path(),
        project.path(),
        &NoopRunner,
        Some("claude"),
    ));
    let file: PathBuf = project.path().join(".agents").join("hooks.json");
    let root = read_json(&file);
    assert!(root["forge-studio"]["Stop"].is_array());
}
