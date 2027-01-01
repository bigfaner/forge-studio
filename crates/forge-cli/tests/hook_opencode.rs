#[expect(dead_code, reason = "集成测试仅按需使用 Agent 枚举")]
#[path = "../src/install/args.rs"]
mod install_args;

mod install {
    pub(crate) use super::install_args as args;
}

#[expect(
    dead_code,
    reason = "集成测试直接调用 execute/Kernel，不经 CLI main 入口"
)]
#[path = "../src/hook/mod.rs"]
mod hook;

#[expect(dead_code, reason = "集成测试经 Kernel 注入替身探针，不构造生产探针")]
#[path = "../src/expert_probe.rs"]
mod expert_probe;

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use clap::Parser;
use forge_dispatch::brief::{DispatchKind, placeholder_text};
use forge_dispatch::claim::{ClaimReceipt, TriageRequiredReceipt};
use forge_dispatch::hooks::DispatchPaths;
use forge_infra::ports::Clock;
use forge_mcp::render::{ExpertProbe, ProbeContext, render_claim_receipt};
use serde_json::{Value, json};
use tempfile::TempDir;

use hook::{EntryArg, HookArgs, Kernel, WORKER_CORE, execute};
use install::args::AgentArg;

struct FixedClock(DateTime<Utc>);

impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        self.0
    }
}

struct SetExpertProbe {
    installed: BTreeSet<String>,
}

impl SetExpertProbe {
    fn with(experts: &[&str]) -> Self {
        Self {
            installed: experts.iter().map(|s| (*s).to_owned()).collect(),
        }
    }
}

impl ExpertProbe for SetExpertProbe {
    fn is_installed(&self, expert: &str, _ctx: &ProbeContext<'_>) -> bool {
        self.installed.contains(expert)
    }
}

#[cfg(windows)]
fn no_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn no_window(_command: &mut Command) {}

struct McpClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

#[cfg(test)]
impl McpClient {
    fn spawn(forge_home: &Path) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_forge"));
        command
            .arg("mcp")
            .env("FORGE_HOME", forge_home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        no_window(&mut command);
        let mut child = command.spawn().expect("forge mcp 应可启动");
        let stdin = child.stdin.take().expect("mcp stdin");
        let stdout = BufReader::new(child.stdout.take().expect("mcp stdout"));
        let mut client = Self {
            child,
            stdin,
            stdout,
            next_id: 1,
        };
        client.initialize();
        client
    }

    fn initialize(&mut self) {
        let _ = self.rpc(
            "initialize",
            &json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "hook-opencode-test", "version": "0.1.0" },
            }),
        );
        self.notify("notifications/initialized", &json!({}));
    }

    fn notify(&mut self, method: &str, params: &Value) {
        let line = json!({ "jsonrpc": "2.0", "method": method, "params": params }).to_string();
        writeln!(self.stdin, "{line}").expect("write mcp notify");
        self.stdin.flush().expect("flush mcp notify");
    }

    fn rpc(&mut self, method: &str, params: &Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        let line =
            json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string();
        writeln!(self.stdin, "{line}").expect("write mcp rpc");
        self.stdin.flush().expect("flush mcp rpc");
        let mut resp = String::new();
        self.stdout.read_line(&mut resp).expect("read mcp rpc");
        let parsed: Value = serde_json::from_str(resp.trim()).expect("mcp rpc json");
        assert_eq!(parsed["id"], id, "rpc id 应匹配：{parsed}");
        assert!(parsed.get("error").is_none(), "rpc 不应返回错误：{parsed}");
        parsed["result"].clone()
    }

    fn call_tool(&mut self, name: &str, arguments: &Value) -> String {
        let result = self.rpc(
            "tools/call",
            &json!({ "name": name, "arguments": arguments }),
        );
        assert_ne!(result["isError"], true, "工具 {name} 调用失败：{result}");
        result["content"][0]["text"]
            .as_str()
            .expect("工具应返回文本内容")
            .to_owned()
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct OpenCodeHarness {
    _dir: TempDir,
    forge_home: PathBuf,
    project_root: PathBuf,
    kernel: Kernel,
}

#[cfg(test)]
impl OpenCodeHarness {
    fn new(experts: &[&str]) -> Self {
        let dir = tempfile::tempdir().expect("创建临时目录");
        let forge_home = dir.path().join("forge-home");
        let project_root = dir.path().join("project-a");
        std::fs::create_dir_all(&forge_home).expect("创建 forge_home");
        std::fs::create_dir_all(&project_root).expect("创建 project_root");
        let clock = Arc::new(FixedClock(Utc::now()));
        let conn = forge_compose::open_forge_db(&forge_home, clock.as_ref()).expect("开库");
        let expert_probe: Arc<dyn ExpertProbe> = Arc::new(SetExpertProbe::with(experts));
        let clock_trait: Arc<dyn Clock> = Arc::<FixedClock>::clone(&clock);
        let kernel = Kernel {
            conn,
            clock: clock_trait,
            forge_home: forge_home.clone(),
            expert_probe,
        };
        Self {
            _dir: dir,
            forge_home,
            project_root,
            kernel,
        }
    }

    fn project_str(&self) -> String {
        self.project_root.to_string_lossy().replace('\\', "/")
    }

    fn project_key(&self) -> String {
        let guard = self.kernel.conn.lock().expect("conn lock");
        guard
            .query_row(
                "SELECT project_key FROM dispatch_events LIMIT 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .expect("query project_key")
    }

    fn mcp(&self) -> McpClient {
        McpClient::spawn(&self.forge_home)
    }

    fn add_task(&self, mcp: &mut McpClient, slug: &str, local_id: &str, expert: &str, brief: &str) {
        mcp.call_tool(
            "add_tasks",
            &json!({
                "slug": slug,
                "project_path": self.project_str(),
                "tasks": [{
                    "local_id": local_id,
                    "title": format!("任务 {local_id}"),
                    "brief": brief,
                    "expert": expert,
                    "tiers": ["docs"],
                    "acceptance_criteria": [format!("AC {local_id}")],
                }],
            }),
        );
    }

    fn hook_exec(&self, entry: EntryArg, payload: &Value) -> Option<Value> {
        execute(
            &HookArgs {
                entry,
                agent: AgentArg::OpenCode,
            },
            &self.kernel,
            &payload.to_string(),
        )
        .expect("hook execute 不应返回 Err")
    }

    fn claim_via_mcp(&self, mcp: &mut McpClient, slug: &str, session_id: &str) {
        mcp.call_tool(
            "claim_task",
            &json!({
                "slug": slug,
                "session_id": format!("opencode:{session_id}"),
                "cwd": self.project_str(),
                "project_path": self.project_str(),
            }),
        );
    }

    fn submit_success_via_mcp(&self, mcp: &mut McpClient, slug: &str, local_id: &str, sid: &str) {
        mcp.call_tool(
            "submit_task",
            &json!({
                "slug": slug,
                "local_id": local_id,
                "result": "success",
                "summary": "完成",
                "ac_results": [{ "met": true, "evidence": "ok" }],
                "session_id": format!("opencode:{sid}"),
                "cwd": self.project_str(),
                "project_path": self.project_str(),
            }),
        );
    }

    fn transition_blocked_via_mcp(&self, mcp: &mut McpClient, slug: &str, local_id: &str) {
        mcp.call_tool(
            "transition_task",
            &json!({
                "slug": slug,
                "local_id": local_id,
                "to_status": "blocked",
                "reason": "阻塞原因",
                "project_path": self.project_str(),
            }),
        );
    }

    fn event_count(&self, event_type: &str) -> i64 {
        let guard = self.kernel.conn.lock().expect("conn lock");
        guard
            .query_row(
                "SELECT COUNT(*) FROM dispatch_events WHERE event_type = ?1",
                [event_type],
                |row| row.get::<_, i64>(0),
            )
            .expect("query event_type count")
    }

    fn latest_event_payload(&self, event_type: &str) -> Value {
        let guard = self.kernel.conn.lock().expect("conn lock");
        let raw: String = guard
            .query_row(
                "SELECT payload_json FROM dispatch_events WHERE event_type = ?1 ORDER BY rowid DESC LIMIT 1",
                [event_type],
                |row| row.get(0),
            )
            .expect("query latest payload_json");
        serde_json::from_str(&raw).expect("parse payload_json")
    }

    fn task_dir(&self, slug: &str, local_id: &str) -> PathBuf {
        DispatchPaths {
            project_key: self.project_key(),
            project_root: PathBuf::from(self.project_str()),
            forge_home: self.forge_home.clone(),
        }
        .task_dir(slug, local_id)
        .expect("resolve task_dir")
    }
}

#[cfg(test)]
fn run_cli_hook(forge_home: &Path, entry: &str, stdin: &str) -> (String, String, i32) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_forge"));
    command
        .args(["hook", entry, "--agent", "opencode"])
        .env("FORGE_HOME", forge_home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_window(&mut command);
    let mut child = command.spawn().expect("forge 子进程启动");
    {
        let mut pipe = child.stdin.take().expect("stdin");
        pipe.write_all(stdin.as_bytes()).expect("write stdin");
    }
    let output = child.wait_with_output().expect("wait child");
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
        output.status.code().unwrap_or(-1),
    )
}

#[cfg(test)]
fn render_triage_receipt(
    h: &OpenCodeHarness,
    task_id: &str,
    slug: &str,
    local_id: &str,
    session_id: &str,
) -> String {
    let receipt = ClaimReceipt::TriageRequired(TriageRequiredReceipt {
        task_id: task_id.to_owned(),
        slug: slug.to_owned(),
        local_id: local_id.to_owned(),
        blocked_reason: "待处置任务".to_owned(),
        attempts_used: 0,
        attempts_limit: 3,
        fix_chain_remaining: 5,
        direct_triage: false,
    });
    let ctx = ProbeContext {
        session_id,
        project_root: Some(&h.project_root),
    };
    render_claim_receipt(&receipt, h.kernel.expert_probe.as_ref(), &ctx)
}

#[test]
fn opencode_cli_args_parse_and_map_to_opencode_agent() {
    let parsed = HookArgs::try_parse_from(["hook", "pre-tool-use", "--agent", "opencode"])
        .expect("--agent opencode 应解析成功");
    assert_eq!(parsed.agent, AgentArg::OpenCode);
    assert_eq!(
        forge_agents::Agent::from(parsed.agent),
        forge_agents::Agent::OpenCode
    );
}

#[test]
fn opencode_pre_tool_use_merges_identity_and_passes_through_read() {
    let h = OpenCodeHarness::new(&["forge-worker"]);

    let pre_main = h
        .hook_exec(
            EntryArg::PreToolUse,
            &json!({
                "session_id": "main-1",
                "cwd": h.project_str(),
                "tool_name": "mcp__forge__claim_task",
                "tool_input": { "slug": "demo", "session_id": "forged", "cwd": "/forged" },
            }),
        )
        .expect("主会话 pre-tool-use 应产出改写");
    assert_eq!(
        pre_main["hookSpecificOutput"]["permissionDecision"],
        "allow"
    );
    assert_eq!(
        pre_main["hookSpecificOutput"]["updatedInput"]["session_id"],
        "opencode:main-1"
    );
    assert_eq!(
        pre_main["hookSpecificOutput"]["updatedInput"]["cwd"],
        h.project_str()
    );
    assert_eq!(
        pre_main["hookSpecificOutput"]["updatedInput"]["slug"],
        "demo"
    );

    let pre_sub = h
        .hook_exec(
            EntryArg::PreToolUse,
            &json!({
                "session_id": "main-1",
                "agent_id": "w-1",
                "agent_type": "forge-worker",
                "cwd": h.project_str(),
                "tool_name": "mcp__forge__submit_task",
                "tool_input": { "slug": "demo", "local_id": "1.1", "agent_id": "fake" },
            }),
        )
        .expect("子代理 pre-tool-use 应注入身份");
    assert_eq!(
        pre_sub["hookSpecificOutput"]["updatedInput"]["session_id"],
        "opencode:main-1"
    );
    assert_eq!(
        pre_sub["hookSpecificOutput"]["updatedInput"]["agent_id"],
        "w-1"
    );
    assert_eq!(
        pre_sub["hookSpecificOutput"]["updatedInput"]["agent_type"],
        "forge-worker"
    );

    let passthrough = h.hook_exec(
        EntryArg::PreToolUse,
        &json!({
            "session_id": "main-1",
            "cwd": h.project_str(),
            "tool_name": "read",
            "tool_input": { "path": "Cargo.toml" },
        }),
    );
    assert_eq!(passthrough, None, "非 forge / 非派发工具应原样放行");
}

#[test]
fn opencode_pre_tool_use_rewrites_subagent_brief_and_denies_wrong_expert() {
    let h = OpenCodeHarness::new(&["rust-pro", "triage-analyst"]);
    let mut mcp = h.mcp();
    h.add_task(&mut mcp, "demo", "1.1", "rust-pro", "实现任务 1.1");
    h.add_task(&mut mcp, "demo", "1.2", "rust-pro", "待处置任务");

    h.claim_via_mcp(&mut mcp, "demo", "main-1");

    let task_placeholder = placeholder_text(DispatchKind::Task, "demo", "1.1");
    let dispatch_task = h
        .hook_exec(
            EntryArg::PreToolUse,
            &json!({
                "session_id": "main-1",
                "cwd": h.project_str(),
                "tool_name": "subagent",
                "tool_input": {
                    "subagent_type": "rust-pro",
                    "prompt": task_placeholder,
                },
            }),
        )
        .expect("subagent 任务占位符应覆写简报");
    assert_eq!(
        dispatch_task["hookSpecificOutput"]["permissionDecision"],
        "allow"
    );
    let rewritten_task_prompt = dispatch_task["hookSpecificOutput"]["updatedInput"]["prompt"]
        .as_str()
        .expect("updatedInput.prompt 应为字符串");
    assert!(
        rewritten_task_prompt.contains("实现任务 1.1"),
        "覆写后的 prompt 应包含任务简报：{rewritten_task_prompt}"
    );
    assert_ne!(rewritten_task_prompt, task_placeholder);

    let wrong_expert = h
        .hook_exec(
            EntryArg::PreToolUse,
            &json!({
                "session_id": "main-1",
                "cwd": h.project_str(),
                "tool_name": "subagent",
                "tool_input": {
                    "subagent_type": "other-expert",
                    "prompt": task_placeholder,
                },
            }),
        )
        .expect("subagent_type 不匹配应拒绝");
    assert_eq!(
        wrong_expert["hookSpecificOutput"]["permissionDecision"],
        "deny"
    );

    h.submit_success_via_mcp(&mut mcp, "demo", "1.1", "main-1");
    h.transition_blocked_via_mcp(&mut mcp, "demo", "1.2");
    h.claim_via_mcp(&mut mcp, "demo", "main-1");

    let triage_placeholder = placeholder_text(DispatchKind::Triage, "demo", "1.2");
    let dispatch_triage = h
        .hook_exec(
            EntryArg::PreToolUse,
            &json!({
                "session_id": "main-1",
                "cwd": h.project_str(),
                "tool_name": "subagent",
                "tool_input": {
                    "subagent_type": "triage-analyst",
                    "prompt": triage_placeholder,
                },
            }),
        )
        .expect("subagent triage 占位符应覆写简报");
    assert_eq!(
        dispatch_triage["hookSpecificOutput"]["permissionDecision"],
        "allow"
    );
    let rewritten_triage_prompt = dispatch_triage["hookSpecificOutput"]["updatedInput"]["prompt"]
        .as_str()
        .expect("updatedInput.prompt 应为字符串");
    assert!(
        rewritten_triage_prompt.contains("demo") && rewritten_triage_prompt.contains("1.2"),
        "覆写后的 triage prompt 应包含目标任务信息：{rewritten_triage_prompt}"
    );
    assert_ne!(rewritten_triage_prompt, triage_placeholder);
}

#[test]
fn opencode_worker_stop_first_block_then_exited_without_submit() {
    let h = OpenCodeHarness::new(&["rust-pro"]);
    let mut mcp = h.mcp();
    h.add_task(&mut mcp, "demo", "1.1", "rust-pro", "实现任务 1.1");
    h.claim_via_mcp(&mut mcp, "demo", "main-exit");

    let _ = h
        .hook_exec(
            EntryArg::WorkerStart,
            &json!({
                "session_id": "main-exit",
                "agent_id": "call-exit-1",
                "agent_type": "rust-pro",
                "cwd": h.project_str(),
            }),
        )
        .expect("worker-start 应注入上下文");
    assert_eq!(h.event_count("attempt.worker_started"), 1);

    let first_stop = h
        .hook_exec(
            EntryArg::WorkerStop,
            &json!({ "session_id": "main-exit", "agent_id": "call-exit-1", "cwd": h.project_str() }),
        )
        .expect("未结算首次 worker-stop 应拦停");
    assert_eq!(first_stop["decision"], "block");
    let reason = first_stop["reason"].as_str().expect("reason");
    assert!(reason.contains("demo/1.1"));
    assert!(reason.contains("submit_task"));
    assert_eq!(h.event_count("attempt.submit_reminded"), 1);
    assert_eq!(h.event_count("attempt.worker_stopped"), 0);

    let second_stop = h.hook_exec(
        EntryArg::WorkerStop,
        &json!({ "session_id": "main-exit", "agent_id": "call-exit-1", "cwd": h.project_str() }),
    );
    assert_eq!(second_stop, None, "二次 worker-stop 应放行并记录异常退出");
    assert_eq!(h.event_count("attempt.worker_stopped"), 1);
    let stopped_payload = h.latest_event_payload("attempt.worker_stopped");
    assert_eq!(stopped_payload["exited_without_submit"], true);
}

#[test]
fn opencode_worker_lifecycle_settled_and_stop_stepping_closed_loop() {
    let h = OpenCodeHarness::new(&["rust-pro"]);
    let mut mcp = h.mcp();
    h.add_task(&mut mcp, "demo", "1.1", "rust-pro", "实现任务 1.1");
    h.add_task(&mut mcp, "demo", "1.2", "rust-pro", "实现任务 1.2");
    h.claim_via_mcp(&mut mcp, "demo", "main-1");

    let start_out = h
        .hook_exec(
            EntryArg::WorkerStart,
            &json!({
                "session_id": "main-1",
                "agent_id": "w-1",
                "agent_type": "rust-pro",
                "cwd": h.project_str(),
            }),
        )
        .expect("worker-start 应注入上下文");
    assert_eq!(
        start_out["hookSpecificOutput"]["hookEventName"],
        "SubagentStart"
    );
    let ctx = start_out["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .expect("additionalContext 应为字符串");
    assert!(ctx.contains(WORKER_CORE));
    assert!(!h.task_dir("demo", "1.1").join("dispatch-brief.md").exists());
    assert_eq!(h.event_count("attempt.worker_started"), 1);

    let _ = h.hook_exec(
        EntryArg::WorkerStart,
        &json!({
            "session_id": "main-1",
            "agent_id": "w-1",
            "agent_type": "rust-pro",
            "cwd": h.project_str(),
        }),
    );
    assert_eq!(h.event_count("attempt.worker_started"), 1);

    let stop_in_flight = h.hook_exec(
        EntryArg::Stop,
        &json!({ "session_id": "main-1", "cwd": h.project_str() }),
    );
    assert_eq!(stop_in_flight, None, "worker 在途时 stop 必须放行防风暴");

    h.submit_success_via_mcp(&mut mcp, "demo", "1.1", "main-1");
    let worker_stop_settled = h.hook_exec(
        EntryArg::WorkerStop,
        &json!({ "session_id": "main-1", "agent_id": "w-1", "cwd": h.project_str() }),
    );
    assert_eq!(worker_stop_settled, None, "已结算 worker-stop 应放行");

    let stop_claimed = h
        .hook_exec(
            EntryArg::Stop,
            &json!({ "session_id": "main-1", "cwd": h.project_str() }),
        )
        .expect("任务 1.1 结算后 stop 应自动步进并拦停");
    assert_eq!(stop_claimed["decision"], "block");
    let stop_reason = stop_claimed["reason"].as_str().expect("stop reason");
    assert!(stop_reason.contains("demo/1.2"));
    assert!(stop_reason.contains("rust-pro"));
}

#[test]
fn opencode_stop_blocks_on_triage_required_and_no_claimable_tasks_then_allows() {
    let h = OpenCodeHarness::new(&["rust-pro"]);
    let mut mcp = h.mcp();
    h.add_task(&mut mcp, "demo", "1.1", "rust-pro", "前置任务");
    h.add_task(&mut mcp, "demo", "1.2", "rust-pro", "待处置任务");
    h.claim_via_mcp(&mut mcp, "demo", "main-stop");
    h.submit_success_via_mcp(&mut mcp, "demo", "1.1", "main-stop");
    h.transition_blocked_via_mcp(&mut mcp, "demo", "1.2");

    let stop_triage = h
        .hook_exec(
            EntryArg::Stop,
            &json!({ "session_id": "main-stop", "cwd": h.project_str() }),
        )
        .expect("blocked 任务存在时 stop 应拦停并给出 triage_required 回执");
    assert_eq!(stop_triage["decision"], "block");
    let reason_str = stop_triage["reason"].as_str().expect("reason str");
    let task_id = reason_str
        .lines()
        .find_map(|line| line.strip_prefix("- 任务 ID："))
        .expect("回执应包含任务 ID");
    assert_eq!(task_id.len(), 36, "task_id 应为 UUID：{task_id}");
    let expected_triage = render_triage_receipt(&h, task_id, "demo", "1.2", "opencode:main-stop");
    assert_eq!(reason_str, expected_triage);

    mcp.call_tool(
        "submit_triage",
        &json!({
            "slug": "demo",
            "local_id": "1.2",
            "session_id": "opencode:main-stop",
            "cwd": h.project_str(),
            "project_path": h.project_str(),
            "report": "处置报告",
            "decision": {
                "action": "add-fix",
                "title": "修复 1.2",
                "brief": "修复简报",
                "acceptance_criteria": ["修复完成"],
            },
        }),
    );

    h.claim_via_mcp(&mut mcp, "demo", "main-stop");
    h.submit_success_via_mcp(&mut mcp, "demo", "fix-1", "main-stop");

    let stop_done = h
        .hook_exec(
            EntryArg::Stop,
            &json!({ "session_id": "main-stop", "cwd": h.project_str() }),
        )
        .expect("无待领任务时 stop 应拦停一次给出 no_claimable_tasks 收尾回执");
    assert_eq!(stop_done["decision"], "block");
    let done_reason = stop_done["reason"].as_str().expect("done reason");
    assert!(done_reason.contains("demo"));

    let stop_after_unbind = h.hook_exec(
        EntryArg::Stop,
        &json!({ "session_id": "main-stop", "cwd": h.project_str() }),
    );
    assert_eq!(stop_after_unbind, None, "收尾解绑后再次 stop 必须直接放行");

    let stop_unbound = h.hook_exec(
        EntryArg::Stop,
        &json!({ "session_id": "never-bound", "cwd": h.project_str() }),
    );
    assert_eq!(stop_unbound, None, "未绑定会话触发 stop 必须直接放行");
}

#[test]
fn opencode_cli_subprocesses_fail_open_with_exit_zero_on_invalid_stdin() {
    let dir = tempfile::tempdir().expect("tempdir");
    let forge_home = dir.path().join("forge-home");
    std::fs::create_dir_all(&forge_home).expect("create forge_home");

    for (entry, missing_field_json) in [
        ("pre-tool-use", r#"{"session_id":"s1"}"#),
        ("worker-start", r#"{"session_id":"s1"}"#),
        ("worker-stop", r#"{"session_id":"s1"}"#),
        ("stop", "{}"),
    ] {
        for (case, bad_stdin) in [
            ("invalid_json", "{broken"),
            ("empty_stdin", ""),
            ("missing_required_field", missing_field_json),
        ] {
            let (stdout, stderr, code) = run_cli_hook(&forge_home, entry, bad_stdin);
            assert_eq!(code, 0, "{entry}/{case} 退出码应恒为 0");
            assert_eq!(stdout, "", "{entry}/{case} 失败时 stdout 必须为空");
            assert!(
                stderr.contains("forge hook:"),
                "{entry}/{case} 失败时 stderr 应含诊断：{stderr}"
            );
            if case == "missing_required_field" {
                assert!(
                    stderr.contains("缺少必填字段"),
                    "{entry}/{case} 失败时 stderr 应指出缺必填字段：{stderr}"
                );
            }
        }
    }
}
