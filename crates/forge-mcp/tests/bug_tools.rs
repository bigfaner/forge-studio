#![cfg(test)]

//! bug 工具面的会话语义、reporter 解析与错误投影（internal-api）：
//! session 缺席降级缺席、project 不可解析才拒收（dsh `optionalSessionId` /
//! `requireProjectId` 口径）；reporter 以会话 cwd 经 `ctx.runner` 解析 git
//! 身份，缺席落 `unknown` 占位；`ForgeMcpError::from_project` 逐码透传，
//! 每类拒收断言错误码与 bugs / bug_revisions 零落库。
//! 夹具经既有公开开库入口访问库（forge-mcp 不直依 rusqlite）。
//!
//! 另含黑盒全链与执行点校验（public-api）：五工具各经一次 `tools/call` 串成
//! record → update → resolve(fixed) → get_bug → list_bugs，逐跳断言回执字段
//! （`- key: value` 行解析后按值比较——键序无关）；执行点校验每类一条。

#[cfg(test)]
mod support;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use forge_infra::ports::{Clock, CommandRunner, RunError, RunOutput};
use serde_json::{Value, json};
use support::{
    TestCanonicalize, TestClock, TestProbe, TestSession, call_tool, project_key_of, session,
    session_with_deps, test_now,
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

/// 递增时钟替身：每次 now() 前进 1 秒——固定时钟同刻下链 entries 排序退化为 id 序。
struct AdvancingClock(AtomicU64);

impl Clock for AdvancingClock {
    fn now(&self) -> DateTime<Utc> {
        test_now() + Duration::seconds(self.0.fetch_add(1, Ordering::SeqCst).cast_signed())
    }
}

fn fixture_session_with_advancing_clock() -> TestSession {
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
        runner: Arc::new(support::TestRunner),
        clock: Arc::new(AdvancingClock(AtomicU64::new(0))),
    };
    session_with_deps(guard, forge_home, project_root, deps)
}

fn db_file(forge_home: &Path) -> PathBuf {
    forge_home.join("db").join("forge").join("forge.db")
}

/// 预置 project 行（project 行写径属 studio-read-faces，夹具按允许面预置）。
fn seed_project(session: &TestSession) {
    let key = project_key_of(&session.project_root);
    let conn = forge_compose::open_forge_db(&session.forge_home, &TestClock).expect("夹具开库失败");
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

/// 回执 `- key: value` 行取值（值含冒号按行尾取全；键序无关的按值断言入口）。
fn receipt_field(receipt: &str, key: &str) -> Option<String> {
    receipt
        .lines()
        .find_map(|line| line.strip_prefix(&format!("- {key}: ")).map(str::to_owned))
}

fn assert_receipt_field(receipt: &str, key: &str, expected: &str) {
    assert_eq!(
        receipt_field(receipt, key).as_deref(),
        Some(expected),
        "回执 {key} 字段：{receipt}"
    );
}

fn assert_receipt_field_absent(receipt: &str, key: &str) {
    assert!(
        receipt_field(receipt, key).is_none(),
        "回执不应携带 {key} 行：{receipt}"
    );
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
            timed_out: false,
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

// ── 黑盒全链：record → update → resolve(fixed) → get_bug → list_bugs ──

#[tokio::test]
async fn full_chain_receipts_match_dsh_shape() {
    let session = session();
    seed_project(&session);

    // record_bug：{ card, errorTypeSuggestions } 投影——空台账时 suggestions 缺席。
    let mut args = record_args();
    args["error_type"] = json!("timeout");
    args["suspected"] = json!("src/login.rs:42");
    let record = call_tool(&session, "record_bug", args)
        .await
        .expect("record_bug 应成功");
    assert!(
        record.starts_with("✓ Bug registered (open) — 登录接口超时"),
        "{record}"
    );
    let bug_id = bug_id_from(&record);
    assert_receipt_field(&record, "status", "open");
    assert_receipt_field(&record, "errorType", "timeout");
    assert_receipt_field(&record, "suspected", "src/login.rs:42");
    assert_receipt_field_absent(&record, "errorTypeSuggestions");

    let update = call_tool(
        &session,
        "update_bug",
        json!({
            "bug_id": &bug_id,
            "note": "定位到并发路径",
            "summary": "登录超时（并发放大）",
        }),
    )
    .await
    .expect("update_bug 应成功");
    assert!(
        update.starts_with("✓ Bug updated (open) — 登录超时（并发放大）"),
        "{update}"
    );
    assert_receipt_field(&update, "bugId", &bug_id);

    let commit_hash = "e2e1a0f0111122223333444444444444e2e1a0f0";
    let fixed = call_tool(
        &session,
        "resolve_bug",
        json!({
            "bug_id": &bug_id, "outcome": "fixed",
            "commit_hash": commit_hash, "fix_approach": "收敛并发上限",
        }),
    )
    .await
    .expect("resolve_bug fixed 应成功");
    assert!(
        fixed.starts_with("✓ Bug backfilled (fixed) — 登录超时（并发放大）"),
        "{fixed}"
    );
    assert_receipt_field(&fixed, "status", "fixed");
    assert_receipt_field(&fixed, "commitHash", commit_hash);

    // get_bug：单条不在链上，chain 与 duplicateTargetClosed 缺席；两笔修订各一条。
    let fetched = call_tool(&session, "get_bug", json!({ "bug_id": &bug_id }))
        .await
        .expect("get_bug 应成功");
    assert!(
        fetched.starts_with("✓ Bug fetched — 登录超时（并发放大）"),
        "{fetched}"
    );
    assert_receipt_field(&fetched, "bugId", &bug_id);
    assert_receipt_field(&fetched, "status", "fixed");
    assert_receipt_field(&fetched, "commitHash", commit_hash);
    assert_receipt_field(&fetched, "bug_desc", "POST /login 在并发下超时");
    assert_receipt_field(&fetched, "fix_approach", "收敛并发上限");
    assert!(
        fetched.contains("note: 定位到并发路径") && fetched.contains("note: fixed: 收敛并发上限"),
        "revisions 全量携带两笔修订注记：{fetched}"
    );
    assert_eq!(fetched.matches("- revision_seq: ").count(), 2, "{fetched}");
    assert_receipt_field_absent(&fetched, "chain");
    assert!(!fetched.contains("- duplicate target closed:"), "{fetched}");

    // list_bugs：{ cards }——仅卡片行，无 total 键。
    let list = call_tool(&session, "list_bugs", json!({}))
        .await
        .expect("list_bugs 应成功");
    let lines: Vec<&str> = list.lines().collect();
    assert_eq!(lines[0], "✓ 1 bug(s) matched", "{list}");
    assert_eq!(
        lines[1],
        format!("- {bug_id} [fixed] 登录超时（并发放大） (timeout)"),
        "{list}"
    );
    assert_eq!(lines.len(), 2, "回执顶层仅 cards（无 total 键）：{list}");
}

#[tokio::test]
async fn get_bug_carries_chain_context_and_duplicate_target_closed() {
    let session = fixture_session_with_advancing_clock();
    seed_project(&session);

    let mut root_args = record_args();
    root_args["error_type"] = json!("timeout");
    let root = bug_id_from(
        &call_tool(&session, "record_bug", root_args)
            .await
            .expect("根登记应成功"),
    );

    let mut recurrence = record_args();
    recurrence["summary"] = json!("同一问题复发：并发超时再现");
    recurrence["recurrence_of"] = json!(&root);
    let child_receipt = call_tool(&session, "record_bug", recurrence)
        .await
        .expect("复发登记应成功");
    assert!(
        child_receipt.contains("- errorTypeSuggestions (reuse first): timeout"),
        "{child_receipt}"
    );
    assert_receipt_field(&child_receipt, "recurrenceOf", &root);
    let child = bug_id_from(&child_receipt);

    // get_bug 复发链上下文：length / position / root（root 登记在先、chronological 首位）。
    let root_view = call_tool(&session, "get_bug", json!({ "bug_id": &root }))
        .await
        .expect("get_bug 根应成功");
    assert_receipt_field(
        &root_view,
        "chain",
        &format!("length 2, position 0, root {root}"),
    );
    let child_view = call_tool(&session, "get_bug", json!({ "bug_id": &child }))
        .await
        .expect("get_bug 子应成功");
    assert_receipt_field(
        &child_view,
        "chain",
        &format!("length 2, position 1, root {root}"),
    );

    // duplicate 关闭：目标须未终态时先关 child，再终态 root；关闭不级联，get_bug
    // 现查目标态标注 duplicateTargetClosed。
    call_tool(
        &session,
        "resolve_bug",
        json!({
            "bug_id": &child, "outcome": "closed",
            "close_kind": "duplicate", "close_reason": "与根因重复",
            "duplicate_of": &root,
        }),
    )
    .await
    .expect("duplicate 关闭应成功");
    call_tool(
        &session,
        "resolve_bug",
        json!({
            "bug_id": &root, "outcome": "closed",
            "close_kind": "wont-fix", "close_reason": "外部依赖问题",
        }),
    )
    .await
    .expect("根关闭应成功");
    let dup_view = call_tool(&session, "get_bug", json!({ "bug_id": &child }))
        .await
        .expect("get_bug duplicate 应成功");
    let closed_line = receipt_field(&dup_view, "duplicate target closed")
        .expect("duplicate 目标已 closed 应标注：{dup_view}");
    assert!(
        closed_line.starts_with(&root),
        "duplicate 目标 bug_id 应为 {root}：{closed_line}"
    );
}

// ── 执行点校验：resolve 条件必填四组合 ──

#[tokio::test]
async fn resolve_bug_rejects_missing_conditional_fields_per_outcome() {
    let session = session();
    seed_project(&session);
    let bug_id = record_one(&session).await;
    let valid_hash = "e2e1a0f0111122223333444444444444e2e1a0f0";

    for (args, missing) in [
        (
            json!({ "bug_id": &bug_id, "outcome": "fixed", "commit_hash": valid_hash }),
            "fix_approach",
        ),
        (
            json!({ "bug_id": &bug_id, "outcome": "unresolved" }),
            "unresolved_reason",
        ),
        (
            json!({ "bug_id": &bug_id, "outcome": "closed", "close_kind": "wont-fix" }),
            "close_reason",
        ),
        (
            json!({
                "bug_id": &bug_id, "outcome": "closed",
                "close_kind": "duplicate", "close_reason": "重复",
            }),
            "duplicate_of",
        ),
    ] {
        let error = call_tool(&session, "resolve_bug", args.clone())
            .await
            .expect_err("条件必填应拒收");
        assert_eq!(
            error.code, "ERR_BUG_RESOLUTION_FIELD_MISSING",
            "args={args} error={error}"
        );
        assert!(
            error.message.contains(missing),
            "缺字段 {missing} 应出现在回执：{error}"
        );
    }
}

// ── 执行点校验：update_bug 空串语义分野 ──

#[tokio::test]
async fn update_bug_empty_string_clears_clearable_and_keeps_replacements() {
    let session = session();
    seed_project(&session);
    let root = record_one(&session).await;

    let mut args = record_args();
    args["error_type"] = json!("timeout");
    args["suspected"] = json!("src/login.rs:42");
    args["recurrence_of"] = json!(&root);
    let bug_id = bug_id_from(
        &call_tool(&session, "record_bug", args)
            .await
            .expect("登记应成功"),
    );

    let updated = call_tool(
        &session,
        "update_bug",
        json!({
            "bug_id": &bug_id,
            "note": "清空三键；替换字段空串视为缺省",
            "summary": "",
            "bug_desc": "",
            "error_type": "",
            "suspected": "",
            "recurrence_of": "",
        }),
    )
    .await
    .expect("update_bug 应成功");

    // 替换字段空串 = unchanged；clearable 三键空串 = 置空 / 摘链（同 dsh）。
    assert!(
        updated.starts_with("✓ Bug updated (open) — 登录接口超时"),
        "替换字段空串不改动 summary：{updated}"
    );
    assert_receipt_field_absent(&updated, "errorType");
    assert_receipt_field_absent(&updated, "suspected");
    assert_receipt_field_absent(&updated, "recurrenceOf");
    assert_receipt_field(&updated, "bugId", &bug_id);
}

// ── 执行点校验：list_bugs 非负分页与 status / sort 词表 ──

#[tokio::test]
async fn list_bugs_rejects_negative_offset_and_out_of_vocab_status_sort() {
    let session = session();
    seed_project(&session);

    let negative = call_tool(&session, "list_bugs", json!({ "offset": -1 }))
        .await
        .expect_err("负 offset 应拒收");
    assert_eq!(negative.code, "ERR_TOOL_ARGS_INVALID", "{negative}");

    let status = call_tool(&session, "list_bugs", json!({ "status": ["bogus"] }))
        .await
        .expect_err("词外 status 应拒收");
    assert_eq!(status.code, "ERR_TOOL_ARGS_INVALID", "{status}");
    assert_eq!(
        status.message,
        "list_bugs: status must only contain [open, fixed, unresolved, closed], got `bogus`",
        "{status}"
    );

    let sort = call_tool(&session, "list_bugs", json!({ "sort": "recent" }))
        .await
        .expect_err("词外 sort 应拒收");
    assert_eq!(sort.code, "ERR_TOOL_ARGS_INVALID", "{sort}");
    assert_eq!(
        sort.message, "list_bugs: sort must be one of [active, created], got `recent`",
        "{sort}"
    );
}

// ── 登记现场证据：缺省取项目仓库 HEAD，显式入参优先 ──

const HEAD_HASH: &str = "0123456789abcdef0123456789abcdef01234567";

/// git 替身：身份按注入回答，`rev-parse` 按脚本回答，其余失败。
struct GitDiscoveryRunner;

impl CommandRunner for GitDiscoveryRunner {
    fn run(
        &self,
        program: &str,
        args: &[&str],
        _cwd: Option<&Path>,
    ) -> Result<RunOutput, RunError> {
        let stdout = match (program, args) {
            ("git", ["config", "user.name"]) => "Walker".to_owned(),
            ("git", ["config", "user.email"]) => "walker@example.com".to_owned(),
            ("git", ["rev-parse", "--abbrev-ref", "HEAD"]) => "feat/discovery\n".to_owned(),
            ("git", ["rev-parse", "HEAD"]) => format!("{HEAD_HASH}\n"),
            _ => {
                return Err(RunError {
                    message: "unscripted git command".to_owned(),
                    timed_out: false,
                });
            }
        };
        Ok(RunOutput {
            stdout,
            stderr: String::new(),
            code: 0,
        })
    }
}

fn last_discovery(session: &TestSession) -> (Option<String>, Option<String>) {
    let conn = forge_db::open_readonly(&db_file(&session.forge_home)).expect("只读开库失败");
    conn.query_row(
        "SELECT branch, commit_hash FROM project_bugs ORDER BY rowid DESC LIMIT 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .expect("branch/commit 查询失败")
}

#[tokio::test]
async fn record_bug_captures_head_evidence_and_prefers_explicit_values() {
    let session = fixture_session_with(Arc::new(GitDiscoveryRunner));
    let receipt = call_tool(&session, "record_bug", record_args())
        .await
        .expect("缺省登记应成功");
    assert!(receipt.starts_with("✓ Bug registered (open)"), "{receipt}");
    assert_eq!(
        last_discovery(&session),
        (
            Some("feat/discovery".to_owned()),
            Some(HEAD_HASH.to_owned())
        ),
        "缺省按项目仓库 HEAD 采集分支与 commit"
    );

    let mut explicit = record_args();
    explicit["branch"] = json!("reporter/branch");
    explicit["commit_hash"] = json!("CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC".to_lowercase());
    call_tool(&session, "record_bug", explicit)
        .await
        .expect("显式证据登记应成功");
    assert_eq!(
        last_discovery(&session),
        (
            Some("reporter/branch".to_owned()),
            Some("cccccccccccccccccccccccccccccccccccccccc".to_owned())
        ),
        "显式入参优先，commit 归一为小写"
    );
}
