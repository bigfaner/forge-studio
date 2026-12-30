#![cfg(test)]

mod support;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use support::TestClock;

const RPC_TIMEOUT: Duration = Duration::from_secs(30);
const BOOT_TIMEOUT: Duration = Duration::from_secs(20);
const SESSION_ID: &str = "claude-code:checkpoint-blackbox";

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
    forge_home: PathBuf,
    project_dir: PathBuf,
    commit_hash: String,
    fix_commit_hash: String,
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
        git(&project_dir, &["config", "user.name", "checkpoint-test"]);
        git(
            &project_dir,
            &["config", "user.email", "checkpoint-test@example.invalid"],
        );
        fs::write(project_dir.join("README.md"), "checkpoint sandbox\n").expect("write README");
        git(&project_dir, &["add", "README.md"]);
        git(&project_dir, &["commit", "-m", "initial commit"]);
        let commit_hash = git(&project_dir, &["rev-parse", "HEAD"]);

        fs::write(project_dir.join("README.md"), "checkpoint sandbox v2\n").expect("update README");
        git(&project_dir, &["add", "README.md"]);
        git(&project_dir, &["commit", "-m", "fix commit"]);
        let fix_commit_hash = git(&project_dir, &["rev-parse", "HEAD"]);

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
            forge_home,
            project_dir,
            commit_hash,
            fix_commit_hash,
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
                "clientInfo": { "name": "checkpoint-tools-test", "version": "0.1.0" }
            }),
        );
        self.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    }

    fn call_ok(&mut self, tool: &str, mut arguments: Value) -> String {
        if let Some(obj) = arguments.as_object_mut() {
            obj.entry("session_id").or_insert_with(|| json!(SESSION_ID));
            obj.entry("cwd")
                .or_insert_with(|| json!(self.project_dir.to_string_lossy()));
        }
        let params = json!({
            "name": tool,
            "arguments": arguments,
        });
        let msg = self.rpc("tools/call", &params);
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

fn extract_claimed_local_id(receipt: &str, slug: &str) -> String {
    let prefix = format!("- 任务键：{slug}/");
    receipt
        .lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| panic!("claim_task receipt missing `{prefix}`:\n{receipt}"))
        .to_owned()
}

fn seed_container_tasks(host: &mut StdioMcpHost, slug: &str, project_path: &str) {
    host.call_ok(
        "add_tasks",
        json!({
            "slug": slug,
            "project_path": project_path,
            "tasks": [
                {
                    "local_id": "1.1",
                    "title": "Root task that blocks",
                    "expert": "feature-builder",
                    "tiers": ["function"],
                    "acceptance_criteria": ["AC-1"]
                },
                {
                    "local_id": "1.2",
                    "title": "Second normal task",
                    "expert": "feature-builder",
                    "tiers": ["function"],
                    "acceptance_criteria": ["AC-2"]
                },
                {
                    "local_id": "1.3",
                    "title": "Third normal task",
                    "expert": "feature-builder",
                    "tiers": ["function"],
                    "acceptance_criteria": ["AC-3"]
                }
            ]
        }),
    );
}

fn clear_fix_root_ids(forge_home: &Path) -> usize {
    let conn = forge_compose::open_forge_db(forge_home, &TestClock).expect("open db");
    let guard = conn.lock().expect("db lock");
    guard
        .execute_batch("DROP TRIGGER trg_task_settlements_no_update;")
        .expect("drop update trigger");
    let count = guard
        .execute(
            "UPDATE task_settlements SET fix_root_id = NULL WHERE fix_root_id IS NOT NULL",
            [],
        )
        .expect("clear fix_root_id");
    guard
        .execute_batch(
            "CREATE TRIGGER trg_task_settlements_no_update BEFORE UPDATE ON task_settlements \
             BEGIN SELECT RAISE(ABORT, 'task_settlements: append-only violation (update)'); END;",
        )
        .expect("restore update trigger");
    count
}

#[test]
fn query_impl_checkpoints_stdio_computes_exact_fix_density_and_null_fallback() {
    let mut host = StdioMcpHost::start();
    let project_path = host.project_dir.to_string_lossy().into_owned();
    let slug = "checkpoint-fix-density";

    seed_container_tasks(&mut host, slug, &project_path);

    let claim_1 = host.call_ok(
        "claim_task",
        json!({ "slug": slug, "project_path": project_path }),
    );
    let blocked_local_id = extract_claimed_local_id(&claim_1, slug);

    host.call_ok(
        "submit_task",
        json!({
            "slug": slug,
            "local_id": blocked_local_id,
            "project_path": project_path,
            "result": "blocked",
            "ac_results": [{ "met": false, "evidence": "blocked on root cause" }],
            "blocked": { "reason": "needs fix card", "kind": "new-problem" }
        }),
    );

    let tasks_text = host.call_ok(
        "list_tasks",
        json!({ "slug": slug, "project_path": project_path }),
    );
    assert!(
        tasks_text.contains("fix-1"),
        "expected auto-derived fix-1 card: {tasks_text}"
    );

    let mut settled_fix = false;
    let commit_1 = host.commit_hash.clone();
    let fix_commit = host.fix_commit_hash.clone();
    for _ in 0..4 {
        let claim = host.call_ok(
            "claim_task",
            json!({ "slug": slug, "project_path": project_path }),
        );
        let local_id = extract_claimed_local_id(&claim, slug);
        let (commit_hash, ac_results) = if local_id.starts_with("fix-") {
            settled_fix = true;
            (fix_commit.clone(), json!([]))
        } else {
            (commit_1.clone(), json!([{ "met": true, "evidence": "ok" }]))
        };
        host.call_ok(
            "submit_task",
            json!({
                "slug": slug,
                "local_id": local_id,
                "project_path": project_path,
                "result": "success",
                "summary": format!("completed {local_id}"),
                "ac_results": ac_results,
                "files": { "modified": ["README.md"] },
                "commit_hash": commit_hash,
                "evidence": { "artifacts": ["README.md"], "tiers": { "unit": ["README.md"] } },
                "gate": { "compile": true, "fmt": true, "lint": true, "test": true }
            }),
        );
    }
    assert!(settled_fix, "expected fix-* card to be claimed and settled");

    host.call_ok(
        "record_impl_checkpoint",
        json!({
            "slug": slug,
            "mark": "first-pass-complete",
            "project_path": project_path,
        }),
    );

    let expected_metrics =
        "- metrics: firstPassRate=0.75 reworkRatio=0.20 reviewWaves=1 fixDensity=0.25";
    let receipt = host.call_ok(
        "query_impl_checkpoints",
        json!({ "slug": slug, "project_path": project_path }),
    );
    assert!(
        receipt.contains(expected_metrics),
        "expected `{expected_metrics}` in:\n{receipt}"
    );

    assert_eq!(
        clear_fix_root_ids(&host.forge_home),
        1,
        "expected 1 settlement row with fix_root_id"
    );

    let fallback_receipt = host.call_ok(
        "query_impl_checkpoints",
        json!({ "slug": slug, "project_path": project_path }),
    );
    assert!(
        fallback_receipt.contains(expected_metrics),
        "expected `{expected_metrics}` after NULL fallback in:\n{fallback_receipt}"
    );
}
