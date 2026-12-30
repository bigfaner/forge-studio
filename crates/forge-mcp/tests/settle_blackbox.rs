#![cfg(test)]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const RPC_TIMEOUT: Duration = Duration::from_secs(30);
const BOOT_TIMEOUT: Duration = Duration::from_secs(20);
const SESSION_ID: &str = "claude-code:settle-blackbox";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root")
}

fn forge_bin_name() -> &'static str {
    if cfg!(windows) { "forge.exe" } else { "forge" }
}

fn forge_exe() -> PathBuf {
    let bin = forge_bin_name();
    if let Ok(exe) = std::env::current_exe()
        && let Some(profile_dir) = exe.parent().and_then(Path::parent)
    {
        let candidate = profile_dir.join(bin);
        if candidate.is_file() {
            return candidate;
        }
    }
    let root = workspace_root();
    for profile in ["debug", "release"] {
        let candidate = root.join("target").join(profile).join(bin);
        if candidate.is_file() {
            return candidate;
        }
    }
    panic!("forge binary not found; run `cargo build -p forge-cli` first");
}

fn git(project_dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(project_dir)
        .output()
        .expect("git failed to start");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

struct StdioMcpHost {
    _guard: tempfile::TempDir,
    project_dir: PathBuf,
    child: Child,
    stdout: Receiver<String>,
    stderr_lines: Arc<Mutex<Vec<String>>>,
    next_id: u64,
}

impl StdioMcpHost {
    fn start() -> Self {
        let exe = forge_exe();
        let guard = tempfile::tempdir().expect("tempdir");
        #[cfg(unix)]
        let base = fs::canonicalize(guard.path()).expect("canonicalize tempdir");
        #[cfg(not(unix))]
        let base = guard.path().to_path_buf();

        let forge_home = base.join("forge-home");
        let project_dir = base.join("proj");
        let db_file = forge_home.join("db").join("forge").join("forge.db");
        fs::create_dir_all(db_file.parent().expect("db parent")).expect("create db dir");
        fs::create_dir_all(&project_dir).expect("create project dir");
        fs::File::create(&db_file).expect("create empty db file");

        git(&project_dir, &["init"]);
        git(&project_dir, &["config", "user.name", "settle-blackbox"]);
        git(
            &project_dir,
            &["config", "user.email", "settle-blackbox@example.invalid"],
        );
        fs::write(project_dir.join("README.md"), "settle blackbox sandbox\n")
            .expect("write README");
        git(&project_dir, &["add", "README.md"]);
        git(&project_dir, &["commit", "-m", "initial commit"]);

        let mut cmd = Command::new(&exe);
        cmd.arg("mcp")
            .current_dir(&project_dir)
            .env("FORGE_HOME", &forge_home)
            .env_remove("DSH_HOME")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().expect("spawn forge mcp");

        let stderr_lines = Arc::new(Mutex::new(Vec::new()));
        let stderr_sink = Arc::clone(&stderr_lines);
        let stderr = child.stderr.take().expect("stderr pipe");
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                stderr_sink.lock().expect("stderr lock").push(line);
            }
        });

        let (tx, rx) = mpsc::channel();
        let stdout = child.stdout.take().expect("stdout pipe");
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });

        let mut host = Self {
            _guard: guard,
            project_dir,
            child,
            stdout: rx,
            stderr_lines,
            next_id: 1,
        };
        host.assert_isolated();
        host.initialize();
        host
    }

    fn assert_isolated(&mut self) {
        let deadline = Instant::now() + BOOT_TIMEOUT;
        let mut found = None;
        while Instant::now() < deadline {
            found = self
                .stderr_lines
                .lock()
                .expect("stderr lock")
                .iter()
                .find(|line| line.contains("FORGE_HOME 生效="))
                .cloned();
            if found.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let line = found.unwrap_or_else(|| {
            panic!(
                "missing FORGE_HOME boot line; stderr={:?}",
                self.stderr_lines.lock().expect("stderr lock")
            )
        });
        assert!(
            line.contains("来源=FORGE_HOME"),
            "FORGE_HOME isolation failed: {line}"
        );
    }

    fn send(&mut self, value: &Value) {
        let line = value.to_string();
        let stdin = self.child.stdin.as_mut().expect("stdin pipe");
        writeln!(stdin, "{line}").expect("write stdin");
        stdin.flush().expect("flush stdin");
    }

    fn rpc(&mut self, method: &str, params: &Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let line = self
            .stdout
            .recv_timeout(RPC_TIMEOUT)
            .unwrap_or_else(|_| panic!("{method} timed out after {RPC_TIMEOUT:?}"));
        let msg: Value =
            serde_json::from_str(&line).unwrap_or_else(|_| panic!("{method} non-JSON: {line}"));
        assert_eq!(msg["id"], id, "{method} id mismatch: {line}");
        msg
    }

    fn initialize(&mut self) {
        self.rpc(
            "initialize",
            &json!({
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "settle-blackbox-test", "version": "0.1.0" }
            }),
        );
        self.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    }

    fn list_tools(&mut self) -> Vec<Value> {
        let msg = self.rpc("tools/list", &json!({}));
        msg["result"]["tools"]
            .as_array()
            .unwrap_or_else(|| panic!("tools/list missing array: {msg}"))
            .clone()
    }

    fn call_raw(&mut self, tool: &str, mut arguments: Value) -> Value {
        if let Some(obj) = arguments.as_object_mut() {
            obj.entry("session_id").or_insert_with(|| json!(SESSION_ID));
            obj.entry("cwd")
                .or_insert_with(|| json!(self.project_dir.to_string_lossy()));
        }
        let params = json!({
            "name": tool,
            "arguments": arguments,
        });
        self.rpc("tools/call", &params)
    }

    fn call_ok(&mut self, tool: &str, arguments: Value) -> String {
        let msg = self.call_raw(tool, arguments);
        if let Some(err) = msg.get("error") {
            panic!("{tool} returned RPC error: {err}");
        }
        let result = &msg["result"];
        assert_ne!(
            result.get("isError").and_then(Value::as_bool),
            Some(true),
            "{tool} returned tool error: {result}"
        );
        result["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("{tool} missing text content: {result}"))
            .to_owned()
    }

    fn call_err(&mut self, tool: &str, arguments: Value) -> Value {
        let msg = self.call_raw(tool, arguments);
        if let Some(err) = msg.get("error") {
            return err.clone();
        }
        let result = &msg["result"];
        assert_eq!(
            result.get("isError").and_then(Value::as_bool),
            Some(true),
            "{tool} expected tool error, got success: {result}"
        );
        result.clone()
    }

    fn shutdown(&mut self) {
        drop(self.child.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for StdioMcpHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn assert_tools_list_contract(host: &mut StdioMcpHost) {
    let tools = host.list_tools();
    let submit_task_tool = tools
        .iter()
        .find(|t| t["name"] == "submit_task")
        .expect("tools/list missing submit_task");
    let kind_enum = submit_task_tool["inputSchema"]["properties"]["blocked"]["properties"]["kind"]
        ["enum"]
        .as_array()
        .expect("submit_task blocked.kind enum");
    for expected in [
        "new-problem",
        "same-family-recurrence",
        "scope-mismatch",
        "env-blocked",
    ] {
        assert!(
            kind_enum.iter().any(|v| v == expected),
            "submit_task blocked.kind missing {expected}: {kind_enum:?}"
        );
    }

    let submit_triage_tool = tools
        .iter()
        .find(|t| t["name"] == "submit_triage")
        .expect("tools/list missing submit_triage");
    let decision_props = &submit_triage_tool["inputSchema"]["properties"]["decision"]["properties"];
    let action_desc = decision_props["action"]["description"]
        .as_str()
        .unwrap_or_default();
    assert!(
        action_desc.contains("expand-scope"),
        "submit_triage decision.action description missing expand-scope: {action_desc}"
    );
    assert!(
        decision_props.get("scope_add").is_some(),
        "submit_triage decision missing scope_add property: {decision_props}"
    );
    for field in ["created", "modified", "removed"] {
        assert!(
            decision_props["scope_add"]["properties"]
                .get(field)
                .is_some(),
            "scope_add missing {field}"
        );
    }
}

fn verify_expand_scope_positive(host: &mut StdioMcpHost, slug: &str, project_path: &str) {
    let claimed = host.call_ok(
        "claim_task",
        json!({ "slug": slug, "project_path": project_path }),
    );
    assert!(claimed.contains("1.1"), "{claimed}");

    host.call_ok(
        "submit_task",
        json!({
            "slug": slug,
            "local_id": "1.1",
            "project_path": project_path,
            "result": "blocked",
            "blocked": {
                "kind": "scope-mismatch",
                "reason": "missing src/b.rs in scope"
            }
        }),
    );

    let list_after_block = host.call_ok(
        "list_tasks",
        json!({ "slug": slug, "project_path": project_path }),
    );
    assert!(
        !list_after_block.contains("fix-"),
        "scope-mismatch must not derive fix-* card: {list_after_block}"
    );

    let triage = host.call_ok(
        "claim_task",
        json!({ "slug": slug, "project_path": project_path }),
    );
    assert!(
        triage.contains("不要派发子代理"),
        "scope-mismatch claim should instruct direct triage: {triage}"
    );

    let expand_receipt = host.call_ok(
        "submit_triage",
        json!({
            "slug": slug,
            "local_id": "1.1",
            "project_path": project_path,
            "decision": {
                "action": "expand-scope",
                "scope_add": { "modified": ["src/b.rs"] }
            },
            "report": "scope-mismatch confirmed; expand scope to include src/b.rs"
        }),
    );
    assert!(
        expand_receipt.contains("✓ 处置已执行：blackbox-expand/1.1（expand-scope）"),
        "{expand_receipt}"
    );
    assert!(
        expand_receipt.contains("- 新增范围路径：1 条"),
        "{expand_receipt}"
    );
    assert!(
        expand_receipt.contains("- 源任务状态：已恢复为 pending，未派生修复卡"),
        "{expand_receipt}"
    );

    let queried = host.call_ok(
        "query_task",
        json!({
            "slug": slug,
            "local_id": "1.1",
            "include_brief": true,
            "project_path": project_path,
        }),
    );
    assert!(queried.contains("pending"), "{queried}");
    assert!(queried.contains("src/a.rs"), "{queried}");
    assert!(queried.contains("src/b.rs"), "{queried}");

    let list_after_expand = host.call_ok(
        "list_tasks",
        json!({ "slug": slug, "project_path": project_path }),
    );
    assert!(
        !list_after_expand.contains("fix-"),
        "expand-scope must not create fix-* card: {list_after_expand}"
    );

    host.call_ok(
        "transition_task",
        json!({
            "slug": slug,
            "local_id": "1.1",
            "to_status": "skipped",
            "reason": "done verifying 1.1",
            "project_path": project_path,
        }),
    );
}

fn verify_env_blocked(host: &mut StdioMcpHost, slug: &str, project_path: &str) {
    let claimed = host.call_ok(
        "claim_task",
        json!({ "slug": slug, "project_path": project_path }),
    );
    assert!(claimed.contains("1.2"), "{claimed}");

    host.call_ok(
        "submit_task",
        json!({
            "slug": slug,
            "local_id": "1.2",
            "project_path": project_path,
            "result": "blocked",
            "blocked": {
                "kind": "env-blocked",
                "reason": "missing external daemon"
            }
        }),
    );

    let triage = host.call_ok(
        "claim_task",
        json!({ "slug": slug, "project_path": project_path }),
    );
    assert!(
        triage.contains("不要派发子代理"),
        "env-blocked claim should instruct direct triage: {triage}"
    );
    host.call_ok(
        "transition_task",
        json!({
            "slug": slug,
            "local_id": "1.2",
            "to_status": "skipped",
            "reason": "done verifying 1.2",
            "project_path": project_path,
        }),
    );
}

fn verify_expand_scope_negative(host: &mut StdioMcpHost, slug: &str, project_path: &str) {
    let claimed = host.call_ok(
        "claim_task",
        json!({ "slug": slug, "project_path": project_path }),
    );
    assert!(claimed.contains("1.3"), "{claimed}");

    host.call_ok(
        "submit_task",
        json!({
            "slug": slug,
            "local_id": "1.3",
            "project_path": project_path,
            "result": "blocked",
            "blocked": {
                "kind": "scope-mismatch",
                "reason": "needs extra file"
            }
        }),
    );
    host.call_ok(
        "claim_task",
        json!({ "slug": slug, "project_path": project_path }),
    );

    let err_escape = host.call_err(
        "submit_triage",
        json!({
            "slug": slug,
            "local_id": "1.3",
            "project_path": project_path,
            "decision": {
                "action": "expand-scope",
                "scope_add": { "modified": ["../outside.rs"] }
            },
            "report": "illegal path test"
        }),
    );
    assert!(
        err_escape.to_string().contains("ERR_TRIAGE_REPORT_INVALID"),
        "expected ERR_TRIAGE_REPORT_INVALID: {err_escape}"
    );

    host.call_ok(
        "claim_task",
        json!({ "slug": slug, "project_path": project_path }),
    );
    let err_conflict = host.call_err(
        "submit_triage",
        json!({
            "slug": slug,
            "local_id": "1.3",
            "project_path": project_path,
            "decision": {
                "action": "expand-scope",
                "scope_add": { "created": ["src/keep.rs"] }
            },
            "report": "conflicting scope test"
        }),
    );
    assert!(
        err_conflict.to_string().contains("ERR_SCOPE_INVALID"),
        "expected ERR_SCOPE_INVALID: {err_conflict}"
    );

    let queried = host.call_ok(
        "query_task",
        json!({
            "slug": slug,
            "local_id": "1.3",
            "include_brief": true,
            "project_path": project_path,
        }),
    );
    assert!(queried.contains("blocked"), "{queried}");
    assert!(queried.contains("src/keep.rs"), "{queried}");
    assert!(!queried.contains("../outside.rs"), "{queried}");
}

#[test]
fn stdio_blackbox_exposes_new_contracts_and_verifies_expand_scope_roundtrip() {
    let mut host = StdioMcpHost::start();
    let project_path = host.project_dir.to_string_lossy().into_owned();
    assert_tools_list_contract(&mut host);

    let slug = "blackbox-expand";
    host.call_ok(
        "add_tasks",
        json!({
            "slug": slug,
            "project_path": project_path,
            "tasks": [
                {
                    "local_id": "1.1",
                    "title": "Scope mismatch task",
                    "expert": "feature-builder",
                    "tiers": ["function"],
                    "scope": { "modified": ["src/a.rs"] },
                    "acceptance_criteria": ["AC-1"]
                },
                {
                    "local_id": "1.2",
                    "title": "Env blocked task",
                    "expert": "feature-builder",
                    "tiers": ["function"],
                    "depends_on": ["1.1"],
                    "acceptance_criteria": ["AC-2"]
                },
                {
                    "local_id": "1.3",
                    "title": "Negative expand-scope task",
                    "expert": "feature-builder",
                    "tiers": ["function"],
                    "depends_on": ["1.2"],
                    "scope": { "modified": ["src/keep.rs"] },
                    "acceptance_criteria": ["AC-3"]
                }
            ]
        }),
    );

    verify_expand_scope_positive(&mut host, slug, &project_path);
    verify_env_blocked(&mut host, slug, &project_path);
    verify_expand_scope_negative(&mut host, slug, &project_path);
}
