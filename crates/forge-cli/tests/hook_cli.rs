//! `forge hook <入口> --agent <claude|agy>` 真子进程冒烟（test-strategy §4）：每宿主每入口
//! 正例 + 失败输入，断言标准输出形状、退出码与零绑定行。库经 `FORGE_HOME` 指向临时目录。

#![cfg(test)]

use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

struct HookHome(tempfile::TempDir);

impl HookHome {
    fn forge_root(&self) -> std::path::PathBuf {
        self.0.path().join("forge-home")
    }

    fn db_file(&self) -> std::path::PathBuf {
        self.forge_root().join("db").join("forge").join("forge.db")
    }

    fn project(&self) -> std::path::PathBuf {
        self.0.path().join("project")
    }
}

fn make_home() -> HookHome {
    let guard = tempfile::tempdir().expect("临时目录创建失败");
    let home = HookHome(guard);
    std::fs::create_dir_all(home.db_file().parent().expect("db 目录")).expect("预建 db 目录");
    std::fs::File::create(home.db_file()).expect("预建空库文件");
    std::fs::create_dir_all(home.project()).expect("预建项目目录");
    home
}

#[cfg(windows)]
fn no_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn no_window(_command: &mut Command) {}

fn run_hook(home: &HookHome, entry: &str, agent: &str, stdin: &str) -> (String, String, i32) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_forge"));
    command
        .args(["hook", entry, "--agent", agent])
        .env("FORGE_HOME", home.forge_root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_window(&mut command);
    let mut child = command.spawn().expect("forge 子进程应可启动");
    {
        let mut pipe = child.stdin.take().expect("stdin 应可写");
        pipe.write_all(stdin.as_bytes()).expect("stdin 写入失败");
    }
    let output = child.wait_with_output().expect("子进程应退出");
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
        output.status.code().unwrap_or(-1),
    )
}

fn dispatch_events_count(home: &HookHome) -> i64 {
    let shared =
        forge_db::open_shared(&home.db_file(), &[], "2026-01-15").expect("冒烟断言开库失败");
    let guard = shared.lock().expect("锁应可用");
    guard
        .query_row("SELECT COUNT(*) FROM dispatch_events", [], |row| {
            row.get::<_, i64>(0)
        })
        .expect("dispatch_events 计数失败")
}

fn parse_stdout(stdout: &str) -> Value {
    serde_json::from_str(stdout.trim())
        .unwrap_or_else(|error| panic!("标准输出应为合法 JSON：{error}（{stdout:?}）"))
}

#[test]
fn claude_pre_tool_use_merges_session_params_into_studio_tool_input_with_zero_binding() {
    let home = make_home();
    let cwd = home.project().to_string_lossy().replace('\\', "/");
    let stdin = json!({
        "session_id": "sess-1",
        "cwd": cwd,
        "tool_name": "mcp__forge__claim_task",
        "tool_input": { "slug": "demo", "session_id": "self-filled", "cwd": "self-filled" },
    })
    .to_string();
    let (stdout, stderr, code) = run_hook(&home, "pre-tool-use", "claude", &stdin);
    assert_eq!(code, 0, "退出码应恒为 0（stderr：{stderr}）");
    let value = parse_stdout(&stdout);
    let envelope = &value["hookSpecificOutput"];
    assert_eq!(envelope["hookEventName"], "PreToolUse");
    assert_eq!(envelope["permissionDecision"], "allow");
    assert_eq!(envelope["updatedInput"]["session_id"], "claude-code:sess-1");
    assert_eq!(envelope["updatedInput"]["cwd"], cwd);
    assert_eq!(envelope["updatedInput"]["slug"], "demo", "未改字段应保留");
    assert_eq!(dispatch_events_count(&home), 0, "并入支路零绑定行");
}

#[test]
fn claude_pre_tool_use_subagent_call_carries_agent_identity_and_type() {
    let home = make_home();
    let stdin = json!({
        "session_id": "sess-1",
        "cwd": home.project(),
        "agent_id": "agent-9",
        "agent_type": "forge-worker",
        "tool_name": "mcp__forge__submit_task",
        "tool_input": { "slug": "demo", "local_id": "1.1" },
    })
    .to_string();
    let (stdout, stderr, code) = run_hook(&home, "pre-tool-use", "claude", &stdin);
    assert_eq!(code, 0, "退出码应恒为 0（stderr：{stderr}）");
    let value = parse_stdout(&stdout);
    let updated = &value["hookSpecificOutput"]["updatedInput"];
    assert_eq!(updated["agent_id"], "agent-9");
    assert_eq!(updated["agent_type"], "forge-worker");
    assert_eq!(updated["local_id"], "1.1", "未改字段应保留");
}

#[test]
fn prefixed_dispatch_without_run_is_denied_with_reason_and_zero_writes() {
    let home = make_home();
    let stdin = json!({
        "session_id": "sess-1",
        "cwd": home.project(),
        "tool_name": "Agent",
        "tool_input": { "prompt": "forge-dispatch: kind=task; slug=demo; local_id=1.1", "subagent_type": "feature-builder" },
    })
    .to_string();
    let (stdout, stderr, code) = run_hook(&home, "pre-tool-use", "claude", &stdin);
    assert_eq!(code, 0, "拒绝路径退出码应恒为 0（stderr：{stderr}）");
    let value = parse_stdout(&stdout);
    let envelope = &value["hookSpecificOutput"];
    assert_eq!(
        envelope["permissionDecision"], "deny",
        "无运行容器应拒绝：{value}"
    );
    assert!(
        envelope["permissionDecisionReason"]
            .as_str()
            .is_some_and(|reason| !reason.trim().is_empty()),
        "拒绝须把原因给模型：{value}"
    );
    assert!(
        stderr.contains("deny:"),
        "拒绝原因应落 stderr 诊断：{stderr}"
    );
    assert_eq!(dispatch_events_count(&home), 0, "拒绝路径零落事件");
}

#[test]
fn agy_pre_tool_use_regroups_call_mcp_tool_into_overwrite() {
    let home = make_home();
    let cwd = home.project().to_string_lossy().into_owned();
    let stdin = json!({
        "conversationId": "conv-1",
        "rootConversationId": "conv-1",
        "cwd": cwd,
        "toolCall": {
            "name": "call_mcp_tool",
            "args": { "ServerName": "forge", "ToolName": "task_stats", "Arguments": { "slug": "demo" } },
        },
    })
    .to_string();
    let (stdout, stderr, code) = run_hook(&home, "pre-tool-use", "agy", &stdin);
    assert_eq!(code, 0, "退出码应恒为 0（stderr：{stderr}）");
    let value = parse_stdout(&stdout);
    assert_eq!(value["decision"], "allow");
    let overwrite = &value["overwrite"];
    assert_eq!(overwrite["session_id"], "agy:conv-1");
    assert_eq!(overwrite["cwd"], cwd);
}

#[test]
fn agy_invoke_subagent_passes_through_with_explicit_allow() {
    let home = make_home();
    let stdin = json!({
        "conversationId": "conv-1",
        "rootConversationId": "conv-1",
        "cwd": home.project(),
        "toolCall": { "name": "invoke_subagent", "args": { "Prompt": "p", "Role": "worker", "TypeName": "forge-worker" } },
    })
    .to_string();
    let (stdout, stderr, code) = run_hook(&home, "pre-tool-use", "agy", &stdin);
    assert_eq!(code, 0, "退出码应恒为 0（stderr：{stderr}）");
    assert_eq!(parse_stdout(&stdout), json!({ "decision": "allow" }));
}

#[test]
fn worker_lifecycle_entries_pass_with_empty_claude_output() {
    let home = make_home();
    let start = json!({
        "session_id": "sess-1",
        "agent_id": "agent-9",
        "agent_type": "forge-worker",
    })
    .to_string();
    let (stdout, stderr, code) = run_hook(&home, "worker-start", "claude", &start);
    assert_eq!(code, 0, "退出码应恒为 0（stderr：{stderr}）");
    assert!(
        stdout.trim().is_empty(),
        "Claude 放行输出应为空：{stdout:?}"
    );
    let stop = json!({
        "session_id": "sess-1",
        "agent_id": "agent-9",
        "agent_type": "forge-worker",
        "stop_hook_active": false,
    })
    .to_string();
    let (stdout, stderr, code) = run_hook(&home, "worker-stop", "claude", &stop);
    assert_eq!(code, 0, "退出码应恒为 0（stderr：{stderr}）");
    assert!(
        stdout.trim().is_empty(),
        "Claude 放行输出应为空：{stdout:?}"
    );
}

#[test]
fn agy_worker_start_passes_with_empty_output_and_stop_with_mandatory_decision() {
    let home = make_home();
    let start = json!({
        "conversationId": "conv-child",
        "rootConversationId": "conv-root",
        "cwd": home.project(),
    })
    .to_string();
    let (stdout, stderr, code) = run_hook(&home, "worker-start", "agy", &start);
    assert_eq!(code, 0, "退出码应恒为 0（stderr：{stderr}）");
    assert!(
        stdout.trim().is_empty(),
        "Agy WorkerStart 放行输出应为空：{stdout:?}"
    );
    let stop = json!({
        "conversationId": "conv-1",
        "rootConversationId": "conv-1",
        "cwd": home.project(),
        "continuationActive": false,
    })
    .to_string();
    let (stdout, stderr, code) = run_hook(&home, "stop", "agy", &stop);
    assert_eq!(code, 0, "退出码应恒为 0（stderr：{stderr}）");
    assert_eq!(parse_stdout(&stdout), json!({ "decision": "stop" }));
}

#[test]
fn unbound_claude_stop_passes_with_empty_output_and_stderr_marks() {
    let home = make_home();
    let stdin = json!({
        "session_id": "sess-1",
        "cwd": home.project(),
        "stop_hook_active": true,
    })
    .to_string();
    let (stdout, stderr, code) = run_hook(&home, "stop", "claude", &stdin);
    assert_eq!(code, 0, "退出码应恒为 0（stderr：{stderr}）");
    assert!(
        stdout.trim().is_empty(),
        "未绑定会话放行输出应为空：{stdout:?}"
    );
    assert!(
        stderr.contains("stop_hook_active=true"),
        "续接标记应落 stderr 诊断：{stderr}"
    );
}

#[test]
fn invalid_json_fails_open_with_exit_zero_and_stderr_diagnosis() {
    let home = make_home();
    let (stdout, stderr, code) = run_hook(&home, "stop", "claude", "not-json");
    assert_eq!(code, 0, "失败路径退出码应恒为 0");
    assert!(
        stdout.trim().is_empty(),
        "失败路径不应留半截 JSON：{stdout:?}"
    );
    assert!(
        stderr.contains("forge hook"),
        "stderr 应含结构化诊断：{stderr}"
    );
}

fn unreadable_database_home() -> HookHome {
    let home = make_home();
    std::fs::remove_file(home.db_file()).expect("移除库文件失败");
    std::fs::create_dir(home.db_file()).expect("以同名目录占位库文件失败");
    home
}

#[test]
fn unreadable_database_fails_open_with_exit_zero_and_stderr_diagnosis() {
    let home = unreadable_database_home();
    let stdin = json!({
        "session_id": "sess-1",
        "cwd": home.project(),
        "tool_name": "mcp__forge__task_stats",
        "tool_input": {},
    })
    .to_string();
    let (stdout, stderr, code) = run_hook(&home, "pre-tool-use", "claude", &stdin);
    assert_eq!(code, 0, "库不可开时退出码应恒为 0");
    assert!(stdout.trim().is_empty(), "库不可开时不应有输出：{stdout:?}");
    assert!(
        stderr.contains("开库失败") || stderr.contains("forge 根目录定位失败"),
        "stderr 应含结构化诊断：{stderr}"
    );
}

#[test]
fn stop_with_empty_chain_head_allows_and_writes_diagnostic_to_stderr() {
    let home = make_home();
    let clock = forge_infra::ports::SystemClock;
    let shared = forge_compose::open_forge_db(&home.forge_root(), &clock).expect("开库失败");
    let project_key = "test-project-empty-head";
    let old_slug = "done-slug";
    let empty_head = "empty-head-slug";
    let session_id = "claude-code:sess-empty-head";
    {
        let guard = shared.lock().expect("锁应可用");
        guard.execute_batch("BEGIN IMMEDIATE").expect("开事务");
        forge_dispatch::runs::RunLog::new(&guard, &clock)
            .bind_in_open_transaction(project_key, old_slug, session_id)
            .expect("绑定旧容器");
        guard.execute_batch("COMMIT").expect("提交");

        let schedule = forge_dispatch::schedule::ScheduleLog::new(&guard, &clock);
        schedule
            .create_chain(project_key, &[old_slug.to_owned(), empty_head.to_owned()])
            .expect("建链");
        schedule
            .mark_node_done(project_key, old_slug)
            .expect("旧容器 node_done");
    }

    let stdin = json!({
        "session_id": "sess-empty-head",
        "cwd": home.project(),
        "stop_hook_active": false,
    })
    .to_string();
    let (stdout, stderr, code) = run_hook(&home, "stop", "claude", &stdin);
    assert_eq!(code, 0, "退出码应恒为 0（stderr：{stderr}）");
    assert!(stdout.trim().is_empty(), "空链头放行输出应为空：{stdout:?}");
    assert!(
        stderr.contains(&format!("链头 {empty_head} 未拆解")),
        "stderr 应包含空链头诊断：{stderr}"
    );
}
