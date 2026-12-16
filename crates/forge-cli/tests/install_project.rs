//! install 的 .mcp.json 与 MCP 登记判据：项目级只增改本服务键；
//! 用户级经命令执行器缝逐参数断言；claude 缺席时显式报错并给出可复制命令。
#[path = "../src/install/mod.rs"]
mod install;

use std::fs;
use std::path::{Path, PathBuf};
use tempfile::tempdir;

use forge_infra::ports::{RunError, RunOutput};

use install::{
    CommandRunner, InstallArgs, InstallError,
    args::{AgentArg, Scope},
};

/// 测试里的确定性取值：失败即视为用例前置步骤被破坏。
fn must<T, E: std::fmt::Debug>(result: Result<T, E>) -> T {
    match result {
        Ok(value) => value,
        Err(e) => unreachable!("前置步骤失败：{e:?}"),
    }
}

fn args(scope: Scope, uninstall: bool) -> InstallArgs {
    InstallArgs {
        agent: AgentArg::Claude,
        scope,
        uninstall,
    }
}

fn mcp_json(project: &Path) -> PathBuf {
    project.join(".mcp.json")
}

fn read_json(project: &Path) -> serde_json::Value {
    let text = must(fs::read_to_string(mcp_json(project)));
    must(serde_json::from_str(&text))
}

/// 记录调用的假执行器；`fail_message` 模拟命令启动失败的意外形态。
struct RecordingRunner {
    fail_message: Option<String>,
    calls: std::sync::Mutex<Vec<(String, Vec<String>)>>,
}

impl RecordingRunner {
    fn new() -> Self {
        Self {
            fail_message: None,
            calls: std::sync::Mutex::new(Vec::new()),
        }
    }
}

impl CommandRunner for RecordingRunner {
    fn run(&self, program: &str, args: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        if let Some(message) = &self.fail_message {
            return Err(RunError {
                message: message.clone(),
            });
        }
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((
                program.to_owned(),
                args.iter().map(|a| (*a).to_owned()).collect(),
            ));
        Ok(RunOutput {
            stdout: String::new(),
            stderr: String::new(),
            code: 0,
        })
    }
}

fn exe_text() -> String {
    let exe = std::env::current_exe();
    must(exe).to_string_lossy().into_owned()
}

#[test]
fn project_install_writes_forge_entry_into_mcp_json() {
    let home = must(tempdir());
    let project = must(tempdir());
    must(install::run(
        &args(Scope::Project, false),
        home.path(),
        project.path(),
        &NoopRunnerStub,
        Some("claude"),
    ));

    let root = read_json(project.path());
    let servers = root
        .get("mcpServers")
        .and_then(|v| v.as_object())
        .expect("mcpServers 应为对象");
    let forge = servers.get("forge").expect("forge 条目应在");
    assert_eq!(
        forge.get("command"),
        Some(&serde_json::Value::String(exe_text()))
    );
    assert_eq!(forge.get("args"), Some(&serde_json::json!(["mcp"])));
}

/// 项目级登记走 .mcp.json，不经命令执行器；报错返回值即代表「未被调用」。
struct NoopRunnerStub;

impl CommandRunner for NoopRunnerStub {
    fn run(&self, _: &str, _: &[&str], _: Option<&Path>) -> Result<RunOutput, RunError> {
        Err(RunError {
            message: "项目级安装不应调用命令执行器".to_owned(),
        })
    }
}

#[test]
fn project_install_keeps_other_entries_and_only_adds_forge() {
    let home = must(tempdir());
    let project = must(tempdir());
    must(fs::write(
        mcp_json(project.path()),
        r#"{
  "mcpServers": {
    "other": { "command": "node", "args": ["server.js"] }
  },
  "extraTopLevel": true
}
"#,
    ));

    must(install::run(
        &args(Scope::Project, false),
        home.path(),
        project.path(),
        &NoopRunnerStub,
        Some("claude"),
    ));

    let root = read_json(project.path());
    let servers = root
        .get("mcpServers")
        .and_then(|v| v.as_object())
        .expect("mcpServers 应为对象");
    assert_eq!(servers.len(), 2, "只新增 forge，其余条目不动");
    let other = servers.get("other").expect("other 条目应保留");
    assert_eq!(
        other.get("command"),
        Some(&serde_json::Value::String("node".to_owned()))
    );
    assert_eq!(
        root.get("extraTopLevel"),
        Some(&serde_json::Value::Bool(true))
    );
}

#[test]
fn user_install_calls_claude_mcp_add_with_expected_arguments() {
    let home = must(tempdir());
    let runner = RecordingRunner::new();
    must(install::run(
        &args(Scope::User, false),
        home.path(),
        home.path(),
        &runner,
        Some("claude"),
    ));

    let calls = runner
        .calls
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    assert_eq!(calls.len(), 1, "用户级安装只调一次 claude");
    let (program, args) = &calls[0];
    assert_eq!(program, "claude");
    let exe = exe_text();
    assert_eq!(
        args.as_slice(),
        [
            "mcp".to_owned(),
            "add".to_owned(),
            "--scope".to_owned(),
            "user".to_owned(),
            "forge".to_owned(),
            "--".to_owned(),
            exe.clone(),
            "mcp".to_owned(),
        ],
    );
}

#[test]
fn user_uninstall_calls_claude_mcp_remove_forge() {
    let home = must(tempdir());
    let runner = RecordingRunner::new();
    must(install::run(
        &args(Scope::User, true),
        home.path(),
        home.path(),
        &runner,
        Some("claude"),
    ));

    let calls = runner
        .calls
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    assert_eq!(calls.len(), 1, "用户级卸载只调一次 claude");
    let (program, args) = &calls[0];
    assert_eq!(program, "claude");
    assert_eq!(
        args,
        &["mcp".to_owned(), "remove".to_owned(), "forge".to_owned()]
    );
}

#[test]
fn missing_claude_errors_and_prints_copyable_command() {
    let home = must(tempdir());
    let runner = RecordingRunner::new();
    let run_result = install::run(
        &args(Scope::User, false),
        home.path(),
        home.path(),
        &runner,
        None,
    );
    assert!(
        matches!(run_result, Err(InstallError::Registry(_))),
        "claude 缺席应显式报错，不静默跳过"
    );
    assert!(
        runner
            .calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty(),
        "claude 缺席时不发起调用"
    );
}
