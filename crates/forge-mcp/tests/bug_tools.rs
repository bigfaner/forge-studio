#![cfg(test)]

//! bug 工具面的会话语义、reporter 解析与错误投影（internal-api）：
//! session 缺席降级缺席、project 不可解析才拒收（dsh `optionalSessionId` /
//! `requireProjectId` 口径）；reporter 以会话 cwd 经 `ctx.runner` 解析 git
//! 身份，缺席落 `unknown` 占位；`ForgeMcpError::from_project` 逐码透传，
//! 每类拒收断言错误码与 bugs / bug_revisions 零落库。
//! 夹具经既有公开开库入口访问库（forge-mcp 不直依 rusqlite）。

#[cfg(test)]
mod support;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use forge_infra::ports::{CommandRunner, RunError, RunOutput};
use serde_json::{Value, json};
use support::{
    TestCanonicalize, TestClock, TestProbe, TestSession, call_tool, project_key_of, session,
    session_with_deps,
};

fn fixture_session_with(runner: Arc<dyn CommandRunner>) -> TestSession {
    let guard = tempfile::tempdir().expect("临时目录创建失败");
    let forge_home = guard.path().join("forge-home");
    let project_root = guard.path().join("project");
    std::fs::create_dir_all(&project_root).expect("项目根创建失败");
    let deps = forge_mcp::server::ServerDeps {
        expert_probe: support::fixed_expert_probe(&[]),
        probe: Arc::new(TestProbe {
            forge_home: forge_home.clone(),
            cwd: project_root.clone(),
        }),
        canonicalize: Arc::new(TestCanonicalize),
        runner,
        clock: Arc::new(TestClock),
    };
    session_with_deps(guard, forge_home, project_root, deps)
}

fn db_file(forge_home: &Path) -> PathBuf {
    forge_home.join("db").join("forge").join("forge.db")
}

/// 预置 project 行（project 行写径属 studio-read-faces，夹具按允许面预置）。
fn seed_project(session: &TestSession) {
    let key = project_key_of(&session.project_root);
    let conn = forge_mcp::db::open_forge_db(&session.forge_home, &TestClock).expect("夹具开库失败");
    let guard = conn.lock().expect("夹具连接锁");
    guard
        .execute(
            "INSERT INTO project_projects (id, project_key, title, forge_dir, forge_dir_external, worktree_dir, archived, created_at, updated_at)
             VALUES ('fx-project-id', ?1, 'Fixture Project', '', 0, '', 0, '2026-01-15T08:00:00+00:00', '2026-01-15T08:00:00+00:00')",
            [key.as_str()],
        )
        .expect("预置 project 行失败");
}

struct LedgerCounts {
    bugs: i64,
    revisions: i64,
}

fn ledger_counts(session: &TestSession) -> LedgerCounts {
    let conn = forge_db::open_readonly(&db_file(&session.forge_home)).expect("只读开库失败");
    let count = |table: &str| -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("计数查询失败")
    };
    LedgerCounts {
        bugs: count("project_bugs"),
        revisions: count("project_bug_revisions"),
    }
}

/// 最近一条 bug 的 reporter 与登记留痕。
fn last_reporter(session: &TestSession) -> (String, Option<String>) {
    let conn = forge_db::open_readonly(&db_file(&session.forge_home)).expect("只读开库失败");
    conn.query_row(
        "SELECT reporter, report_session_id FROM project_bugs ORDER BY rowid DESC LIMIT 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .expect("reporter 查询失败")
}

fn record_args() -> Value {
    json!({
        "summary": "登录接口超时",
        "bug_desc": "POST /login 在并发下超时",
        "trigger_desc": "并发 50 请求",
        "expected": "2s 内响应",
        "actual": "10s 后超时",
    })
}

fn bug_id_from(receipt: &str) -> String {
    let marker = "- bugId: ";
    let from = receipt
        .find(marker)
        .unwrap_or_else(|| panic!("回执缺少 bugId：{receipt}"));
    receipt[from + marker.len()..]
        .lines()
        .next()
        .expect("bugId 行非空")
        .trim()
        .to_owned()
}

async fn record_one(session: &TestSession) -> String {
    let receipt = call_tool(session, "record_bug", record_args())
        .await
        .expect("record_bug 应成功");
    bug_id_from(&receipt)
}

/// git config 回答替身：user.name / user.email 按注入值回答并记录调用 cwd，
/// 其余 git 命令一律失败（键派生走非 worktree 路径、fix evidence 走 soft-fail）。
struct GitConfigRunner {
    config: std::collections::HashMap<String, String>,
    observed: Mutex<Vec<(String, Option<PathBuf>)>>,
}

impl GitConfigRunner {
    fn with_identity(name: &str, email: &str) -> Arc<Self> {
        Arc::new(Self {
            config: [
                ("user.name".to_owned(), name.to_owned()),
                ("user.email".to_owned(), email.to_owned()),
            ]
            .into_iter()
            .collect(),
            observed: Mutex::new(Vec::new()),
        })
    }
}

impl CommandRunner for GitConfigRunner {
    fn run(&self, program: &str, args: &[&str], cwd: Option<&Path>) -> Result<RunOutput, RunError> {
        if program == "git" && args.len() == 2 && args[0] == "config" {
            self.observed
                .lock()
                .expect("observed 锁")
                .push((args[1].to_owned(), cwd.map(Path::to_path_buf)));
            let stdout = self.config.get(args[1]).cloned().unwrap_or_default();
            return Ok(RunOutput {
                stdout,
                stderr: String::new(),
                code: 0,
            });
        }
        Err(RunError {
            message: "git unavailable in fixture".to_owned(),
        })
    }
}

// ── 会话语义：缺席降级 / project 不可解析拒收 ──

#[tokio::test]
async fn record_bug_without_session_context_degrades_to_absent() {
    let session = session();
    seed_project(&session);

    let receipt = call_tool(&session, "record_bug", record_args())
        .await
        .expect("session 缺席应降级为缺席而非拒收");
    assert!(receipt.starts_with("✓ Bug registered (open)"), "{receipt}");

    let (reporter, report_session) = last_reporter(&session);
    assert_eq!(reporter, "unknown", "git 身份缺席落 unknown 占位");
    assert_eq!(report_session, None, "session 缺席落库留痕为 NULL");
    let counts = ledger_counts(&session);
    assert_eq!((counts.bugs, counts.revisions), (1, 0));
}

#[tokio::test]
async fn record_bug_with_unresolvable_project_is_rejected() {
    let session = session();
    seed_project(&session);

    let mut args = record_args();
    let missing = session
        .project_root
        .parent()
        .unwrap()
        .join("missing-dir")
        .to_string_lossy()
        .into_owned();
    args["cwd"] = json!(missing);
    let error = call_tool(&session, "record_bug", args)
        .await
        .expect_err("project 不可解析应拒收");
    assert_eq!(error.code, "ERR_PROJECT_PATH_UNRESOLVABLE", "{error}");

    let counts = ledger_counts(&session);
    assert_eq!((counts.bugs, counts.revisions), (0, 0), "拒收零落库");
}

// ── reporter：以会话 cwd 解析 git 身份 ──

#[tokio::test]
async fn record_bug_resolves_reporter_from_session_cwd() {
    let runner = GitConfigRunner::with_identity("张三", "zhang@example.com");
    let session = fixture_session_with(Arc::<GitConfigRunner>::clone(&runner));
    seed_project(&session);

    let mut args = record_args();
    args["cwd"] = json!(session.project_root.to_string_lossy().into_owned());
    let receipt = call_tool(&session, "record_bug", args)
        .await
        .expect("record_bug 应成功");
    assert!(receipt.starts_with("✓ Bug registered (open)"), "{receipt}");

    let (reporter, _) = last_reporter(&session);
    assert_eq!(reporter, "张三 <zhang@example.com>");

    let observed = runner.observed.lock().expect("observed 锁").clone();
    for key in ["user.name", "user.email"] {
        let call = observed
            .iter()
            .find(|(k, _)| k == key)
            .unwrap_or_else(|| panic!("应以参数数组调用 git config {key}"));
        let expected = std::fs::canonicalize(&session.project_root).expect("项目根规范化失败");
        assert_eq!(
            call.1.as_deref(),
            Some(expected.as_path()),
            "git config 应以会话 cwd 为执行目录"
        );
    }
}

// ── 错误投影：from_project 逐码透传 + 零落库 ──

/// 经工具面可达的内核拒收类（每类一条）：记录时 3 类、回填时 8 类。
fn rejection_cases(bug_id: &str) -> Vec<(Value, &'static str)> {
    let valid_hash = "e2e1a0f0111122223333444444444444e2e1a0f0";
    let missing_target = "e2e1a0f0-1111-2222-3333-444444444444";
    vec![
        (
            json!({
                "summary": "x".repeat(51),
                "bug_desc": "d", "trigger_desc": "t", "expected": "e", "actual": "a",
            }),
            "ERR_BUG_SUMMARY_TOO_LONG",
        ),
        (
            json!({
                "summary": "复发引用不存在",
                "bug_desc": "d", "trigger_desc": "t", "expected": "e", "actual": "a",
                "recurrence_of": missing_target,
            }),
            "ERR_BUG_RECURRENCE_TARGET_MISSING",
        ),
        (
            json!({
                "summary": "复发引用非法",
                "bug_desc": "d", "trigger_desc": "t", "expected": "e", "actual": "a",
                "recurrence_of": "not-a-uuid",
            }),
            "ERR_BUG_ID_INVALID",
        ),
        (
            json!({ "bug_id": bug_id, "outcome": "fixed" }),
            "ERR_BUG_RESOLUTION_FIELD_MISSING",
        ),
        (
            json!({
                "bug_id": bug_id, "outcome": "fixed",
                "commit_hash": "abc", "fix_approach": "修了",
            }),
            "ERR_BUG_COMMIT_HASH_INVALID",
        ),
        (
            json!({
                "bug_id": bug_id, "outcome": "fixed",
                "commit_hash": valid_hash,
                "fix_approach": "修了", "close_kind": "wont-fix",
            }),
            "ERR_BUG_RESOLUTION_FIELD_CONFLICT",
        ),
        (
            json!({ "bug_id": bug_id, "outcome": "closed", "close_reason": "算了" }),
            "ERR_BUG_RESOLUTION_FIELD_MISSING",
        ),
        (
            json!({
                "bug_id": bug_id, "outcome": "closed",
                "close_kind": "duplicate", "close_reason": "重复",
            }),
            "ERR_BUG_RESOLUTION_FIELD_MISSING",
        ),
        (
            json!({
                "bug_id": bug_id, "outcome": "closed",
                "close_kind": "duplicate", "close_reason": "重复",
                "duplicate_of": missing_target,
            }),
            "ERR_BUG_DUPLICATE_TARGET_MISSING",
        ),
        (
            json!({
                "bug_id": bug_id, "outcome": "closed",
                "close_kind": "duplicate", "close_reason": "重复",
                "duplicate_of": bug_id,
            }),
            "ERR_BUG_DUPLICATE_SELF_REF",
        ),
        (
            json!({
                "bug_id": missing_target,
                "outcome": "unresolved", "unresolved_reason": "复现不了",
            }),
            "ERR_BUG_NOT_FOUND",
        ),
    ]
}

async fn assert_rejected_zero_write(session: &TestSession, args: &Value, expected_code: &str) {
    let before = ledger_counts(session);
    let tool = if args.get("summary").is_some() {
        "record_bug"
    } else {
        "resolve_bug"
    };
    let error = call_tool(session, tool, args.clone())
        .await
        .expect_err("拒收类用例应报错");
    assert_eq!(error.code, expected_code, "args={args} error={error}");
    let after = ledger_counts(session);
    assert_eq!(after.bugs, before.bugs, "拒收零落库：{error}");
    assert_eq!(after.revisions, before.revisions, "拒收零落库：{error}");
}

#[tokio::test]
async fn from_project_projects_kernel_codes_without_writes() {
    let session = session();
    seed_project(&session);
    let bug_id = record_one(&session).await;

    for (args, expected_code) in rejection_cases(&bug_id) {
        assert_rejected_zero_write(&session, &args, expected_code).await;
    }

    // 终态成功写径 + 终态后拒收（ERR_BUG_NOT_OPEN）：成功恰新增 1 条 revision。
    let close = call_tool(
        &session,
        "resolve_bug",
        json!({
            "bug_id": &bug_id, "outcome": "closed",
            "close_kind": "wont-fix", "close_reason": "外部问题",
        }),
    )
    .await
    .expect("closed 回填应成功");
    assert!(close.contains("(closed)"), "{close}");
    let update = call_tool(
        &session,
        "update_bug",
        json!({ "bug_id": &bug_id, "note": "终态后修订" }),
    )
    .await
    .expect_err("终态后 update_bug 应拒收");
    assert_eq!(update.code, "ERR_BUG_NOT_OPEN", "{update}");

    let counts = ledger_counts(&session);
    assert_eq!((counts.bugs, counts.revisions), (1, 1));
}
