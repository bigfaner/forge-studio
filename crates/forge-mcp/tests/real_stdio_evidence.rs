#![cfg(test)]

//! 真机 stdio 取证宿主 + 取证链。预先建好隔离验收环境、起一个真实 `forge mcp` 进程、按步发
//! JSON-RPC、最后按 PID 定点回收并落日志；全部 `#[ignore]`，只由人点名运行：
//! `cargo test -p forge-mcp --release --test real_stdio_evidence -- --ignored --nocapture`。
//!
//! 隔离前提（bug-tools/3.1 七轮换来的）：
//! - `FORGE_HOME` 只在其下 `db/forge/forge.db` 已存在时才被采用，否则静默回退到 DSH_HOME /
//!   AppData 的真实库——启动后核对 stderr 首行「forge mcp: FORGE_HOME 生效=…（来源=FORGE_HOME…）」，
//!   来源不符立即回收进程并失败，隔离不靠下游 fail-closed 兜底；
//! - 空库须零字节无 BOM；
//! - project 行须预置（负例探针从错误消息取 project_key 后写入）。
//!
//! 产物目录：`FORGE_EVIDENCE_OUT` 或 `<workspace>/.forge/tmp/mcp-evidence/<时间戳>/`，含
//! requests.jsonl / responses.jsonl / process-log.txt / stderr.txt / state.json / forge-home / proj。
//! forge 可执行：`FORGE_EVIDENCE_FORGE_EXE` 或 `<workspace>/target/release/forge[.exe]`。

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

#[cfg(test)]
mod support;

use support::TestClock;

const RPC_TIMEOUT: Duration = Duration::from_secs(30);
const BOOT_TIMEOUT: Duration = Duration::from_secs(20);
const SESSION_ID: &str = "evidence-session";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("工作区根")
}

fn evidence_out_dir() -> PathBuf {
    std::env::var_os("FORGE_EVIDENCE_OUT").map_or_else(
        || {
            workspace_root()
                .join(".forge")
                .join("tmp")
                .join("mcp-evidence")
                .join(chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string())
        },
        PathBuf::from,
    )
}

fn forge_exe() -> PathBuf {
    std::env::var_os("FORGE_EVIDENCE_FORGE_EXE").map_or_else(
        || {
            workspace_root()
                .join("target")
                .join("release")
                .join(if cfg!(windows) { "forge.exe" } else { "forge" })
        },
        PathBuf::from,
    )
}

fn git(project_dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(project_dir)
        .output()
        .expect("git 启动失败");
    assert!(
        out.status.success(),
        "git {args:?} 失败：{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

struct StdioEvidenceHost {
    out_dir: PathBuf,
    forge_home: PathBuf,
    project_dir: PathBuf,
    commit_hash: String,
    project_key: Option<String>,
    child: Child,
    stdout: Receiver<String>,
    stderr_lines: Arc<Mutex<Vec<String>>>,
    next_id: u64,
    torn_down: bool,
}

impl StdioEvidenceHost {
    fn up(out_dir: PathBuf) -> Self {
        let exe = forge_exe();
        assert!(
            exe.is_file(),
            "forge 可执行不存在：{}——先 cargo build --release -p forge-cli 或设 FORGE_EVIDENCE_FORGE_EXE",
            exe.display()
        );
        let forge_home = out_dir.join("forge-home");
        let project_dir = out_dir.join("proj");
        let db_file = forge_home.join("db").join("forge").join("forge.db");
        fs::create_dir_all(db_file.parent().expect("db 目录")).expect("建 db 目录");
        fs::create_dir_all(&project_dir).expect("建项目目录");
        fs::File::create(&db_file).expect("建零字节空库");
        git(&project_dir, &["init"]);
        git(&project_dir, &["config", "user.name", "evidence-runner"]);
        git(
            &project_dir,
            &["config", "user.email", "evidence-runner@example.invalid"],
        );
        fs::write(project_dir.join("README.md"), "evidence sandbox project\n").expect("写 README");
        git(&project_dir, &["add", "README.md"]);
        git(
            &project_dir,
            &["commit", "-m", "evidence sandbox initial commit"],
        );
        let commit_hash = git(&project_dir, &["rev-parse", "HEAD"]);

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
        let mut child = cmd.spawn().expect("forge mcp 启动失败");
        let pid = child.id();

        let stderr_lines = Arc::new(Mutex::new(Vec::new()));
        spawn_line_reader(child.stderr.take().expect("stderr 管道"), {
            let sink = Arc::clone(&stderr_lines);
            move |line| sink.lock().expect("stderr 锁").push(line)
        });
        let (tx, rx) = mpsc::channel();
        spawn_line_reader(child.stdout.take().expect("stdout 管道"), move |line| {
            let _ = tx.send(line);
        });

        let host = Self {
            out_dir,
            forge_home,
            project_dir,
            commit_hash,
            project_key: None,
            child,
            stdout: rx,
            stderr_lines,
            next_id: 1,
            torn_down: false,
        };
        host.log(&format!(
            "started PID={pid} exe={} FORGE_HOME={}",
            exe.display(),
            host.forge_home.display()
        ));
        host.save_state();
        host
    }

    fn log(&self, text: &str) {
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.out_dir.join("process-log.txt"))
            .expect("开 process-log");
        let _ = writeln!(f, "[{}] {text}", chrono::Utc::now().to_rfc3339());
    }

    fn save_state(&self) {
        let state = json!({
            "pid": self.child.id(),
            "forgeHome": self.forge_home,
            "projectDir": self.project_dir,
            "commitHash": self.commit_hash,
            "projectKey": self.project_key,
        });
        fs::write(
            self.out_dir.join("state.json"),
            serde_json::to_string_pretty(&state).expect("state 序列化"),
        )
        .expect("写 state.json");
    }

    fn wait_forge_home_line(&self) -> Option<String> {
        let deadline = Instant::now() + BOOT_TIMEOUT;
        while Instant::now() < deadline {
            let hit = self
                .stderr_lines
                .lock()
                .expect("stderr 锁")
                .iter()
                .find(|l| l.contains("FORGE_HOME 生效="))
                .cloned();
            if hit.is_some() {
                return hit;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    }

    /// 隔离自证：来源必须是 FORGE_HOME；不符即回收进程并失败，绝不带着回退继续。
    fn assert_isolated(&mut self) -> String {
        let Some(line) = self.wait_forge_home_line() else {
            self.kill();
            panic!(
                "未见启动行「forge mcp: FORGE_HOME 生效=…」；stderr={:?}",
                self.stderr_lines.lock().expect("stderr 锁")
            );
        };
        self.log(&format!("boot: {line}"));
        assert!(
            line.contains("来源=FORGE_HOME"),
            "隔离失败：forge 根来源不是 FORGE_HOME——{line}；已回收进程"
        );
        line
    }

    fn send(&mut self, value: &Value) {
        let line = value.to_string();
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.out_dir.join("requests.jsonl"))
            .expect("开 requests.jsonl");
        writeln!(f, "{line}").expect("写 requests.jsonl");
        let stdin = self.child.stdin.as_mut().expect("stdin 管道");
        writeln!(stdin, "{line}").expect("写 stdin");
        stdin.flush().expect("flush stdin");
    }

    fn rpc(&mut self, method: &str, params: &Value) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let line = self.stdout.recv_timeout(RPC_TIMEOUT).unwrap_or_else(|_| {
            panic!(
                "{method} 读超时 {RPC_TIMEOUT:?}——PID={} 可能卡死",
                self.child.id()
            )
        });
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.out_dir.join("responses.jsonl"))
            .and_then(|mut f| writeln!(f, "{line}"))
            .expect("写 responses.jsonl");
        let msg: Value =
            serde_json::from_str(&line).unwrap_or_else(|_| panic!("{method} 响应非 JSON：{line}"));
        assert_eq!(msg["id"], id, "{method} 响应 id 不匹配：{line}");
        msg
    }

    fn initialize(&mut self) {
        self.rpc(
            "initialize",
            &json!({
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "forge-evidence-host", "version": "0.1.0" }
            }),
        );
        self.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    }

    /// 返回 `result`（无则 `error`）：两种传输口径——带 session_id/cwd，或缺席并给 project_path。
    fn call(&mut self, tool: &str, arguments: &Value, with_session: bool) -> Value {
        let mut params = json!({ "name": tool, "arguments": arguments });
        if with_session {
            params["session_id"] = json!(SESSION_ID);
            params["cwd"] = json!(self.project_dir.to_string_lossy());
        } else {
            params["project_path"] = json!(self.project_dir.to_string_lossy());
        }
        let msg = self.rpc("tools/call", &params);
        msg.get("result")
            .or_else(|| msg.get("error"))
            .cloned()
            .expect("响应既无 result 也无 error")
    }

    fn tool_names(&mut self) -> Vec<String> {
        let msg = self.rpc("tools/list", &json!({}));
        msg["result"]["tools"]
            .as_array()
            .expect("tools 数组")
            .iter()
            .map(|t| t["name"].as_str().expect("name").to_owned())
            .collect()
    }

    /// 负例探针取 project_key，再按夹具允许面预置 project 行（写径属 studio-read-faces）。
    fn seed_project(&mut self) -> String {
        let probe_text = self
            .call(
                "record_bug",
                &json!({ "summary": "negative probe unregistered project", "bug_desc": "probe",
                        "trigger_desc": "probe", "expected": "ERR_PROJECT_KEY_MISSING", "actual": "probe" }),
                true,
            )
            .to_string();
        let key = probe_text
            .split("project `")
            .nth(1)
            .and_then(|rest| rest.split('`').next())
            .unwrap_or_else(|| panic!("负例探针未返回 project_key：{probe_text}"));
        assert!(
            probe_text.contains("ERR_PROJECT_KEY_MISSING"),
            "负例探针应拒收：{probe_text}"
        );
        let conn = forge_compose::open_forge_db(&self.forge_home, &TestClock).expect("夹具开库");
        conn.lock()
            .expect("夹具连接锁")
            .execute(
                "INSERT INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
                 VALUES ('evidence-project-id', ?1, 'Evidence Project', '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
                [key],
            )
            .expect("预置 project 行");
        drop(conn);
        self.project_key = Some(key.to_owned());
        self.save_state();
        self.log(&format!("seeded project_key={key}"));
        key.to_owned()
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// 关 stdin 等自然退出；超时按 PID 定点回收。返回回收后是否仍存活。
    fn teardown(&mut self) -> bool {
        self.torn_down = true;
        drop(self.child.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => std::thread::sleep(Duration::from_millis(100)),
                Err(err) => panic!("wait 失败：{err}"),
            }
        }
        let alive = self.child.try_wait().map_or(true, |s| s.is_none());
        if alive {
            self.log(&format!(
                "killing orphan PID={}（本次自起，定点回收）",
                self.child.id()
            ));
            self.kill();
        }
        let alive = self.child.try_wait().map_or(true, |s| s.is_none());
        let summary = if alive {
            format!("WARN: PID {} still alive", self.child.id())
        } else {
            format!("confirmed: PID {} gone", self.child.id())
        };
        self.log(&summary);
        fs::write(
            self.out_dir.join("stderr.txt"),
            self.stderr_lines.lock().expect("stderr 锁").join("\n"),
        )
        .expect("写 stderr.txt");
        self.log("chain complete");
        alive
    }
}

impl Drop for StdioEvidenceHost {
    fn drop(&mut self) {
        if !self.torn_down {
            self.kill();
        }
    }
}

fn spawn_line_reader<R: std::io::Read + Send + 'static>(
    reader: R,
    on_line: impl Fn(String) + Send + 'static,
) {
    std::thread::spawn(move || {
        for line in BufReader::new(reader).lines().map_while(Result::ok) {
            on_line(line);
        }
    });
}

fn evidence_dir(label: &str) -> PathBuf {
    let dir = evidence_out_dir().join(label);
    fs::create_dir_all(&dir).expect("建取证目录");
    dir
}

#[test]
#[ignore = "真机 stdio 取证：需 release 构建 forge；收口或点名时跑（--ignored --nocapture）"]
fn bug_tools_stdio_chain() {
    let mut host = StdioEvidenceHost::up(evidence_dir("bug-tools-chain"));
    let boot = host.assert_isolated();
    assert!(boot.contains("db="), "启动行应含 db 路径：{boot}");
    host.initialize();
    host.log("initialized");

    let tools = host.tool_names();
    for tool in [
        "record_bug",
        "resolve_bug",
        "update_bug",
        "get_bug",
        "list_bugs",
    ] {
        assert!(tools.iter().any(|t| t == tool), "tools/list 缺 {tool}");
    }
    host.log(&format!("tools/list: {} tools", tools.len()));

    let project_key = host.seed_project();

    let recorded = host.call(
        "record_bug",
        &json!({ "summary": "stdio evidence probe bug", "bug_desc": "d", "trigger_desc": "t",
                "expected": "e", "actual": "a", "error_type": "evidence-probe" }),
        true,
    );
    let recorded_text = recorded.to_string();
    let bug_id = recorded_text
        .split("bugId: ")
        .nth(1)
        .and_then(|rest| rest.split(['\\', '\n']).next())
        .filter(|id| id.len() == 36)
        .unwrap_or_else(|| panic!("record_bug 未返回 bug_id：{recorded_text}"))
        .to_owned();

    let no_session = host.call(
        "record_bug",
        &json!({ "summary": "stdio evidence probe no-session", "bug_desc": "d", "trigger_desc": "t",
                "expected": "e", "actual": "a" }),
        false,
    );
    assert!(
        !no_session.to_string().contains("ERR_"),
        "缺席降级口径应成功：{no_session}"
    );

    let resolved = host.call(
        "resolve_bug",
        &json!({ "bug_id": bug_id, "outcome": "fixed", "commit_hash": host.commit_hash,
                "fix_approach": "evidence-only resolution for the stdio chain" }),
        true,
    );
    assert!(
        !resolved.to_string().contains("ERR_"),
        "resolve_bug 应成功：{resolved}"
    );

    let got = host
        .call("get_bug", &json!({ "bug_id": bug_id }), true)
        .to_string();
    assert!(got.contains("status: fixed"), "get_bug 应回终态：{got}");
    assert!(
        got.contains(&host.commit_hash),
        "get_bug 应回填 commit_hash：{got}"
    );

    let listed = host.call("list_bugs", &json!({}), true).to_string();
    assert!(
        listed.contains(&bug_id),
        "list_bugs 应回已登记缺陷：{listed}"
    );

    let alive = host.teardown();
    assert!(!alive, "forge mcp 进程未回收");
    println!(
        "EVIDENCE out_dir={} project_key={project_key} bug_id={bug_id} commit={}",
        host.out_dir.display(),
        host.commit_hash
    );
}

fn extract_chain_id(receipt: &str) -> String {
    receipt
        .split("- 队列 ID：")
        .nth(1)
        .and_then(|rest| rest.split(['\\', '\n', '"']).next())
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| panic!("回执未返回队列 ID：{receipt}"))
        .to_owned()
}

fn create_chain_and_assert(
    host: &mut StdioEvidenceHost,
    slugs: &[&str],
    expected_head: &str,
) -> String {
    let created = host
        .call("create_schedule", &json!({ "slugs": slugs }), true)
        .to_string();
    let expected_banner = format!("✓ 编排链已创建（共 {} 个容器）", slugs.len());
    assert!(
        created.contains(&expected_banner),
        "create_schedule 应成功：{created}"
    );
    assert!(
        created.contains(&format!("当前链头：{expected_head}")),
        "链头应为 {expected_head}：{created}"
    );
    extract_chain_id(&created)
}

fn assert_multi_chain_ambiguous(host: &mut StdioEvidenceHost, chain_id_1: &str, chain_id_2: &str) {
    let ambiguous_update = host
        .call("update_schedule", &json!({ "append": ["spec-e"] }), true)
        .to_string();
    assert!(
        ambiguous_update.contains("ERR_SCHEDULE_AMBIGUOUS"),
        "多链省略 chain_id 更新应报 ERR_SCHEDULE_AMBIGUOUS：{ambiguous_update}"
    );
    assert!(
        ambiguous_update.contains(chain_id_1) && ambiguous_update.contains(chain_id_2),
        "update_schedule 歧义错误应列出活跃 chain_id：{ambiguous_update}"
    );

    let ambiguous_stop = host
        .call(
            "stop_schedule",
            &json!({ "reason": "ambiguous probe" }),
            true,
        )
        .to_string();
    assert!(
        ambiguous_stop.contains("ERR_SCHEDULE_AMBIGUOUS"),
        "多链省略 chain_id 停止应报 ERR_SCHEDULE_AMBIGUOUS：{ambiguous_stop}"
    );
    assert!(
        ambiguous_stop.contains(chain_id_1) && ambiguous_stop.contains(chain_id_2),
        "stop_schedule 歧义错误应列出活跃 chain_id：{ambiguous_stop}"
    );
}

fn assert_explicit_and_single_chain_lifecycle(
    host: &mut StdioEvidenceHost,
    chain_id_1: &str,
    chain_id_2: &str,
) {
    let updated_explicit = host
        .call(
            "update_schedule",
            &json!({
                "chain_id": chain_id_1,
                "append": ["spec-e"],
                "remove": ["spec-b"]
            }),
            true,
        )
        .to_string();
    assert!(
        updated_explicit.contains("✓ 编排链已更新（共 2 个容器）")
            && updated_explicit.contains(chain_id_1)
            && updated_explicit.contains("执行顺序：spec-a → spec-e"),
        "显式 chain_id 更新应命中链1：{updated_explicit}"
    );

    let stopped_explicit = host
        .call(
            "stop_schedule",
            &json!({
                "chain_id": chain_id_1,
                "reason": "explicit stop chain 1"
            }),
            true,
        )
        .to_string();
    assert!(
        stopped_explicit.contains("✓ 编排链已停止")
            && stopped_explicit.contains(chain_id_1)
            && stopped_explicit.contains("explicit stop chain 1"),
        "显式 chain_id 停止应命中链1：{stopped_explicit}"
    );

    let updated_single = host
        .call("update_schedule", &json!({ "append": ["spec-f"] }), true)
        .to_string();
    assert!(
        updated_single.contains("✓ 编排链已更新（共 3 个容器）")
            && updated_single.contains(chain_id_2)
            && updated_single.contains("执行顺序：spec-c → spec-d → spec-f"),
        "单链省略 chain_id 更新应自动命中链2：{updated_single}"
    );

    let stopped_single = host
        .call(
            "stop_schedule",
            &json!({ "reason": "auto-matched single chain stop" }),
            true,
        )
        .to_string();
    assert!(
        stopped_single.contains("✓ 编排链已停止")
            && stopped_single.contains(chain_id_2)
            && stopped_single.contains("auto-matched single chain stop"),
        "单链省略 chain_id 停止应自动命中链2：{stopped_single}"
    );
}

#[test]
#[ignore = "真机 stdio 取证：需 release 构建 forge；收口或点名时跑（--ignored --nocapture）"]
fn schedule_multi_chain_stdio_chain() {
    let mut host = StdioEvidenceHost::up(evidence_dir("schedule-multi-chain"));
    let boot = host.assert_isolated();
    assert!(boot.contains("db="), "启动行应含 db 路径：{boot}");
    host.initialize();
    host.log("initialized");

    let tools = host.tool_names();
    for tool in ["create_schedule", "update_schedule", "stop_schedule"] {
        assert!(tools.iter().any(|t| t == tool), "tools/list 缺 {tool}");
    }
    host.log(&format!("tools/list: {} tools", tools.len()));

    let chain_id_1 = create_chain_and_assert(&mut host, &["spec-a", "spec-b"], "spec-a");
    let chain_id_2 = create_chain_and_assert(&mut host, &["spec-c", "spec-d"], "spec-c");
    assert_ne!(chain_id_1, chain_id_2, "两条并行队列应分配不同 chain_id");

    let conflict = host
        .call(
            "create_schedule",
            &json!({ "slugs": ["spec-b", "spec-e"] }),
            true,
        )
        .to_string();
    assert!(
        conflict.contains("ERR_SCHEDULE_SLUG_CONFLICT")
            && conflict.contains("spec-b")
            && conflict.contains(&chain_id_1),
        "跨链重复 slug 应报 ERR_SCHEDULE_SLUG_CONFLICT 并指名 slug 与 chain_id：{conflict}"
    );

    assert_multi_chain_ambiguous(&mut host, &chain_id_1, &chain_id_2);
    assert_explicit_and_single_chain_lifecycle(&mut host, &chain_id_1, &chain_id_2);

    let alive = host.teardown();
    assert!(!alive, "forge mcp 进程未回收");
    println!(
        "EVIDENCE out_dir={} chain_id_1={chain_id_1} chain_id_2={chain_id_2}",
        host.out_dir.display()
    );
}
