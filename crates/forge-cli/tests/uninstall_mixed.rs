//! 卸载混合第三方条目：预置输入夹具 → 卸载 → 与改动前 `forge uninstall` 产出的期望夹具整文件逐字节比对。
//! 输入夹具覆盖 hooks 配置全部已声明分组形状（带 matcher 组、不带 matcher 组、第三方专属事件、
//! 顶层第三方键；Antigravity 另有组数组与直接 handler 数组两种形状），来源见 fixture/uninstall/ORIGIN.md。
mod install {
    use std::path::Path;

    pub(crate) use forge_agents::install::{InstallError, InstallRequest};

    pub(crate) use forge_infra::ports::CommandRunner;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum AgentArg {
        Claude,
        Antigravity,
        Codex,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) enum Scope {
        #[default]
        User,
        #[expect(
            dead_code,
            reason = "测试装配 shim 保留完整枚举形状，本文件用例不构造该变体"
        )]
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
use std::path::Path;

use install::args::{AgentArg, Scope};
use install::{CommandRunner, InstallArgs};

const FIXTURE_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixture/uninstall");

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
fn uninstall_case(agent: AgentArg, rel: &[&str], input: &str, expected: &str, label: &str) {
    let home = must(tempdir());
    let hooks_file = rel
        .iter()
        .fold(home.path().to_path_buf(), |acc, seg| acc.join(seg));
    must(fs::create_dir_all(
        hooks_file.parent().expect("hooks 落点必有父目录"),
    ));
    let input_bytes = must(fs::read(Path::new(FIXTURE_ROOT).join(input)));
    must(fs::write(&hooks_file, input_bytes));
    let args = InstallArgs {
        agent,
        scope: Scope::User,
        uninstall: true,
    };
    let mut silent = |_: bool, _: &str| {};
    must(install::run_with_reporter(
        &args,
        home.path(),
        home.path(),
        &NoopRunner,
        Some("claude"),
        &mut silent,
    ));
    let actual = must(fs::read(&hooks_file));
    let expected_bytes = must(fs::read(Path::new(FIXTURE_ROOT).join(expected)));
    let actual_json = serde_json::from_slice::<serde_json::Value>(&actual).ok();
    let expected_json = serde_json::from_slice::<serde_json::Value>(&expected_bytes).ok();
    match (actual_json, expected_json) {
        (Some(actual_value), Some(expected_value)) => assert_eq!(
            actual_value, expected_value,
            "[{label}] 卸载产物与期望夹具 JSON 值不一致"
        ),
        _ => assert_eq!(
            actual, expected_bytes,
            "[{label}] 卸载产物与期望夹具逐字节不一致"
        ),
    }
}

#[test]
fn claude_uninstall_removes_empty_event_keys_and_keeps_third_party() {
    uninstall_case(
        AgentArg::Claude,
        &[".claude", "settings.json"],
        "claude-hooks.json",
        "claude-hooks-expected.json",
        "claude",
    );
}

#[test]
fn codex_uninstall_keeps_hooks_key_with_third_party() {
    uninstall_case(
        AgentArg::Codex,
        &[".codex", "hooks.json"],
        "codex-hooks.json",
        "codex-hooks-expected.json",
        "codex",
    );
}

#[test]
fn agy_uninstall_removes_top_level_key_only() {
    uninstall_case(
        AgentArg::Antigravity,
        &[".gemini", "config", "hooks.json"],
        "agy-hooks.json",
        "agy-hooks-expected.json",
        "agy",
    );
}

#[cfg(test)]
fn read_fixture(name: &str) -> serde_json::Value {
    let text = must(fs::read_to_string(Path::new(FIXTURE_ROOT).join(name)));
    must(serde_json::from_str(&text))
}

#[cfg(test)]
fn handler_command(group: &serde_json::Value) -> String {
    group["hooks"][0]["command"]
        .as_str()
        .or_else(|| group["command"].as_str())
        .expect("handler 应带 command")
        .to_owned()
}

#[test]
fn uninstall_covers_all_declared_group_shapes() {
    for (file, flag, top_third_party) in [
        ("claude-hooks.json", "claude", "otherKey"),
        ("codex-hooks.json", "codex", "thirdPartyRoot"),
    ] {
        let root = read_fixture(file);
        let hooks = &root["hooks"];
        let forge_pre_tool = format!("hook pre-tool-use --agent {flag}");
        let forge_worker_start = format!("hook worker-start --agent {flag}");

        let pre = hooks["PreToolUse"].as_array().expect("PreToolUse 组数组");
        assert_eq!(pre.len(), 2, "{file} PreToolUse 应含 forge 与第三方两组");
        assert_eq!(
            handler_command(&pre[0]),
            format!("\"C:\\tools\\forge.exe\" {forge_pre_tool}"),
            "{file} PreToolUse forge 组（带 matcher）"
        );
        assert_eq!(
            handler_command(&pre[1]),
            "third-party lint",
            "{file} PreToolUse 第三方组（带 matcher）"
        );

        let start = hooks["SubagentStart"]
            .as_array()
            .expect("SubagentStart 组数组");
        assert_eq!(
            start.len(),
            2,
            "{file} SubagentStart 应含 forge 与第三方两组"
        );
        assert_eq!(
            start[0].get("matcher"),
            None,
            "{file} SubagentStart 不应带 matcher"
        );
        assert!(
            handler_command(&start[0]).contains(&forge_worker_start),
            "{file} SubagentStart forge 组（不带 matcher）"
        );
        assert!(
            !handler_command(&start[1]).contains(&forge_worker_start),
            "{file} SubagentStart 第三方组（不带 matcher）"
        );

        let stop = hooks["SubagentStop"]
            .as_array()
            .expect("SubagentStop 组数组");
        assert_eq!(
            handler_command(&stop[0]),
            format!("\"C:\\tools\\forge.exe\" hook worker-stop --agent {flag}"),
            "{file} SubagentStop 仅 forge 组（卸载后事件键整键移除的承载）"
        );

        let notification = hooks["Notification"].as_array().expect("第三方专属事件");
        assert!(
            !handler_command(&notification[0]).contains(&format!("--agent {flag}")),
            "{file} Notification 应为第三方专属事件"
        );
        assert!(
            root.get(top_third_party).is_some_and(|v| !v.is_null()),
            "{file} 顶层第三方键应在场"
        );
    }

    let root = read_fixture("agy-hooks.json");
    let forge = &root["forge-studio"];
    let pre = forge["PreToolUse"]
        .as_array()
        .expect("agy PreToolUse 组数组");
    assert_eq!(pre.len(), 1, "agy PreToolUse 应为带 matcher 的组数组");
    assert_eq!(
        pre[0]["matcher"],
        serde_json::json!("call_mcp_tool|mcp_forge_.*|invoke_subagent")
    );
    assert!(
        handler_command(&pre[0]).contains("hook pre-tool-use --agent agy"),
        "agy PreToolUse forge 组（带 matcher）"
    );
    for (event, cli) in [("SessionStart", "worker-start"), ("Stop", "stop")] {
        let handlers = forge[event].as_array().expect("agy 直接 handler 数组");
        assert_eq!(handlers.len(), 1, "agy {event} 应为直接 handler 数组");
        assert_eq!(
            handlers[0].get("matcher"),
            None,
            "agy {event} 不应带 matcher"
        );
        assert!(
            handler_command(&handlers[0]).contains(&format!("hook {cli} --agent agy")),
            "agy {event} forge 条目（直接 handler 数组形状）"
        );
    }
    assert!(root["otherTool"].is_object(), "agy 第三方顶层键应在场");
}
